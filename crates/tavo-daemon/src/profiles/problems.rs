//! What `config.problems` returns: the store's problems, and the profiles' (broken references,
//! duplicate links, settings a connected mouse can't do), each at its place in its file.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;
use tavo_core::PRODUCT_NAME;

use tavo_config::{KeyPath, Seg, locate};
use tavo_core::LightingEffect;
use tavo_core::config::{ProfileId, ProfileProblem};
use tavo_ipc::{ConfigDiagnostic, ConfigSeverity, ConfigStatus, Event};
use tokio::sync::broadcast::{self, error::RecvError};
use tracing::warn;

use super::ProfileEngine;
use crate::config::{Config, ConfigStore, FileKey};
use crate::devices::DeviceManager;

/// The store's status, with the engine's problems added to the files they're about, at their lines
/// in the text the store holds (on the blocking pool). A stopped store has no text: they go to line 1.
pub async fn config_problems(store: &ConfigStore, engine: &ProfileEngine) -> ConfigStatus {
    let (status, config, texts) = match store.located().await {
        Ok(found) => found,
        Err(_) => {
            let status = store.status().borrow().clone();
            (status, store.config().borrow().clone(), BTreeMap::new())
        }
    };
    let problems = engine.problems();
    let fallback = status.clone();
    let located =
        tokio::task::spawn_blocking(move || add_problems(status, &config, problems, &texts)).await;
    located.unwrap_or_else(|e| {
        // No payload: it could hold the contents of a file.
        warn!(
            panicked = e.is_panic(),
            "couldn't locate the profiles' problems; showing the files' own"
        );
        fallback
    })
}

/// Sends [`Event::ConfigProblems`] each time [`config_problems`] changes: after the files or the
/// connected mice change. Runs as long as the daemon.
pub async fn announce(
    store: ConfigStore,
    engine: Arc<ProfileEngine>,
    devices: DeviceManager,
    events: broadcast::Sender<Event>,
) {
    let (mut status, mut config) = (store.status(), store.config());
    let mut device_events = devices.subscribe();
    let mut last = None;
    loop {
        let now = config_problems(&store, &engine).await;
        if last.as_ref() != Some(&now) {
            let _ = events.send(Event::ConfigProblems {
                status: now.clone(),
            });
            last = Some(now);
        }
        loop {
            let changed = tokio::select! {
                Ok(()) = status.changed() => true,
                Ok(()) = config.changed() => true,
                event = device_events.recv() => match event {
                    Ok(Event::DeviceAdded { .. } | Event::DeviceRemoved { .. })
                    | Err(RecvError::Lagged(_)) => true,
                    Ok(_) => false,
                    Err(RecvError::Closed) => return,
                },
            };
            if changed {
                break;
            }
        }
    }
}

/// Adds each problem to its file's diagnostics, at the place `locate` finds in `texts`, each file's
/// text by its path. One that's about no file goes to `problems`.
fn add_problems(
    mut status: ConfigStatus,
    config: &Config,
    problems: Vec<ProfileProblem>,
    texts: &BTreeMap<String, String>,
) -> ConfigStatus {
    let dir = Path::new(&status.config_dir).to_path_buf();
    for problem in problems {
        let (file, path, message) = describe(&problem, config);
        let path_text = file.map(|f| f.path_in(&dir).display().to_string());
        let entry = (status.files.iter_mut()).find(|f| Some(&f.path) == path_text.as_ref());
        let Some(entry) = entry else {
            status.problems.push(message);
            continue;
        };
        let text = texts.get(&entry.path).map_or("", String::as_str);
        let (line, column) = locate(text, &path);
        entry.diagnostics.push(ConfigDiagnostic {
            severity: if problem.is_warning() {
                ConfigSeverity::Warning
            } else {
                ConfigSeverity::Error
            },
            line,
            column,
            path: path.to_string(),
            message,
        });
        entry.diagnostics.sort_by_key(|d| (d.line, d.column));
    }
    status
}

/// What's wrong, in plain words, as `config.problems` says it.
pub fn problem_message(problem: &ProfileProblem, config: &Config) -> String {
    describe(problem, config).2
}

/// The file a problem is about, where in it, and what's wrong.
fn describe(problem: &ProfileProblem, config: &Config) -> (Option<FileKey>, KeyPath, String) {
    let key = |parts: &[&str]| KeyPath(parts.iter().map(|k| Seg::Key(k.to_string())).collect());
    let profile = |id: &ProfileId| Some(FileKey::Profile(id.clone()));
    let set = |gshift: bool| if gshift { "gshift" } else { "buttons" };
    match problem {
        ProfileProblem::MissingParent {
            profile: id,
            parent,
        } => (
            profile(id),
            key(&["parent"]),
            format!("there's no profile {parent}, so it inherits from default"),
        ),
        ProfileProblem::Cycle { profile: id } => (
            profile(id),
            key(&["parent"]),
            "this parent closes a loop of parents, so the loop is cut here and default inherited"
                .to_owned(),
        ),
        ProfileProblem::MissingDefault => (
            None,
            KeyPath::default(),
            "there's no default profile (profiles/default.toml)".to_owned(),
        ),
        ProfileProblem::DuplicateLink { profile: id, app } => {
            let mut path = key(&["apps"]);
            let apps = config.profiles.get(id).map(|p| p.apps.as_slice());
            if let Some(at) = apps.and_then(|apps| apps.iter().position(|a| a == app)) {
                path.0.push(Seg::Index(at));
            }
            let message = "a profile before this one (by id) links this app too, and wins";
            (profile(id), path, message.to_owned())
        }
        ProfileProblem::MissingPinned { profile } => (
            Some(FileKey::Settings),
            key(&["pinned"]),
            format!("there's no profile {profile} to pin"),
        ),
        ProfileProblem::MissingLightingLock { profile } => (
            Some(FileKey::Settings),
            key(&["lighting_lock"]),
            format!("there's no profile {profile} to take the lighting from"),
        ),
        ProfileProblem::UnsupportedZone {
            profile: id,
            mouse,
            zone,
        } => (
            profile(id),
            key(&["mice", mouse, "lighting", zone]),
            format!("a connected {mouse} has no {zone} zone"),
        ),
        ProfileProblem::UnsupportedEffect {
            profile: id,
            mouse,
            zone,
            effect,
        } => (
            profile(id),
            key(&["mice", mouse, "lighting", zone, "effect"]),
            match effect {
                LightingEffect::Breathing => {
                    "breathing isn't sent to the mouse yet: the zone is left as it is".to_owned()
                }
                _ => format!("a connected {mouse} can't do this effect on its {zone} zone"),
            },
        ),
        ProfileProblem::UnsupportedDpi {
            profile: id,
            mouse,
            dpi,
        } => (
            profile(id),
            key(&["mice", mouse, "dpi"]),
            format!("a connected {mouse} can't do {dpi} DPI"),
        ),
        ProfileProblem::StagesNotAscending { profile: id, mouse } => (
            profile(id),
            key(&["mice", mouse, "dpi"]),
            "the stages don't rise with their number: stage 1 should be the lowest DPI".to_owned(),
        ),
        ProfileProblem::MissingMacro {
            profile: id,
            mouse,
            button,
            gshift,
            name,
        } => (
            profile(id),
            key(&["mice", mouse, set(*gshift), button]),
            format!("there's no macro {name}"),
        ),
        ProfileProblem::GShiftInGShift {
            profile: id,
            mouse,
            button,
        } => (
            profile(id),
            key(&["mice", mouse, "gshift", button]),
            "G-Shift can't be bound while G-Shift is held".to_owned(),
        ),
        ProfileProblem::NoLeftClick {
            profile: id,
            mouse,
            gshift,
        } => (
            profile(id),
            key(&["mice", mouse, set(*gshift), "g1"]),
            "none of G1 to G5 would be left click, so this profile's buttons are its parent's"
                .to_owned(),
        ),
        ProfileProblem::DuplicateSlot { profile: id, slot } => (
            profile(id),
            key(&["onboard"]),
            format!("a profile before this one (by id) has onboard slot {slot} too, and wins"),
        ),
        ProfileProblem::OnboardOnDefault => (
            profile(&ProfileId::default_id()),
            key(&["onboard"]),
            "default is the host-mode profile and has no onboard slot".to_owned(),
        ),
        ProfileProblem::ToggleWithoutStop { profile: id, name } => (
            profile(id),
            key(&["macros", name]),
            format!("no button stops the toggle macro {name}"),
        ),
        ProfileProblem::NotOnboard {
            profile: id,
            mouse,
            button,
            why,
        } => (
            profile(id),
            key(&["mice", mouse, "buttons", button]),
            format!("{button} can't be saved on the mouse: {why}"),
        ),
        ProfileProblem::FirmwareMacroButton { mouse, button } => (
            profile(&ProfileId::default_id()),
            key(&["mice", mouse, "buttons"]),
            format!(
                "{button} runs a macro stored in the mouse, which {PRODUCT_NAME} doesn't manage"
            ),
        ),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use tavo_core::config::{Profile, Settings, default_profile};
    use tavo_ipc::ConfigFileStatus;

    use super::*;

    fn id(s: &str) -> ProfileId {
        ProfileId::new(s).unwrap()
    }

    #[test]
    fn button_problems_are_located() {
        let config = Config {
            profiles: BTreeMap::new(),
            settings: Settings::default(),
        };
        let at = |p: ProfileProblem| {
            let (file, path, _) = describe(&p, &config);
            (file, path.to_string())
        };
        let (cs2, mouse) = (id("cs2"), "g502-lightspeed".to_string());
        let case = |p, file, path: &str| assert_eq!(at(p), (Some(file), path.to_owned()));
        let own = FileKey::Profile(cs2.clone());
        let default = FileKey::Profile(ProfileId::default_id());
        let (profile, button) = (cs2.clone(), "g4".to_string());
        case(
            ProfileProblem::NoLeftClick {
                profile: cs2.clone(),
                mouse: mouse.clone(),
                gshift: false,
            },
            own.clone(),
            "mice.g502-lightspeed.buttons.g1",
        );
        case(
            ProfileProblem::NoLeftClick {
                profile: cs2.clone(),
                mouse: mouse.clone(),
                gshift: true,
            },
            own.clone(),
            "mice.g502-lightspeed.gshift.g1",
        );
        case(
            ProfileProblem::MissingMacro {
                profile: profile.clone(),
                mouse: mouse.clone(),
                button: button.clone(),
                gshift: true,
                name: "m".into(),
            },
            own.clone(),
            "mice.g502-lightspeed.gshift.g4",
        );
        case(
            ProfileProblem::GShiftInGShift {
                profile,
                mouse: mouse.clone(),
                button: button.clone(),
            },
            own.clone(),
            "mice.g502-lightspeed.gshift.g4",
        );
        case(
            ProfileProblem::DuplicateSlot {
                profile: cs2.clone(),
                slot: 2,
            },
            own.clone(),
            "onboard",
        );
        case(ProfileProblem::OnboardOnDefault, default.clone(), "onboard");
        case(
            ProfileProblem::FirmwareMacroButton { mouse, button },
            default,
            "mice.g502-lightspeed.buttons",
        );
        case(
            ProfileProblem::ToggleWithoutStop {
                profile: cs2,
                name: "t".into(),
            },
            own,
            "macros.t",
        );
    }

    /// A missing parent and a duplicate link land on their lines in the profile's file; a missing
    /// default, which has no file, is a problem of its own.
    #[test]
    fn problems_are_located_in_their_file() {
        let dir = Path::new("config");
        let cs2 = FileKey::Profile(id("cs2")).path_in(dir);
        let text =
            "version = 1\nname = \"CS2\"\nparent = \"gone\"\napps = [\"a.exe\", \"cs2.exe\"]\n";
        let texts = BTreeMap::from([(cs2.display().to_string(), text.to_owned())]);
        let file = |path: &Path| ConfigFileStatus {
            path: path.display().to_string(),
            diagnostics: Vec::new(),
            edits_refused: false,
            unsaved_changes: false,
        };
        let status = ConfigStatus {
            config_dir: dir.display().to_string(),
            problems: Vec::new(),
            files: vec![file(&FileKey::Settings.path_in(dir)), file(&cs2)],
        };
        let profile = Profile {
            parent: Some(id("gone")),
            apps: vec!["a.exe".into(), "cs2.exe".into()],
            ..default_profile()
        };
        let config = Config {
            profiles: BTreeMap::from([(id("cs2"), profile)]),
            settings: Settings::default(),
        };
        let problems = vec![
            ProfileProblem::DuplicateLink {
                profile: id("cs2"),
                app: "cs2.exe".into(),
            },
            ProfileProblem::MissingParent {
                profile: id("cs2"),
                parent: id("gone"),
            },
            ProfileProblem::MissingDefault,
        ];

        let status = add_problems(status, &config, problems, &texts);
        let found: Vec<_> = (status.files[1].diagnostics.iter())
            .map(|d| (d.line, d.column, d.path.as_str(), d.severity))
            .collect();
        assert_eq!(
            found,
            [
                (3, 10, "parent", ConfigSeverity::Error),
                (4, 18, "apps[1]", ConfigSeverity::Error),
            ]
        );
        assert!(status.files[0].diagnostics.is_empty());
        assert_eq!(status.problems.len(), 1, "{:?}", status.problems);
    }
}
