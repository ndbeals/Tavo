//! The games Steam, Epic, GOG and Xbox have installed, from their own files and registry keys.
//! Read only; a store that isn't there or can't be read adds nothing.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use tavo_core::config::{Profile, ProfileId};
use tavo_ipc::{Game, Store};

use crate::profiles::norm;

/// Steamworks Common Redistributables: listed like a game, but isn't one.
const STEAM_REDISTRIBUTABLES: &str = "228980";

/// Where each store keeps what it installed.
#[derive(Debug, Default)]
pub struct Places {
    /// Steam's own folder.
    pub steam: Option<PathBuf>,
    /// The Epic launcher's folder of `.item` manifests.
    pub epic: Option<PathBuf>,
    /// GOG's games as its registry keys give them: name and folder.
    pub gog: Vec<(String, PathBuf)>,
    /// Folders the Xbox app installs games into.
    pub xbox: Vec<PathBuf>,
}

/// Every installed game, by name, each with the profile that already links it.
pub fn scan(places: &Places, profiles: &BTreeMap<ProfileId, Profile>) -> Vec<Game> {
    let found = (places.steam.iter().flat_map(|root| steam(root)))
        .chain(places.epic.iter().flat_map(|dir| epic(dir)))
        .chain((places.gog.iter()).map(|(name, dir)| (name.clone(), dir.clone(), Store::Gog)))
        .chain(places.xbox.iter().flat_map(|root| xbox(root)));
    let mut seen = BTreeSet::new();
    let mut games: Vec<Game> = found
        .filter_map(|(name, dir, store)| {
            // `/` becomes `\` and a trailing separator goes
            let dir: PathBuf = dir.components().collect();
            // A drive's root as a game's folder would link everything on the drive.
            let real = dir.is_absolute() && dir.parent().is_some() && dir.is_dir();
            let new = real && seen.insert(norm(&dir.to_string_lossy()));
            new.then(|| Game {
                profile: linked_by(profiles, &dir),
                name,
                dir,
                store,
            })
        })
        .collect();
    games.sort_by_key(|game| game.name.to_lowercase());
    games
}

/// The first profile with a link to `dir` or to something inside it.
fn linked_by(profiles: &BTreeMap<ProfileId, Profile>, dir: &Path) -> Option<ProfileId> {
    let folder = format!("{}\\", norm(&dir.to_string_lossy()));
    let inside = |link: &String| norm(link).starts_with(&folder);
    (profiles.iter())
        .find(|(_, p)| p.apps.iter().chain(&p.running_apps).any(inside))
        .map(|(id, _)| id.clone())
}

type Found = (String, PathBuf, Store);

/// The quoted words of a line of Valve's text format, unescaped.
fn quoted(line: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut chars = line.chars();
    while chars.any(|c| c == '"') {
        let mut word = String::new();
        while let Some(c) = chars.next() {
            match c {
                '"' => break,
                '\\' => word.extend(chars.next()),
                c => word.push(c),
            }
        }
        words.push(word);
    }
    words
}

/// The values of `key` in a `.vdf` or `.acf` file's text, in order.
fn values(text: &str, key: &str) -> Vec<String> {
    (text.lines().map(quoted))
        .filter_map(|words| match <[String; 2]>::try_from(words) {
            Ok([k, v]) if k.eq_ignore_ascii_case(key) => Some(v),
            _ => None,
        })
        .collect()
}

fn files(dir: &Path) -> impl Iterator<Item = PathBuf> + use<> {
    let entries = fs::read_dir(dir).into_iter().flatten();
    entries.filter_map(|entry| Some(entry.ok()?.path()))
}

fn steam(root: &Path) -> Vec<Found> {
    let list = fs::read_to_string(root.join("steamapps").join("libraryfolders.vdf"));
    let mut libraries = vec![root.to_owned()];
    libraries.extend(
        values(&list.unwrap_or_default(), "path")
            .into_iter()
            .map(PathBuf::from),
    );
    let manifest = |path: PathBuf| {
        let name = path.file_name()?.to_str()?;
        if !name.starts_with("appmanifest_") || !name.ends_with(".acf") {
            return None;
        }
        let text = fs::read_to_string(&path).ok()?;
        let first = |key| values(&text, key).into_iter().next();
        if first("appid").as_deref() == Some(STEAM_REDISTRIBUTABLES) {
            return None;
        }
        let dir = path.parent()?.join("common").join(first("installdir")?);
        Some((first("name")?, dir, Store::Steam))
    };
    (libraries.iter())
        .flat_map(|library| files(&library.join("steamapps")))
        .filter_map(manifest)
        .collect()
}

fn epic(manifests: &Path) -> Vec<Found> {
    let item = |path: PathBuf| {
        if path.extension()? != "item" {
            return None;
        }
        let item: serde_json::Value = serde_json::from_slice(&fs::read(path).ok()?).ok()?;
        let text = |key| item.get(key).and_then(|v| v.as_str());
        let categories = item.get("AppCategories").and_then(|v| v.as_array());
        let other = categories.is_some_and(|all| !all.iter().any(|c| c == "games"));
        // an add-on names the game it belongs to
        let addon = matches!(
            (text("AppName"), text("MainGameAppName")),
            (Some(own), Some(main)) if own != main
        );
        let incomplete = item.get("bIsIncompleteInstall") == Some(&true.into());
        if other || addon || incomplete {
            return None;
        }
        let dir = PathBuf::from(text("InstallLocation")?);
        Some((text("DisplayName")?.to_owned(), dir, Store::Epic))
    };
    files(manifests).filter_map(item).collect()
}

/// Each folder with a `Content` folder in it is a game, named as its folder is.
fn xbox(root: &Path) -> Vec<Found> {
    let game = |dir: PathBuf| {
        let name = dir.file_name()?.to_str()?.to_owned();
        let installed = dir.join("Content").is_dir();
        installed.then_some((name, dir, Store::Xbox))
    };
    files(root).filter_map(game).collect()
}

/// The folders a drive's `.GamingRoot` names: `RGBX`, a count, then NUL-ended UTF-16 paths.
fn gaming_root(bytes: &[u8]) -> Vec<String> {
    let Some(paths) = bytes.strip_prefix(b"RGBX").and_then(|rest| rest.get(4..)) else {
        return Vec::new();
    };
    let units: Vec<u16> = (paths.as_chunks::<2>().0.iter())
        .map(|&pair| u16::from_le_bytes(pair))
        .collect();
    (units.split(|&unit| unit == 0))
        .filter(|path| !path.is_empty())
        .map(String::from_utf16_lossy)
        .collect()
}

impl Places {
    /// Where the stores keep their lists on this PC.
    #[cfg(windows)]
    pub fn of_this_pc() -> Places {
        use windows_registry::{CURRENT_USER, LOCAL_MACHINE};

        let steam = (CURRENT_USER.open(r"Software\Valve\Steam"))
            .and_then(|key| key.get_string("SteamPath"))
            .ok()
            .map(PathBuf::from);
        let epic = std::env::var_os("ProgramData")
            .map(|data| PathBuf::from(data).join(r"Epic\EpicGamesLauncher\Data\Manifests"));
        let mut gog = Vec::new();
        if let Ok(games) = LOCAL_MACHINE.open(r"SOFTWARE\WOW6432Node\GOG.com\Games")
            && let Ok(ids) = games.keys()
        {
            for id in ids {
                let Ok(game) = games.open(&id) else { continue };
                // an add-on says which game it depends on
                if game.get_string("dependsOn").is_ok_and(|on| !on.is_empty()) {
                    continue;
                }
                if let (Ok(name), Ok(dir)) = (game.get_string("gameName"), game.get_string("path"))
                {
                    gog.push((name, dir.into()));
                }
            }
        }
        // Only local disks: a dead network drive would hold up the scan.
        let xbox = ('C'..='Z')
            .filter(|&letter| drive::is_local_disk(letter))
            .flat_map(|letter| {
                let drive = PathBuf::from(format!(r"{letter}:\"));
                let named = fs::read(drive.join(".GamingRoot")).map(|b| gaming_root(&b));
                let mut folders = named.unwrap_or_default();
                if folders.is_empty() {
                    folders.push("XboxGames".into());
                }
                folders.into_iter().map(move |folder| drive.join(folder))
            })
            .collect();
        Places {
            steam,
            epic,
            gog,
            xbox,
        }
    }

    #[cfg(not(windows))]
    pub fn of_this_pc() -> Places {
        Places::default()
    }
}

/// What kind of drive a letter is.
#[cfg(windows)]
mod drive {
    #![allow(unsafe_code)]

    #[test]
    fn the_system_drive_is_local() {
        let system = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
        assert!(is_local_disk(system.chars().next().unwrap()));
    }

    use windows::Win32::Storage::FileSystem::GetDriveTypeW;
    use windows::core::HSTRING;

    /// `DRIVE_REMOVABLE` and `DRIVE_FIXED`: an Xbox library can be on a USB disk.
    const LOCAL: [u32; 2] = [2, 3];

    /// A fixed or removable disk; not a network share, a CD, or a letter with nothing on it.
    pub fn is_local_disk(letter: char) -> bool {
        let root = HSTRING::from(format!(r"{letter}:\"));
        // SAFETY: `root` is a live, NUL-terminated wide string for the length of the call.
        LOCAL.contains(&unsafe { GetDriveTypeW(&root) })
    }
}

#[cfg(test)]
mod tests {
    use tavo_core::config::default_profile;

    use super::*;

    /// Writes `text` to `path`, making its folders.
    fn put(path: PathBuf, text: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn folder(path: PathBuf) -> PathBuf {
        fs::create_dir_all(&path).unwrap();
        path
    }

    fn manifest(library: &Path, id: u32, name: &str, dir: &str) {
        let text = format!(
            "\"AppState\"\n{{\n\t\"appid\"\t\t\"{id}\"\n\t\"name\"\t\t\"{name}\"\n\
             \t\"installdir\"\t\t\"{dir}\"\n}}\n"
        );
        put(
            library.join(format!("steamapps/appmanifest_{id}.acf")),
            &text,
        );
        folder(library.join("steamapps").join("common").join(dir));
    }

    /// Steam in `<root>/Steam` with one game there and one in a second library.
    fn steam_fixture(root: &Path) -> Places {
        let (steam, other) = (root.join("Steam"), root.join("Library"));
        let escaped = |p: &Path| p.to_str().unwrap().replace('\\', r"\\");
        let list = format!(
            "\"libraryfolders\"\n{{\n\"0\"\n{{\n\"path\"\t\"{}\"\n}}\n\"1\"\n{{\n\
             \"path\"\t\"{}\"\n}}\n}}\n",
            escaped(&steam),
            escaped(&other)
        );
        put(steam.join("steamapps/libraryfolders.vdf"), &list);
        manifest(&steam, 10, "Example Racer", "ExampleRacer");
        manifest(&other, 20, "Star Frontier", "StarFrontier");
        // not a game, and a game whose folder is gone
        manifest(&steam, 228980, "Redistributables", "Redist");
        manifest(&steam, 30, "Gone", "Gone");
        fs::remove_dir(steam.join("steamapps/common/Gone")).unwrap();
        Places {
            steam: Some(steam),
            ..Places::default()
        }
    }

    fn names(games: &[Game]) -> Vec<&str> {
        games.iter().map(|g| g.name.as_str()).collect()
    }

    #[test]
    fn steam_libraries_are_followed() {
        let tmp = tempfile::tempdir().unwrap();
        let games = scan(&steam_fixture(tmp.path()), &BTreeMap::new());
        assert_eq!(names(&games), ["Example Racer", "Star Frontier"]);
        let second = tmp.path().join("Library/steamapps/common/StarFrontier");
        assert_eq!(games[1].dir, second);
        assert_eq!(games[1].store, Store::Steam);
    }

    #[test]
    fn missing_store_is_not_an_error() {
        let tmp = tempfile::tempdir().unwrap();
        let nowhere = tmp.path().join("nowhere");
        let none = Places {
            steam: Some(nowhere.clone()),
            epic: Some(nowhere.clone()),
            gog: vec![("Gone".into(), nowhere.clone())],
            xbox: vec![nowhere.clone()],
        };
        assert_eq!(scan(&none, &BTreeMap::new()), []);

        // The others are still read when one is missing.
        let arena = folder(tmp.path().join("ArenaTactics"));
        let kingdom = folder(tmp.path().join("Epic/KingdomBuilder"));
        let item = |app: &str, name: &str| {
            serde_json::json!({
                "AppName": app,
                "MainGameAppName": "kingdom",
                "DisplayName": name,
                "InstallLocation": kingdom,
                "AppCategories": ["public", "games"],
            })
            .to_string()
        };
        put(
            tmp.path().join("Manifests/a.item"),
            &item("addon", "Add-on"),
        );
        put(
            tmp.path().join("Manifests/b.item"),
            &item("kingdom", "Kingdom Builder"),
        );
        put(tmp.path().join("Manifests/c.item"), "not json");
        folder(tmp.path().join("XboxGames/Sky Example/Content"));
        folder(tmp.path().join("XboxGames/GameSave"));
        let some = Places {
            steam: Some(nowhere),
            epic: Some(tmp.path().join("Manifests")),
            gog: vec![("Arena Tactics".into(), arena)],
            xbox: vec![tmp.path().join("XboxGames")],
        };
        let games = scan(&some, &BTreeMap::new());
        assert_eq!(
            names(&games),
            ["Arena Tactics", "Kingdom Builder", "Sky Example"]
        );
        let mut gaming = b"RGBX\x01\0\0\0".to_vec();
        gaming.extend("Games\0".encode_utf16().flat_map(u16::to_le_bytes));
        assert_eq!(gaming_root(&gaming), ["Games"]);
    }

    #[test]
    fn linked_game_reports_its_profile() {
        let tmp = tempfile::tempdir().unwrap();
        let places = steam_fixture(tmp.path());
        let racer = tmp.path().join("Steam/steamapps/common/ExampleRacer");
        let frontier = tmp.path().join("Library/steamapps/common/StarFrontier");
        let profile = |apps: Vec<String>, running_apps: Vec<String>| Profile {
            apps,
            running_apps,
            ..default_profile()
        };
        let id = |s: &str| ProfileId::new(s).unwrap();
        // A sibling folder with the same start, and a folder holding every game, link neither.
        let loose = vec![
            format!("{}2\\racer.exe", racer.display()),
            format!("{}\\", tmp.path().display()),
        ];
        let exe = format!("{}\\bin\\racer.exe", racer.display()).to_uppercase();
        let whole = format!("{}/", frontier.display());
        let profiles = BTreeMap::from([
            (id("loose"), profile(loose, vec![])),
            (id("racer"), profile(vec![exe], vec![])),
            (id("space"), profile(vec![], vec![whole])),
        ]);
        let games = scan(&places, &profiles);
        let by: Vec<_> = games.iter().map(|g| g.profile.clone()).collect();
        assert_eq!(by, [Some(id("racer")), Some(id("space"))]);
    }
}
