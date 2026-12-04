//! The config store's core: the config files in memory, kept in step with the disk.
//!
//! [`Core`] loads `settings.toml` and each profile's file in `profiles\`, follows edits made by
//! hand, and makes `profiles\default.toml` from the built-in default profile when it's missing on
//! a start. It's synchronous: the caller says when to look again ([`Core::rescan`]) and runs it
//! where blocking is fine. Nothing here reads the clock (the caller passes the time in) or sleeps
//! (it waits with [`Fs::pause`]). Making, saving and undoing edits is in `edit.rs` and
//! `transaction.rs`; changes that aren't saved yet are put on top of the files' values whenever the
//! config is built.
//!
//! # What's remembered about each file
//!
//! Each file has the same four things, in a `Tracked`:
//!
//! - `raw`: its bytes the last time they were read (`None` if it was missing). A failed read
//!   leaves it alone. It's what a later save compares the file with before replacing it.
//! - `text`: those bytes as text, with line endings and the final newline normalised. Everything
//!   else compares and parses this, so a change to line endings alone is invisible.
//! - `look`: how the last look went: a good value, a broken file, a file that couldn't be read, a
//!   missing file.
//! - `good`: the value in use, which is the last good one. A broken or locked file never changes
//!   it, and neither does a missing folder. Only a file that's still missing after the retries
//!   resets it.
//!
//! # Undo
//!
//! A rescan works out every change, then updates the config once. If that changed the config's
//! values, it's one step, for any number of files. Nothing else makes a step: not `open`, not
//! making the default profile's file. Any edit that changes more than line endings ends the open
//! merge, whether or not it's a step, and so does every change to the config that isn't a step: a
//! late load or a letter-case rename. (Otherwise a merged step's `before` and `after` could differ
//! in a file that isn't a hand edit.) Only a change to line endings alone leaves the merge open.
//! Redo is kept by all of them and cleared only by a real step.
//!
//! A step's `before` and `after` differ only in real hand edits, never in temporary values that
//! stand in for a file, because undoing a step writes what differs back to the files. Two kinds
//! of change update the config without a step, and without clearing redo:
//!
//! - **A late startup load.** A file that couldn't be read or used when the core started (broken,
//!   locked, in a folder that was missing or couldn't be listed) was loaded as defaults. Its first
//!   good load, or the first time it's seen to be missing, is not a hand edit: the file was always
//!   there. A file that was known to be missing and is then added is a hand edit.
//! - **A letter-case rename.** A profile's file that is not there under its name, but one that
//!   differs only in letter case is, counts as missing, and its value leaving the config isn't a
//!   deletion: Windows still finds the file under the old name.
//!
//! If one rescan has these kinds of change and real edits, the first kinds are applied first, and
//! the step's `before` already has them (a new `Arc`, not the old snapshot). Its label counts only
//! the real edits.
//!

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use tavo_config::{
    ConfigFile, Diagnostic, KeyPath, Parsed, ProfileFile, SettingsFile, Severity, normalize,
};
use tavo_core::config::{AppSettings, Profile, ProfileId, default_profile};
use tavo_ipc::{ConfigDiagnostic, ConfigDir, ConfigFileStatus, ConfigSeverity, ConfigStatus};
use tracing::{info, warn};

use super::backup::Backups;
use super::edit::EditState;
use super::fs::{Fs, Replaced, is_temp_name};
use super::history::{History, Step};
use crate::local_time;

/// How many times a file that's missing (but was there) or can't be read is tried again.
pub(super) const RETRIES: usize = 3;
/// How long to wait between tries.
pub(super) const RETRY_WAIT: Duration = Duration::from_millis(50);

pub(super) const SETTINGS_FILE: &str = "settings.toml";
pub(super) const PROFILES_DIR: &str = "profiles";

// ---- What the outside sees ----

/// A config file.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum FileKey {
    Settings,
    Profile(ProfileId),
}

impl FileKey {
    /// Where the file is in the config folder `config_dir`.
    pub fn path_in(&self, config_dir: &Path) -> PathBuf {
        match self {
            FileKey::Settings => config_dir.join(SETTINGS_FILE),
            FileKey::Profile(id) => config_dir.join(PROFILES_DIR).join(profile_file_name(id)),
        }
    }
}

/// The time, from the caller: `mono` for waiting, `wall` for names and dates.
#[derive(Clone, Copy, Debug)]
pub struct Now {
    pub mono: Instant,
    pub wall: SystemTime,
}

/// Everything undo can restore: the settings and each profile's file.
#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    pub profiles: BTreeMap<ProfileId, Profile>,
    pub settings: AppSettings,
}

/// Where the files are.
#[derive(Clone, Debug)]
pub struct StorePaths {
    /// The config folder: `settings.toml` and `profiles\`.
    pub config: ConfigDir,
    /// The backup folder.
    pub backups: PathBuf,
}

#[cfg(test)]
impl StorePaths {
    /// Everything inside `dir`, the way a non-default instance has it: the config folder is
    /// `config` (made when the store starts) and the backups are in `data`.
    pub fn under(dir: &Path) -> StorePaths {
        let data = dir.join("data");
        StorePaths {
            config: ConfigDir {
                path: dir.join("config"),
                custom: false,
            },
            backups: data.join("backups"),
        }
    }
}

/// Why a backup was made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BackupKind {
    /// Made before a change.
    Rolling,
    /// A copy of changes that couldn't be saved.
    Unsaved,
    BeforeUpgrade,
    /// Set aside for another reason, which this says.
    Kept(String),
}

/// A backup, as the Settings dialog lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BackupInfo {
    /// The name in the backup folder, which `restore_backup` takes.
    pub name: String,
    /// The config file it is a copy of, such as `settings.toml`.
    pub file: String,
    /// For a profile's file: the profile's name from the config (`None` when unknown) and its id.
    pub profile: Option<(Option<String>, ProfileId)>,
    pub at: SystemTime,
    pub size: u64,
    pub kind: BackupKind,
}

/// Why a change wasn't made.
#[derive(Debug, thiserror::Error)]
pub enum EditError {
    /// A file is in a state that doesn't allow changes, and `reason` says why.
    #[error("{file} can't be changed: {reason}")]
    Refused { file: String, reason: String },
    /// The change doesn't make sense.
    #[error("{0}")]
    Invalid(String),
    /// The change couldn't be saved.
    #[error("couldn't save {file}: {source}")]
    Save {
        file: String,
        #[source]
        source: io::Error,
    },
}

// ---- What's remembered about each file ----

/// What one read of a file found.
pub(super) enum Read {
    /// There's no such file (after the retries, if it was there before).
    Missing,
    Bytes(Vec<u8>),
    /// The file is there but couldn't be read, for example because another program locks it.
    Failed(String),
}

/// How the last look at a file went.
enum Look<T> {
    /// Not looked at yet.
    Unseen,
    Missing,
    Good(Parsed<T>),
    Broken(Vec<Diagnostic>),
    Unreadable(String),
}

/// The value in use, from the last good look.
pub(super) struct Applied<T> {
    pub(super) value: T,
    pub(super) text: String,
}

/// One file, as described at the top of this module.
pub(super) struct Tracked<T> {
    pub(super) raw: Option<Vec<u8>>,
    pub(super) text: Option<String>,
    look: Look<T>,
    pub(super) good: Option<Applied<T>>,
}

impl<T: ConfigFile> Tracked<T> {
    fn new() -> Self {
        Tracked {
            raw: None,
            text: None,
            look: Look::Unseen,
            good: None,
        }
    }

    /// The file might be there: it was the last time it was read, or it couldn't be read.
    fn was_there(&self) -> bool {
        self.raw.is_some() || matches!(self.look, Look::Unreadable(_))
    }

    /// The file has an error or can't be read, so it mustn't be written.
    pub(super) fn is_broken(&self) -> bool {
        matches!(self.look, Look::Broken(_) | Look::Unreadable(_))
    }

    /// Takes in what a read found. Returns whether the file's text changed, which doesn't count
    /// line endings or the final newline: those only update `raw`.
    pub(super) fn observe(&mut self, read: Read) -> bool {
        match read {
            Read::Failed(message) => {
                self.look = Look::Unreadable(message);
                false
            }
            Read::Missing => {
                let changed = self.raw.is_some();
                self.raw = None;
                self.text = None;
                self.look = Look::Missing;
                changed
            }
            Read::Bytes(raw) => {
                let parsed = matches!(self.look, Look::Good(_) | Look::Broken(_));
                if parsed && self.raw.as_deref() == Some(raw.as_slice()) {
                    return false;
                }
                let decoded = std::str::from_utf8(&raw).map(|text| normalize(text).into_owned());
                let changed = match (&self.text, decoded.as_ref().ok()) {
                    (Some(old), Some(new)) => old != new,
                    (None, None) => self.raw.as_deref() != Some(raw.as_slice()),
                    _ => true,
                };
                if parsed && !changed {
                    self.raw = Some(raw);
                    return false;
                }
                self.look = match &decoded {
                    Err(e) => Look::Broken(vec![not_utf8(&raw, e.valid_up_to())]),
                    Ok(text) => match T::read(text) {
                        Ok(parsed) => Look::Good(parsed),
                        Err(diagnostics) => Look::Broken(diagnostics),
                    },
                };
                self.text = decoded.ok();
                self.raw = Some(raw);
                changed
            }
        }
    }

    /// Makes the last look the value in use, if it was good or the file is missing. A broken or
    /// unreadable file leaves the value alone.
    pub(super) fn apply(&mut self) {
        match &self.look {
            Look::Good(parsed) => {
                let text = self.text.clone().unwrap_or_default();
                let same = self
                    .good
                    .as_ref()
                    .is_some_and(|good| good.text == text && good.value == parsed.value);
                if !same {
                    self.good = Some(Applied {
                        value: parsed.value.clone(),
                        text,
                    });
                }
            }
            Look::Missing => self.good = None,
            Look::Unseen | Look::Broken(_) | Look::Unreadable(_) => {}
        }
    }
}

/// The error for bytes that aren't UTF-8, where the first wrong byte is.
fn not_utf8(raw: &[u8], valid_up_to: usize) -> Diagnostic {
    let valid = raw
        .get(..valid_up_to)
        .and_then(|b| std::str::from_utf8(b).ok());
    let valid = valid.unwrap_or_default();
    let valid = valid.strip_prefix('\u{feff}').unwrap_or(valid);
    let line = valid.matches('\n').count() + 1;
    let column = valid.chars().rev().take_while(|&c| c != '\n').count() + 1;
    Diagnostic {
        severity: Severity::Error,
        line: u32::try_from(line).unwrap_or(u32::MAX),
        column: u32::try_from(column).unwrap_or(u32::MAX),
        path: KeyPath::default(),
        message: "the file isn't valid UTF-8 text".to_owned(),
    }
}

/// The file's name in `profiles\`: the profile's id and `.toml`.
fn profile_file_name(id: &ProfileId) -> String {
    format!("{id}.toml")
}

/// The profile a file name in `profiles\` is for, if it's `<id>.toml` with a valid id.
fn profile_from_file_name(file: &str) -> Option<ProfileId> {
    ProfileId::new(file.strip_suffix(".toml")?).ok()
}

/// A profile's file, and what goes with it.
pub(super) struct ProfileEntry {
    pub(super) file: Tracked<ProfileFile>,
    /// The last file the daemon made itself, with its exact text. It's kept when the file changes:
    /// the file counts as the daemon's again if it ever holds exactly that text (see
    /// [`Core::auto_created`]), and never otherwise.
    pub(super) created: Option<Created>,
    /// Why the file couldn't be created.
    pub(super) create_error: Option<String>,
    /// The file couldn't be used when the core started (or its folder couldn't be listed). It
    /// hasn't been seen to be good or missing since. Its first good load isn't a hand edit.
    pub(super) late: bool,
}

pub(super) struct Created {
    pub(super) text: String,
    pub(super) value: ProfileFile,
}

impl ProfileEntry {
    /// `late`: the folder's files haven't been listed yet, so this file is read for the first time
    /// after a start in which it couldn't be.
    pub(super) fn new(late: bool) -> Self {
        ProfileEntry {
            file: Tracked::new(),
            created: None,
            create_error: None,
            late,
        }
    }

    /// Whether it's worth remembering a profile whose file isn't there.
    pub(super) fn is_worth_keeping(&self) -> bool {
        self.file.good.is_some() || !matches!(self.file.look, Look::Missing | Look::Unseen)
    }
}

/// Whether the config folder can be used.
enum Folder {
    Fine,
    Missing,
    Unavailable(String),
}

/// Everything one scan read, before any of it is used.
struct Gathered {
    settings: Read,
    /// `Err`: why the profiles' files couldn't be listed.
    profiles: Result<ProfilesRead, String>,
}

/// The profiles' files as one scan read them.
struct ProfilesRead {
    /// Every name in the folder, as listed.
    names: Vec<String>,
    found: Names,
    /// Each profile file to look at.
    reads: Vec<ProfileRead>,
    /// The profiles' folder isn't there.
    folder_missing: bool,
}

/// One profile's file, as a scan read it.
struct ProfileRead {
    id: ProfileId,
    read: Read,
    /// The file isn't there under its name, but one that differs only in letter case is: it was
    /// renamed (Windows would still find it under the old name), so it counts as missing.
    moved: bool,
}

/// What one scan found, besides the files' new state.
#[derive(Default)]
struct Scan {
    /// Some file's text changed, which doesn't count line endings or the final newline.
    text_changed: bool,
    /// The settings were used for the first time.
    late_settings: bool,
    /// Profile files that were good for the first time after a start in which they couldn't be.
    late_profiles: BTreeSet<ProfileId>,
    /// Profiles whose file was renamed in letter case only: their value leaving the config isn't a
    /// deletion, because the file is still there.
    renamed: BTreeSet<ProfileId>,
}

// ---- The core ----

pub struct Core<F: Fs> {
    pub(super) fs: F,
    paths: StorePaths,
    pub(super) settings: Tracked<SettingsFile>,
    pub(super) profiles: BTreeMap<ProfileId, ProfileEntry>,
    folder: Folder,
    /// Whether `settings.toml` has been used (good or missing) at least once.
    settings_known: bool,
    /// Whether the profiles' files have been listed at least once.
    profiles_listed: bool,
    /// The names in `profiles\` the last time they were listed.
    profile_names: Vec<String>,
    /// Why the profiles' files couldn't be listed.
    profiles_problem: Option<String>,
    /// Files in `profiles\` that aren't a profile's.
    name_problems: Vec<String>,
    pub(super) current: Arc<Config>,
    pub(super) history: History,
    /// Rolling backups and kept-aside copies.
    pub(super) backups: Backups,
    /// Changes that aren't saved yet.
    pub(super) edits: EditState,
    /// The problems already logged, so each is logged once.
    reported: BTreeSet<String>,
}

/// Only counts, so nothing from the files is printed.
impl<F: Fs> fmt::Debug for Core<F> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Core")
            .field("profiles", &self.current.profiles.len())
            .field("history", &self.history)
            .finish_non_exhaustive()
    }
}

impl<F: Fs> Core<F> {
    /// Loads everything. A file with an error means defaults for it, and it's never written.
    /// Nothing here is an undo step. Nothing is written, except that a missing config folder is
    /// created unless the user chose it (`ConfigDir::custom`), leftover temporary files are
    /// deleted, and `profiles\default.toml` is made from the built-in default profile when it's
    /// missing and the folder can be used.
    pub fn open(fs: F, paths: StorePaths) -> Self {
        let mut core = Core {
            fs,
            backups: Backups::new(paths.backups.clone()),
            paths,
            settings: Tracked::new(),
            profiles: BTreeMap::new(),
            folder: Folder::Fine,
            settings_known: false,
            profiles_listed: false,
            profile_names: Vec::new(),
            profiles_problem: None,
            name_problems: Vec::new(),
            current: Arc::new(Config {
                profiles: BTreeMap::new(),
                settings: AppSettings::default(),
            }),
            history: History::default(),
            edits: EditState::default(),
            reported: BTreeSet::new(),
        };
        core.remove_leftovers();
        core.create_config_dir();
        let _ = core.scan();
        core.ensure_default();
        core.current = Arc::new(core.build_config());
        core.report();
        core
    }

    /// Looks at every file again and takes in what changed by hand. The hand edits to all the
    /// files are one undo step, if they change the config's values. A file's late load after a
    /// start in which it couldn't be used, and a letter-case rename, update the config without a
    /// step (see the module docs).
    ///
    /// Changes that aren't saved yet stay: if a hand edit touched the same file, they're put on top
    /// of it and saved at once, and the result is the hand edit's step. A file deleted by hand
    /// stays deleted, and its unsaved changes are set aside in the backup folder.
    pub fn rescan(&mut self, now: Now) {
        if self.rescan_inner(now) {
            self.save_after_hand_edit(now);
        }
    }

    /// `Core::rescan` without saving. Says whether unsaved changes were put on top of a hand
    /// edit, which are still to be saved.
    pub(super) fn rescan_inner(&mut self, now: Now) -> bool {
        let before = Arc::clone(&self.current);
        let scan = self.scan();
        let rebased = self.rebase_unsaved(now);
        if scan.text_changed {
            self.history.close();
        }
        let after = self.build_config();
        if after != *before {
            // What changed without a hand edit goes in first, so that a step's `before` has it.
            let mid = self.without_steps(&before, &after, &scan);
            let after = Arc::new(after);
            let started = mid != *before;
            if started {
                self.history.close();
            }
            if mid != *after {
                let before = if started {
                    Arc::new(mid)
                } else {
                    Arc::clone(&before)
                };
                self.history.push(Step {
                    label: label_for(&before, &after),
                    target: None,
                    before,
                    after: Arc::clone(&after),
                });
            }
            self.current = after;
        }
        self.report();
        rebased
    }

    /// The config in use. It changes only when the values do, so the same `Arc` means no change.
    pub fn snapshot(&self) -> Arc<Config> {
        Arc::clone(&self.current)
    }

    /// What's wrong with the config files, for `config.status`.
    pub fn status(&self) -> ConfigStatus {
        let files = self
            .file_keys()
            .into_iter()
            .map(|key| ConfigFileStatus {
                path: self.path_of(&key).display().to_string(),
                diagnostics: self
                    .file_diagnostics(&key)
                    .iter()
                    .map(convert_diagnostic)
                    .collect(),
                edits_refused: self.refusal(&key).is_some(),
                unsaved_changes: self.edits.is_unsaved(&key),
            })
            .collect();
        ConfigStatus {
            config_dir: self.paths.config.path.display().to_string(),
            problems: self.problems(),
            files,
        }
    }

    /// Why changes to `key` are refused right now, or `None` if they're not. The reason names
    /// the file and never shows what's in it. A file that has unsaved changes it couldn't save is
    /// refused too.
    pub(crate) fn refusal(&self, key: &FileKey) -> Option<String> {
        self.base_refusal(key)
            .or_else(|| self.edits.unsaved_refusal(key))
    }

    /// [`Core::refusal`] for what's wrong with the file itself.
    pub(super) fn base_refusal(&self, key: &FileKey) -> Option<String> {
        if let Some(problem) = self.folder_problem() {
            return Some(problem);
        }
        match key {
            FileKey::Settings => self
                .settings
                .is_broken()
                .then(|| format!("{SETTINGS_FILE} has an error or can't be read")),
            FileKey::Profile(id) => {
                let profile = self.profiles.get(id)?;
                if profile.file.is_broken() {
                    return Some("the file has an error or can't be read".to_owned());
                }
                None
            }
        }
    }

    /// The value of the file the daemon made for `id` itself, while the file still holds exactly
    /// what it wrote. It isn't an undo step, so undo and redo treat such a file as missing.
    pub(crate) fn auto_created(&self, id: &ProfileId) -> Option<&ProfileFile> {
        let profile = self.profiles.get(id)?;
        let created = profile.created.as_ref()?;
        (profile.file.text.as_deref() == Some(created.text.as_str())).then_some(&created.value)
    }

    // ---- Paths ----

    pub(super) fn profiles_dir(&self) -> PathBuf {
        self.paths.config.path.join(PROFILES_DIR)
    }

    pub(super) fn path_of(&self, key: &FileKey) -> PathBuf {
        key.path_in(&self.paths.config.path)
    }

    /// The file's name as people see it: its path inside the config folder.
    pub(super) fn display_name(&self, key: &FileKey) -> String {
        match key {
            FileKey::Settings => SETTINGS_FILE.to_owned(),
            FileKey::Profile(id) => format!("{PROFILES_DIR}/{}", profile_file_name(id)),
        }
    }

    fn file_keys(&self) -> Vec<FileKey> {
        let profiles = self.profiles.keys().cloned().map(FileKey::Profile);
        [FileKey::Settings].into_iter().chain(profiles).collect()
    }

    // ---- Startup ----

    /// Deletes the unfinished temporary files that a crash can leave next to our files.
    fn remove_leftovers(&self) {
        let dirs = [
            self.paths.config.path.clone(),
            self.profiles_dir(),
            self.paths.backups.clone(),
        ];
        let unique: BTreeSet<PathBuf> = dirs.into_iter().collect();
        for dir in unique {
            let names = match self.fs.list(&dir) {
                Ok(names) => names.unwrap_or_default(),
                Err(e) => {
                    warn!(folder = %dir.display(), error = %e, "could not look for leftover temporary files");
                    continue;
                }
            };
            for name in names.iter().filter(|name| is_temp_name(name)) {
                match self.fs.remove(&dir.join(name)) {
                    Ok(()) => info!(file = %name, "removed a leftover temporary file"),
                    Err(e) => {
                        warn!(file = %name, error = %e, "could not remove a leftover temporary file")
                    }
                }
            }
        }
    }

    /// Makes the config folder if it's missing, unless the user chose it: then it's their
    /// folder to make, and the daemon runs on defaults until it exists.
    fn create_config_dir(&self) {
        let dir = &self.paths.config;
        if dir.custom || !matches!(self.fs.list(&dir.path), Ok(None)) {
            return;
        }
        match self.fs.create_dir(&dir.path, false) {
            Ok(()) => info!(folder = %dir.path.display(), "created the config folder"),
            Err(e) => {
                warn!(folder = %dir.path.display(), error = %e, "could not create the config folder")
            }
        }
    }

    // ---- Looking at the files ----

    /// One read of a file, with the retries: a file that was there before and a file that can't
    /// be read are tried again before they count as missing or locked.
    fn look_at(&self, path: &Path, was_there: bool) -> Read {
        let mut result = self.read_once(path);
        for _ in 0..RETRIES {
            let retry = match &result {
                Read::Bytes(_) => false,
                Read::Missing => was_there,
                Read::Failed(_) => true,
            };
            if !retry {
                break;
            }
            self.fs.pause(RETRY_WAIT);
            result = self.read_once(path);
        }
        result
    }

    fn read_once(&self, path: &Path) -> Read {
        match self.fs.read(path) {
            Ok(Some(bytes)) => Read::Bytes(bytes),
            Ok(None) => Read::Missing,
            Err(e) => Read::Failed(e.to_string()),
        }
    }

    /// Looks at every file once, and says what it found (see [`Scan`]).
    ///
    /// If the config folder can't be listed, nothing is looked at: nothing was deleted. Every file
    /// is read before any is used. If one that was there is now missing, the folder is listed again
    /// first: if it went partway through the scan, every file looks deleted, and the whole scan is
    /// thrown away.
    fn scan(&mut self) -> Scan {
        if !self.check_folder() {
            return Scan::default();
        }
        let gathered = self.gather();
        if self.lost_something(&gathered) && !self.check_folder() {
            return Scan::default();
        }
        let mut scan = Scan::default();
        self.apply_settings(gathered.settings, &mut scan);
        self.apply_profiles(gathered.profiles, &mut scan);
        scan
    }

    /// Lists the config folder, and remembers whether it can be used.
    fn check_folder(&mut self) -> bool {
        match self.fs.list(&self.paths.config.path) {
            Ok(Some(_)) => {
                self.folder = Folder::Fine;
                true
            }
            Ok(None) => {
                self.folder = Folder::Missing;
                false
            }
            Err(e) => {
                self.folder = Folder::Unavailable(e.to_string());
                false
            }
        }
    }

    /// Reads every file there is to read, and changes nothing.
    fn gather(&self) -> Gathered {
        let settings_path = self.path_of(&FileKey::Settings);
        Gathered {
            settings: self.look_at(&settings_path, self.settings.was_there()),
            profiles: self.gather_profiles(),
        }
    }

    fn gather_profiles(&self) -> Result<ProfilesRead, String> {
        let dir = self.profiles_dir();
        let names = match self.fs.list(&dir) {
            Ok(names) => names,
            // Not knowing isn't the same as having no files.
            Err(e) => {
                return Err(format!(
                    "the profiles in {} can't be listed, so they aren't looked at: {e}",
                    dir.display()
                ));
            }
        };
        let folder_missing = names.is_none();
        let names = names.unwrap_or_default();
        let found = classify(&names);
        let names_lower: BTreeSet<String> = names.iter().map(|n| n.to_ascii_lowercase()).collect();
        let ids: BTreeSet<&ProfileId> = found.listed.keys().chain(self.profiles.keys()).collect();
        let mut reads = Vec::new();
        for id in ids {
            let name = profile_file_name(id);
            let listed = found.listed.contains_key(id);
            // Renamed in letter case only: Windows would still find it under the old name.
            let moved = !listed && names_lower.contains(&name.to_ascii_lowercase());
            let read = if moved {
                Read::Missing
            } else {
                let was_there = self.profiles.get(id).is_some_and(|p| p.file.was_there());
                self.look_at(&dir.join(&name), was_there)
            };
            reads.push(ProfileRead {
                id: id.clone(),
                read,
                moved,
            });
        }
        Ok(ProfilesRead {
            names,
            found,
            reads,
            folder_missing,
        })
    }

    /// Whether a file that was there (or might have been) now reads as missing, or the profiles'
    /// folder isn't there: what a folder that went partway through a scan looks like.
    fn lost_something(&self, gathered: &Gathered) -> bool {
        let gone = |read: &Read, was_there: bool| was_there && matches!(read, Read::Missing);
        let profiles_gone = match &gathered.profiles {
            Err(_) => false,
            Ok(profiles) => {
                profiles.folder_missing
                    || profiles.reads.iter().any(|p| {
                        let known = self.profiles.get(&p.id);
                        gone(&p.read, known.is_some_and(|d| d.file.was_there()))
                    })
            }
        };
        gone(&gathered.settings, self.settings.was_there()) || profiles_gone
    }

    /// Takes in what `settings.toml` read. It keeps what it had while it's broken or locked.
    fn apply_settings(&mut self, settings: Read, scan: &mut Scan) {
        scan.text_changed |= self.settings.observe(settings);
        if !self.settings.is_broken() {
            self.settings.apply();
            // Used for the first time: until now it was the defaults.
            scan.late_settings |= !self.settings_known;
            self.settings_known = true;
        }
    }

    fn apply_profiles(&mut self, read: Result<ProfilesRead, String>, scan: &mut Scan) {
        let ProfilesRead {
            names,
            found,
            reads,
            ..
        } = match read {
            Ok(read) => read,
            Err(problem) => {
                self.profiles_problem = Some(problem);
                return;
            }
        };
        self.profiles_problem = None;
        let first_listing = !self.profiles_listed;
        self.profiles_listed = true;
        self.profile_names = names;
        self.name_problems = found
            .bad
            .iter()
            .map(|name| {
                format!(
                    "{PROFILES_DIR}/{name} isn't a profile's file, so it's ignored: a profile's \
                     file is named after its id (1 to 64 of a-z 0-9 _ -) with .toml"
                )
            })
            .collect();
        for ProfileRead { id, read, moved } in reads {
            let entry = self
                .profiles
                .entry(id.clone())
                .or_insert_with(|| ProfileEntry::new(first_listing));
            if moved {
                scan.renamed.insert(id.clone());
            }
            let had_value = entry.file.good.is_some();
            scan.text_changed |= entry.file.observe(read);
            entry.file.apply();
            if entry.late && matches!(entry.file.look, Look::Good(_) | Look::Missing) {
                // Its state is known now. A first value isn't a hand edit.
                entry.late = false;
                if !had_value && entry.file.good.is_some() {
                    scan.late_profiles.insert(id);
                }
            }
        }
        self.drop_unused_profiles();
    }

    /// Forgets the profiles that have no file, nor unsaved changes.
    pub(super) fn drop_unused_profiles(&mut self) {
        let edits = &self.edits;
        self.profiles.retain(|id, profile| {
            profile.is_worth_keeping() || edits.is_unsaved(&FileKey::Profile(id.clone()))
        });
    }

    // ---- The config in use ----

    /// The config from what's in use now, with the changes that aren't saved yet on top.
    pub(super) fn build_config(&self) -> Config {
        let settings = match &self.settings.good {
            Some(good) => good.value.clone(),
            None => SettingsFile(AppSettings::default()),
        };
        let profiles = self
            .profiles
            .iter()
            .filter_map(|(id, profile)| {
                let file = profile.file.good.as_ref()?;
                Some((id.clone(), file.value.0.clone()))
            })
            .collect();
        let mut config = Config {
            profiles,
            settings: settings.0,
        };
        self.edits.overlay(&mut config);
        config
    }

    /// `before` with the changes to `after` that aren't hand edits (see the module docs): a late
    /// startup load, and a profile's file renamed in letter case only. What's left to change in
    /// the result is the real edits.
    fn without_steps(&self, before: &Config, after: &Config, scan: &Scan) -> Config {
        let mut mid = before.clone();
        if scan.late_settings {
            mid.settings = after.settings.clone();
        }
        let ids: BTreeSet<&ProfileId> = before
            .profiles
            .keys()
            .chain(after.profiles.keys())
            .collect();
        for id in ids {
            let (was, now) = (before.profiles.get(id), after.profiles.get(id));
            if was == now {
                continue;
            }
            // A late load or a rename is applied without a step. A hand edit stays in the step.
            let not_an_edit = scan.late_profiles.contains(id) || scan.renamed.contains(id);
            if !not_an_edit {
                continue;
            }
            match now {
                Some(value) => mid.profiles.insert(id.clone(), value.clone()),
                None => mid.profiles.remove(id),
            };
        }
        mid
    }

    // ---- The default profile ----

    /// On a start, makes `profiles\default.toml` from the built-in default profile if it's
    /// missing. Nothing is made unless the folder can be used, and a file that's there (even a
    /// broken one) is left alone.
    fn ensure_default(&mut self) {
        let id = ProfileId::default_id();
        let usable = matches!(self.folder, Folder::Fine) && self.profiles_problem.is_none();
        let entry = self
            .profiles
            .entry(id.clone())
            .or_insert_with(|| ProfileEntry::new(false));
        if usable && matches!(entry.file.look, Look::Unseen) {
            // The listing didn't have it: it's missing.
            entry.file.look = Look::Missing;
        }
        if usable && matches!(entry.file.look, Look::Missing) {
            self.create_file(&id, ProfileFile(default_profile()));
        }
    }

    /// Makes the file from `value`. It's made only if nothing is there: if a file turns up in the
    /// last moment, that one is read instead.
    fn create_file(&mut self, id: &ProfileId, value: ProfileFile) {
        let dir = self.profiles_dir();
        let path = dir.join(profile_file_name(id));
        let result = value
            .patch("")
            .map_err(|_| io::Error::other("the default profile can't be written as a file"))
            .and_then(|text| {
                self.fs.create_dir(&dir, false)?;
                let made = self.fs.replace(&path, None, Some(text.as_bytes()), false)?;
                Ok((text, made))
            });
        let read = match &result {
            Ok((_, Replaced::Changed)) => {
                // Something turned up at the last moment, so it's read instead.
                if let Ok(Some(names)) = self.fs.list(&dir) {
                    self.profile_names = names;
                }
                Some(self.look_at(&path, false))
            }
            _ => None,
        };
        let Some(entry) = self.profiles.get_mut(id) else {
            return;
        };
        match result {
            Ok((text, Replaced::Done)) => {
                entry.file.observe(Read::Bytes(text.clone().into_bytes()));
                entry.file.apply();
                entry.created = Some(Created { text, value });
                info!(file = %path.display(), "created a profile's file");
            }
            Ok((_, Replaced::Changed)) => {
                if let Some(read) = read {
                    entry.file.observe(read);
                    entry.file.apply();
                }
            }
            Err(e) => {
                warn!(file = %path.display(), error = %e, "could not create a profile's file");
                entry.create_error = Some(format!("{} couldn't be created: {e}", path.display()));
            }
        }
    }

    // ---- Backups ----

    /// The backups in the backup folder, newest first. A folder that can't be listed has none.
    pub fn list_backups(&self) -> Vec<BackupInfo> {
        let listed = match self.backups.list(&self.fs) {
            Ok(listed) => listed,
            Err(e) => {
                warn!(error = %e, "could not list the backups");
                return Vec::new();
            }
        };
        listed
            .into_iter()
            .map(|(name, parsed, size)| {
                let profile = parsed
                    .file
                    .strip_prefix("profiles/")
                    .and_then(profile_from_file_name)
                    .map(|id| {
                        let known = self.current.profiles.get(&id);
                        let name = known.map(|p| p.name.clone());
                        (name.filter(|n| !n.is_empty()), id)
                    });
                let kind = match parsed.label.as_deref() {
                    None => BackupKind::Rolling,
                    Some("unsaved") => BackupKind::Unsaved,
                    Some("before migration" | "before upgrade") => BackupKind::BeforeUpgrade,
                    Some(other) => BackupKind::Kept(other.to_owned()),
                };
                BackupInfo {
                    name,
                    file: parsed.file,
                    profile,
                    at: parsed.at,
                    size,
                    kind,
                }
            })
            .collect()
    }

    /// Puts the backup called `name` (one of [`Core::list_backups`]) in place of its file, as one
    /// undo step. The file as it is now is backed up first, whatever the ten minutes say. The
    /// change is then followed like a hand edit. Says what the step is called, or `None` if the
    /// file already held the backup's bytes.
    pub fn restore_backup(&mut self, name: &str, now: Now) -> Result<Option<String>, EditError> {
        let no_such = || EditError::Invalid(format!("there's no backup called {name}"));
        if name.contains(['/', '\\']) || name.contains("..") {
            return Err(no_such());
        }
        let listed = (self.backups.list(&self.fs)).map_err(|source| EditError::Save {
            file: name.to_owned(),
            source,
        })?;
        let (_, parsed, _) = listed
            .into_iter()
            .find(|(n, ..)| n == name)
            .ok_or_else(no_such)?;
        let display = parsed.file.clone();
        if let Some(reason) = self.folder_problem() {
            return Err(EditError::Refused {
                file: display,
                reason,
            });
        }
        let save_error = |source| EditError::Save {
            file: display.clone(),
            source,
        };

        // Read it before backing up the current file, which can remove the oldest backups.
        let backup = match self.fs.read(&self.backups.path_of(name)) {
            Ok(Some(bytes)) => bytes,
            Ok(None) => return Err(no_such()),
            Err(e) => return Err(save_error(e)),
        };
        let path = if display == SETTINGS_FILE {
            self.path_of(&FileKey::Settings)
        } else {
            let file = display.strip_prefix("profiles/").ok_or_else(no_such)?;
            // `parse_name` only lists names that give a profile's file name.
            let id = profile_from_file_name(file).ok_or_else(no_such)?;
            if self.profiles.contains_key(&id) {
                self.path_of(&FileKey::Profile(id))
            } else {
                self.fs
                    .create_dir(&self.profiles_dir(), false)
                    .map_err(save_error)?;
                self.profiles_dir().join(file)
            }
        };
        let current = self.fs.read(&path).map_err(save_error)?;
        if current.as_deref() == Some(backup.as_slice()) {
            return Ok(None);
        }
        if let Some(bytes) = &current {
            (self
                .backups
                .rolling(&self.fs, &display, bytes, now.wall, true))
            .map_err(save_error)?;
        }
        match (self
            .fs
            .replace(&path, current.as_deref(), Some(&backup), false))
        .map_err(save_error)?
        {
            Replaced::Done => {}
            Replaced::Changed => {
                return Err(EditError::Refused {
                    file: display,
                    reason: "the file changed while restoring; try again".to_owned(),
                });
            }
        }

        let newest = |core: &Self| core.history.next_undo().map(|s| Arc::as_ptr(&s.after));
        let was = newest(self);
        self.rescan(now);
        if newest(self) == was {
            return Ok(None);
        }
        let label = format!("Restored {display} from {}", local_time::short(parsed.at));
        self.history.relabel_newest(label.clone());
        Ok(Some(label))
    }
}

impl<F: Fs> Core<F> {
    // ---- Diagnostics ----

    /// The folder's problem, if it can't be used.
    fn folder_problem(&self) -> Option<String> {
        let path = self.paths.config.path.display();
        match &self.folder {
            Folder::Fine => None,
            Folder::Missing if self.paths.config.custom => Some(format!(
                "the config folder {path} doesn't exist, so nothing is loaded or saved until it \
                 does: a folder chosen with --config-dir or TAVO_CONFIG_DIR is never created"
            )),
            Folder::Missing => Some(format!(
                "the config folder {path} doesn't exist, so nothing is loaded or saved until it \
                 does"
            )),
            Folder::Unavailable(e) => Some(format!(
                "the config folder {path} can't be read, so nothing is loaded or saved until \
                 it can: {e}"
            )),
        }
    }

    /// Everything wrong with a file: its own errors and warnings. Positions are in the file's
    /// normalised text.
    fn file_diagnostics(&self, key: &FileKey) -> Vec<Diagnostic> {
        let mut out = match key {
            FileKey::Settings => look_diagnostics(&self.settings.look),
            FileKey::Profile(id) => match self.profiles.get(id) {
                Some(profile) => look_diagnostics(&profile.file.look),
                None => Vec::new(),
            },
        };
        out.sort_by_key(|d| (d.line, d.column));
        out
    }

    /// The problems that aren't about one file's contents.
    fn problems(&self) -> Vec<String> {
        let mut problems = Vec::new();
        problems.extend(self.folder_problem());
        problems.extend(self.profiles_problem.clone());
        problems.extend(self.name_problems.iter().cloned());
        problems.extend(
            self.profiles
                .values()
                .filter_map(|profile| profile.create_error.clone()),
        );
        problems.extend(self.edit_problems());
        problems
    }

    /// Logs each error and warning, and each problem, once.
    pub(super) fn report(&mut self) {
        let mut now = BTreeSet::new();
        for key in self.file_keys() {
            let name = self.display_name(&key);
            for d in self.file_diagnostics(&key) {
                let kind = match d.severity {
                    Severity::Error => "error",
                    Severity::Warning => "warning",
                };
                now.insert(format!(
                    "{name}:{}:{}: {kind}: {}",
                    d.line, d.column, d.message
                ));
            }
        }
        now.extend(self.problems());
        for line in now.difference(&self.reported) {
            warn!(problem = %line, "config problem");
        }
        self.reported = now;
    }
}

/// What a file's last look says is wrong.
fn look_diagnostics<T>(look: &Look<T>) -> Vec<Diagnostic> {
    match look {
        Look::Good(parsed) => parsed.warnings.clone(),
        Look::Broken(diagnostics) => diagnostics.clone(),
        Look::Unreadable(message) => {
            vec![file_error(format!("the file couldn't be read: {message}"))]
        }
        Look::Unseen | Look::Missing => Vec::new(),
    }
}

/// An error about a whole file.
fn file_error(message: String) -> Diagnostic {
    Diagnostic {
        severity: Severity::Error,
        line: 1,
        column: 1,
        path: KeyPath::default(),
        message,
    }
}

fn convert_diagnostic(d: &Diagnostic) -> ConfigDiagnostic {
    ConfigDiagnostic {
        severity: match d.severity {
            Severity::Error => ConfigSeverity::Error,
            Severity::Warning => ConfigSeverity::Warning,
        },
        line: d.line,
        column: d.column,
        path: d.path.to_string(),
        message: d.message.clone(),
    }
}

/// The step's label: "Edited settings.toml", or "Edited 3 config files".
fn label_for(before: &Config, after: &Config) -> String {
    let mut changes: Vec<(&str, String)> = Vec::new();
    if before.settings != after.settings {
        changes.push(("Edited", SETTINGS_FILE.to_owned()));
    }
    let ids: BTreeSet<&ProfileId> = before
        .profiles
        .keys()
        .chain(after.profiles.keys())
        .collect();
    for id in ids {
        let verb = match (before.profiles.get(id), after.profiles.get(id)) {
            (Some(old), Some(new)) if old == new => continue,
            (Some(_), Some(_)) => "Edited",
            (None, Some(_)) => "Added",
            (Some(_), None) => "Deleted",
            (None, None) => continue,
        };
        changes.push((verb, format!("{PROFILES_DIR}/{}", profile_file_name(id))));
    }
    match changes.as_slice() {
        [] => "Edited the config".to_owned(),
        [(verb, name)] => format!("{verb} {name}"),
        many => format!("Edited {} config files", many.len()),
    }
}

// ---- Names in `profiles\` ----

/// What the names in `profiles\` are.
struct Names {
    /// The profiles' files, by id, with the name as listed.
    listed: BTreeMap<ProfileId, String>,
    /// `.toml` files that aren't named like a profile's.
    bad: Vec<String>,
}

fn has_toml_extension(name: &str) -> bool {
    let at = name.len().saturating_sub(5);
    name.len() >= 5
        && name
            .get(at..)
            .is_some_and(|ext| ext.eq_ignore_ascii_case(".toml"))
}

/// Sorts the names in `profiles\`. Only `*.toml` names count, and not our own temporary files.
fn classify(names: &[String]) -> Names {
    let mut listed = BTreeMap::new();
    let mut bad = Vec::new();
    for name in names {
        if is_temp_name(name) || !has_toml_extension(name) {
            continue;
        }
        match profile_from_file_name(name) {
            Some(id) => {
                listed.insert(id, name.clone());
            }
            None => bad.push(name.clone()),
        }
    }
    Names { listed, bad }
}

#[cfg(test)]
pub(super) mod tests {
    use std::sync::OnceLock;
    use std::time::UNIX_EPOCH;

    use super::super::edit::{Change, EditMeta, Pace};
    use super::super::fs::RealFs;
    use super::super::test_fs::{Op, TestFs};
    use super::*;

    /// Made-up times: `secs` after some start.
    pub(in super::super) fn at(secs: u64) -> Now {
        at_ms(secs * 1000)
    }

    /// Made-up times: `ms` milliseconds after the same start.
    pub(in super::super) fn at_ms(ms: u64) -> Now {
        static START: OnceLock<Instant> = OnceLock::new();
        let start = *START.get_or_init(Instant::now);
        Now {
            mono: start + Duration::from_millis(ms),
            wall: UNIX_EPOCH + Duration::from_millis(1_796_048_701_000 + ms),
        }
    }

    pub(in super::super) fn profile(id: &str) -> ProfileId {
        ProfileId::new(id).unwrap()
    }

    /// A profile's file, with the name `name`.
    pub(in super::super) fn profile_text(name: &str) -> String {
        let profile = Profile {
            name: name.to_owned(),
            ..default_profile()
        };
        ProfileFile(profile).patch("").unwrap()
    }

    pub(in super::super) const SETTINGS_OFF: &str = "version = 1\nauto_switch = false\n";
    pub(in super::super) const SETTINGS_ON: &str = "version = 1\nauto_switch = true\n";

    /// A temporary config folder (one the user chose) and data folder.
    pub(in super::super) struct Env {
        pub(in super::super) tmp: tempfile::TempDir,
        pub(in super::super) fs: TestFs,
    }

    impl Env {
        pub(in super::super) fn new() -> Env {
            let env = Env {
                tmp: tempfile::tempdir().unwrap(),
                fs: TestFs::new(),
            };
            std::fs::create_dir_all(env.config()).unwrap();
            std::fs::create_dir_all(env.data()).unwrap();
            env
        }

        pub(in super::super) fn config(&self) -> PathBuf {
            self.tmp.path().join("config")
        }

        pub(in super::super) fn data(&self) -> PathBuf {
            self.tmp.path().join("data")
        }

        pub(in super::super) fn settings(&self) -> PathBuf {
            self.config().join("settings.toml")
        }

        pub(in super::super) fn profiles(&self) -> PathBuf {
            self.config().join("profiles")
        }

        pub(in super::super) fn profile_path(&self, id: &str) -> PathBuf {
            self.profiles().join(format!("{id}.toml"))
        }

        pub(in super::super) fn paths(&self) -> StorePaths {
            StorePaths {
                config: ConfigDir {
                    path: self.config(),
                    custom: true,
                },
                backups: self.data().join("backups"),
            }
        }

        pub(in super::super) fn write(&self, path: &Path, text: &str) {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }

        pub(in super::super) fn read(&self, path: &Path) -> String {
            String::from_utf8(std::fs::read(path).unwrap()).unwrap()
        }

        pub(in super::super) fn open(&self) -> Core<TestFs> {
            Core::open(self.fs.clone(), self.paths())
        }
    }

    pub(in super::super) fn names(dir: &Path) -> Vec<String> {
        RealFs.list(dir).unwrap().unwrap_or_default()
    }

    /// The status of the file at `path`.
    pub(in super::super) fn file_status(core: &Core<TestFs>, path: &Path) -> ConfigFileStatus {
        let want = path.display().to_string();
        let status = core.status();
        let file = status.files.into_iter().find(|file| file.path == want);
        file.unwrap_or_else(|| panic!("{want} isn't in the status"))
    }

    /// How many steps the history holds.
    pub(in super::super) fn steps(core: &Core<TestFs>) -> usize {
        core.history.configs().count() / 2
    }

    /// Records a continuous change, which merges into an open step with the same target.
    fn record_change(core: &mut Core<TestFs>) {
        let step = Step {
            label: "A change".to_owned(),
            target: Some("lights".to_owned()),
            before: core.snapshot(),
            after: core.snapshot(),
        };
        core.history.record(step);
    }

    /// Turns auto-switching on, as a settings edit.
    fn turn_auto_switch_on(core: &mut Core<TestFs>, now: Now) {
        let meta = EditMeta {
            label: "Changed".to_owned(),
            target: "auto_switch".to_owned(),
            pace: Pace::Discrete,
        };
        let change: Change = Box::new(|config| {
            config.settings.auto_switch = true;
            Ok(())
        });
        core.edit(&[FileKey::Settings], meta, change, now).unwrap();
    }

    /// A store whose settings were changed once (so a rolling backup of the old file exists), and
    /// the name of that backup.
    fn with_a_settings_backup() -> (Env, Core<TestFs>, BackupInfo) {
        let env = Env::new();
        env.write(&env.settings(), SETTINGS_OFF);
        env.write(&env.profile_path("main"), &profile_text("Desk"));
        let mut core = env.open();
        turn_auto_switch_on(&mut core, at(1000));
        core.checkpoint(at(1001)).unwrap();
        let backups = core.list_backups();
        let [backup] = &backups[..] else {
            panic!("one backup: {backups:?}")
        };
        assert_eq!(backup.file, "settings.toml");
        (env, core, backup.clone())
    }

    /// Renames profile `id` through an edit, as the GUI would: one undo step.
    fn rename_profile(
        core: &mut Core<TestFs>,
        id: &str,
        name: &str,
        now: Now,
    ) -> Result<(), EditError> {
        let (key, name) = (profile(id), name.to_owned());
        let meta = EditMeta {
            label: "Renamed".to_owned(),
            target: format!("name of {id}"),
            pace: Pace::Discrete,
        };
        let change: Change = Box::new(move |config| {
            let profile = (config.profiles.get_mut(&key)).ok_or_else(|| "no profile".to_owned())?;
            profile.name = name;
            Ok(())
        });
        core.edit(&[FileKey::Profile(profile(id))], meta, change, now)
    }

    #[test]
    fn a_first_start_makes_the_default_profile() {
        let env = Env::new();
        // Leftovers of a crash go at startup. Other files stay.
        let leftover = env.profiles().join(".alt.toml.1-1.tavo-tmp");
        env.write(&leftover, "half");
        env.write(&env.config().join("notes.txt"), "mine");
        let core = env.open();
        assert!(!leftover.exists());
        assert!(env.config().join("notes.txt").exists());
        assert_eq!(core.history.status(), (false, false));
        // The default profile's file is made from the built-in default, and nothing else is.
        let made = ProfileFile(default_profile());
        let text = env.read(&env.profile_path("default"));
        assert!(text == made.patch("").unwrap());
        assert!(!text.contains('\r'));
        assert!(core.snapshot().profiles[&profile("default")] == default_profile());
        assert!(core.auto_created(&profile("default")) == Some(&made));
        assert!(!env.settings().exists());
        assert_eq!(core.history.status(), (false, false));
        assert!(core.status().problems.is_empty());
    }

    #[test]
    fn list_backups_names_files_and_profiles_newest_first() {
        let (_env, mut core, settings) = with_a_settings_backup();
        assert_eq!(settings.kind, BackupKind::Rolling);
        assert_eq!(settings.profile, None);
        assert_eq!(settings.size, SETTINGS_OFF.len() as u64);

        rename_profile(&mut core, "main", "Renamed", at(2000)).unwrap();
        core.checkpoint(at(2001)).unwrap();
        let unsaved = (core.backups)
            .keep(&core.fs, "settings.toml", "unsaved", b"x", at(3000).wall)
            .unwrap();
        let unsaved = unsaved.file_name().unwrap().to_str().unwrap().to_owned();

        let listed = core.list_backups();
        let got: Vec<_> = listed
            .iter()
            .map(|b| (b.file.as_str(), b.kind.clone(), b.profile.clone()))
            .collect();
        assert_eq!(
            got,
            [
                ("settings.toml", BackupKind::Unsaved, None),
                (
                    "profiles/main.toml",
                    BackupKind::Rolling,
                    Some((Some("Renamed".to_owned()), profile("main")))
                ),
                ("settings.toml", BackupKind::Rolling, None),
            ]
        );
        assert_eq!(listed[0].name, unsaved);
    }

    #[test]
    fn restore_is_one_undo_step_and_backs_up_the_current_file_first() {
        let (env, mut core, backup) = with_a_settings_backup();
        let pre_restore = env.read(&env.settings());
        let steps_before = steps(&core);
        assert!(core.snapshot().settings.auto_switch);

        // Under ten minutes after the last backup: the backup of the current file is forced.
        let label = core.restore_backup(&backup.name, at(1002)).unwrap();
        assert_eq!(
            label.as_deref(),
            Some(
                format!(
                    "Restored settings.toml from {}",
                    local_time::short(backup.at)
                )
                .as_str()
            )
        );
        assert_eq!(env.read(&env.settings()), SETTINGS_OFF);
        assert!(!core.snapshot().settings.auto_switch);
        assert_eq!(steps(&core), steps_before + 1);
        assert_eq!(
            core.history.next_undo().unwrap().label,
            label.clone().unwrap()
        );
        let held: Vec<String> = core
            .list_backups()
            .iter()
            .map(|b| env.read(&env.data().join("backups").join(&b.name)))
            .collect();
        assert_eq!(held.len(), 2);
        assert!(held.contains(&pre_restore));
    }

    #[test]
    fn undoing_a_restore_puts_the_file_back() {
        let (env, mut core, backup) = with_a_settings_backup();
        let pre_restore = env.read(&env.settings());
        let label = core.restore_backup(&backup.name, at(1002)).unwrap();
        assert_eq!(core.undo(at(1003)).unwrap(), label);
        assert!(core.snapshot().settings.auto_switch);
        assert_eq!(env.read(&env.settings()), pre_restore);
    }

    #[test]
    fn restoring_a_deleted_profile_file_brings_the_profile_back() {
        let (env, mut core, _) = with_a_settings_backup();
        rename_profile(&mut core, "main", "Renamed", at(2000)).unwrap();
        core.checkpoint(at(2001)).unwrap();
        let backup = (core.list_backups().into_iter())
            .find(|b| b.file == "profiles/main.toml")
            .unwrap();

        std::fs::remove_file(env.profile_path("main")).unwrap();
        core.rescan(at(2002));
        assert!(!core.snapshot().profiles.contains_key(&profile("main")));

        assert!(
            core.restore_backup(&backup.name, at(2003))
                .unwrap()
                .is_some()
        );
        assert_eq!(core.snapshot().profiles[&profile("main")].name, "Desk");
        assert_eq!(env.read(&env.profile_path("main")), profile_text("Desk"));
    }

    #[test]
    fn restoring_an_identical_backup_makes_no_step() {
        let (_env, mut core, backup) = with_a_settings_backup();
        assert!(
            core.restore_backup(&backup.name, at(1002))
                .unwrap()
                .is_some()
        );
        let steps_before = steps(&core);
        assert_eq!(core.restore_backup(&backup.name, at(1003)).unwrap(), None);
        assert_eq!(steps(&core), steps_before);
    }

    #[test]
    fn junk_in_the_backups_folder_is_neither_listed_nor_restorable() {
        let (env, mut core, _) = with_a_settings_backup();
        let dir = env.data().join("backups");
        let stamped = "settings-20261130-142501.toml";
        std::fs::write(dir.join("notes.txt"), b"x").unwrap();
        std::fs::create_dir(dir.join(stamped)).unwrap();
        let junk = ["notes.txt", stamped, "..\\settings.toml", "a/b.toml"];

        let listed = core.list_backups();
        assert_eq!(listed.len(), 1);
        for name in junk {
            let result = core.restore_backup(name, at(1002));
            assert!(
                matches!(result, Err(EditError::Invalid(_))),
                "{name}: {result:?}"
            );
        }
        assert!(core.snapshot().settings.auto_switch);
    }

    #[test]
    fn restore_is_refused_while_the_config_folder_is_missing() {
        let (env, mut core, backup) = with_a_settings_backup();
        std::fs::rename(env.config(), env.tmp.path().join("away")).unwrap();
        core.rescan(at(1002));
        let result = core.restore_backup(&backup.name, at(1003));
        assert!(
            matches!(result, Err(EditError::Refused { .. })),
            "{result:?}"
        );
        assert!(!env.config().exists());
    }

    #[test]
    fn deleting_a_file_by_hand_is_an_undo_step_but_a_locked_file_is_not_a_deletion() {
        let env = Env::new();
        env.write(&env.profile_path("alt"), &profile_text("First"));
        env.write(&env.profile_path("other"), &profile_text("Second"));
        let mut core = env.open();
        // The default profile is made at the start, too.
        assert_eq!(core.snapshot().profiles.len(), 3);
        assert_eq!(core.history.status(), (false, false));

        // Locked by another program (sharing violation), through all the retries.
        let locked = env.profile_path("alt");
        env.fs
            .fail_with(Op::Read, &locked, 4, || io::Error::from_raw_os_error(32));
        let before = core.snapshot();
        core.rescan(at(1));
        assert!(Arc::ptr_eq(&before, &core.snapshot()));
        assert_eq!(core.history.status(), (false, false));
        assert_eq!(env.fs.pauses(), [RETRY_WAIT; 3]);
        let status = file_status(&core, &locked);
        assert!(status.edits_refused);
        assert!(status.diagnostics[0].message.contains("couldn't be read"));
        // Readable again: fine, and still nothing happened.
        core.rescan(at(2));
        let status = file_status(&core, &locked);
        assert!(!status.edits_refused && status.diagnostics.is_empty());
        assert!(Arc::ptr_eq(&before, &core.snapshot()));

        // Really deleted, after the retries: one step.
        std::fs::remove_file(env.profile_path("other")).unwrap();
        let pauses = env.fs.pauses().len();
        core.rescan(at(3));
        assert_eq!(env.fs.pauses().len() - pauses, 3);
        assert_eq!(core.history.status(), (true, false));
        assert_eq!(steps(&core), 1);
        let step = core.history.last().unwrap();
        assert_eq!(step.label, "Deleted profiles/other.toml");
        assert!(Arc::ptr_eq(&step.before, &before));
        assert!(Arc::ptr_eq(&step.after, &core.snapshot()));
        assert!(step.before.profiles.contains_key(&profile("other")));
        assert!(!step.after.profiles.contains_key(&profile("other")));
        assert!(step.before.profiles[&profile("alt")] == step.after.profiles[&profile("alt")]);

        // A file that couldn't be read the first time might still be there, so when it then reads
        // as missing, that's tried again too before it counts.
        let first_locked = env.profile_path("fifth");
        env.write(&first_locked, &profile_text("Fifth"));
        env.fs.fail_with(Op::Read, &first_locked, 4, || {
            io::Error::from_raw_os_error(32)
        });
        core.rescan(at(7));
        std::fs::remove_file(&first_locked).unwrap();
        let pauses = env.fs.pauses().len();
        core.rescan(at(8));
        assert_eq!(env.fs.pauses().len() - pauses, 3);
        assert_eq!(steps(&core), 1);
    }

    #[test]
    fn a_missing_config_folder_changes_nothing() {
        let env = Env::new();
        env.write(&env.settings(), SETTINGS_OFF);
        env.write(&env.profile_path("alt"), &profile_text("First"));
        let mut core = env.open();
        let before = core.snapshot();

        // The whole folder goes, like an unplugged drive.
        let away = env.tmp.path().join("away");
        std::fs::rename(env.config(), &away).unwrap();
        core.rescan(at(1));
        assert!(Arc::ptr_eq(&before, &core.snapshot()));
        assert_eq!(core.history.status(), (false, false));
        let status = core.status();
        assert_eq!(status.problems.len(), 1);
        assert!(status.files.iter().all(|file| file.edits_refused));

        // Back: no change.
        std::fs::rename(&away, env.config()).unwrap();
        core.rescan(at(3));
        assert_eq!(core.history.status(), (false, false));
        assert!(core.status().problems.is_empty());
        assert!(core.status().files.iter().all(|file| !file.edits_refused));
        assert!(core.snapshot().profiles[&profile("alt")] == before.profiles[&profile("alt")]);

        // The profiles' files can't be listed: that isn't a deletion either.
        let profiles = env.profiles();
        env.fs.fail(Op::List, &profiles, 1);
        let before = core.snapshot();
        core.rescan(at(5));
        assert!(Arc::ptr_eq(&before, &core.snapshot()));
        assert_eq!(core.history.status(), (false, false));
        assert_eq!(core.status().problems.len(), 1);
        core.rescan(at(6));
        assert!(core.status().problems.is_empty());

        // The folder goes partway through a scan, so that every file reads as missing. The whole
        // scan is thrown away: nothing is deleted or applied, not even the edit that was already
        // read. Once the folder is back, that edit is a step.
        static GONE: OnceLock<PathBuf> = OnceLock::new();
        GONE.set(env.config()).unwrap();
        env.write(&env.settings(), SETTINGS_ON);
        let saved = [
            (
                env.profile_path("alt"),
                std::fs::read(env.profile_path("alt")).unwrap(),
            ),
            (
                env.profile_path("default"),
                std::fs::read(env.profile_path("default")).unwrap(),
            ),
        ];
        env.fs.fail_with(Op::Read, &env.profile_path("alt"), 1, || {
            let _ = std::fs::remove_dir_all(GONE.get().unwrap());
            io::Error::from_raw_os_error(32)
        });
        let before = core.snapshot();
        core.rescan(at(7));
        assert!(!env.config().exists());
        assert!(Arc::ptr_eq(&before, &core.snapshot()));
        assert_eq!(core.history.status(), (false, false));
        assert_eq!(core.status().problems.len(), 1);
        assert!(core.status().files.iter().all(|file| file.edits_refused));
        for (path, bytes) in &saved {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, bytes).unwrap();
        }
        env.write(&env.settings(), SETTINGS_ON);
        core.rescan(at(8));
        assert_eq!(steps(&core), 1);
        assert_eq!(core.history.last().unwrap().label, "Edited settings.toml");
        assert_eq!(core.snapshot().profiles.len(), 2);
        assert!(core.status().problems.is_empty());

        // A folder the user chose that was never there: defaults, no edits, and it isn't made.
        // The same folder as one of ours is made.
        let missing = env.tmp.path().join("chosen");
        let mut paths = env.paths();
        paths.config = ConfigDir {
            path: missing.clone(),
            custom: true,
        };
        let mut core = Core::open(env.fs.clone(), paths.clone());
        core.rescan(at(2));
        assert!(!missing.exists());
        assert!(core.status().files.iter().all(|file| file.edits_refused));
        assert_eq!(core.history.status(), (false, false));
        assert!(core.snapshot().settings == AppSettings::default());

        // The folder is made, with files in it: they were always there, so loading them is no
        // step. Only edits after that are.
        env.write(&missing.join("settings.toml"), SETTINGS_OFF);
        env.write(
            &missing.join("profiles").join("alt.toml"),
            &profile_text("Late alt"),
        );
        env.write(
            &missing.join("profiles").join("other.toml"),
            &profile_text("Other"),
        );
        core.rescan(at(3));
        assert_eq!(core.history.status(), (false, false));
        let loaded = core.snapshot();
        assert!(!loaded.settings.auto_switch);
        assert_eq!(loaded.profiles[&profile("alt")].name, "Late alt");
        assert_eq!(loaded.profiles[&profile("other")].name, "Other");
        assert!(core.status().problems.is_empty());
        assert!(core.status().files.iter().all(|file| !file.edits_refused));
        env.write(
            &missing.join("profiles").join("other.toml"),
            &profile_text("Other b"),
        );
        core.rescan(at(4));
        let step = core.history.last().unwrap();
        assert_eq!(steps(&core), 1);
        assert_eq!(step.label, "Edited profiles/other.toml");
        assert!(Arc::ptr_eq(&step.before, &loaded));
        assert_eq!(step.before.profiles[&profile("other")].name, "Other");
        assert!(step.before.settings == step.after.settings);

        paths.config = ConfigDir {
            path: env.tmp.path().join("made"),
            custom: false,
        };
        let core = Core::open(env.fs.clone(), paths.clone());
        assert!(paths.config.path.is_dir());
        assert!(core.status().problems.is_empty());
        assert_eq!(names(&paths.config.path.join("profiles")), ["default.toml"]);
    }

    #[test]
    fn git_conflict_markers_keep_the_last_good_config_and_the_files_bytes() {
        let env = Env::new();
        env.write(&env.profile_path("a"), &profile_text("A"));
        env.write(&env.profile_path("b"), &profile_text("B"));
        let mut core = env.open();
        let good = core.snapshot();

        // A merge leaves markers in a's file. b is edited at the same time.
        let broken = "version = 1\n<<<<<<< HEAD\nname = \"A\"\n=======\nname = \"A2\"\n\
                      >>>>>>> other\n";
        env.write(&env.profile_path("a"), broken);
        env.write(&env.profile_path("b"), &profile_text("B2"));
        core.rescan(at(2));
        let config = core.snapshot();
        assert!(config.profiles[&profile("a")] == good.profiles[&profile("a")]);
        assert_eq!(config.profiles[&profile("b")].name, "B2");
        assert_eq!(steps(&core), 1);
        assert_eq!(core.history.last().unwrap().label, "Edited profiles/b.toml");
        assert!(core.profiles[&profile("a")].file.raw.as_deref() == Some(broken.as_bytes()));
        assert!(env.read(&env.profile_path("a")) == broken);
        let a = file_status(&core, &env.profile_path("a"));
        assert!(a.edits_refused);
        let [error] = &a.diagnostics[..] else {
            panic!("one error: {:?}", a.diagnostics)
        };
        assert_eq!((error.severity, error.line), (ConfigSeverity::Error, 2));
        let b = file_status(&core, &env.profile_path("b"));
        assert!(!b.edits_refused && b.diagnostics.is_empty());

        // Fixing it clears the error, and the fix is a hand edit.
        env.write(&env.profile_path("a"), &profile_text("A fixed"));
        core.rescan(at(4));
        let a = file_status(&core, &env.profile_path("a"));
        assert!(!a.edits_refused && a.diagnostics.is_empty());
        assert_eq!(core.snapshot().profiles[&profile("a")].name, "A fixed");
        assert_eq!(steps(&core), 2);

        // A later edit is one step, with the file's last good value as its `before`.
        env.write(&env.profile_path("b"), &profile_text("B3"));
        core.rescan(at(7));
        assert_eq!(core.snapshot().profiles[&profile("b")].name, "B3");
        assert_eq!(steps(&core), 3);
        assert_eq!(core.history.last().unwrap().label, "Edited profiles/b.toml");

        // Names: only `*.toml` files named after a profile's id are profiles.
        let odd = env.profiles().join("my profile.toml");
        env.write(&odd, &profile_text("X"));
        core.rescan(at(8));
        assert_eq!(core.status().problems.len(), 1);
        assert!(core.status().problems[0].contains("my profile.toml"));
        assert_eq!(core.snapshot().profiles.len(), 3);
        let listed: Vec<String> = [
            "a.toml",
            "b.toml",
            "A.toml",
            "d.TOML",
            "my profile.toml",
            "a%2b.toml",
            ".x.toml.1-2.tavo-tmp",
            "notes.txt",
            "README",
        ]
        .map(str::to_owned)
        .to_vec();
        let found = classify(&listed);
        let ids: Vec<String> = found.listed.keys().map(|id| id.to_string()).collect();
        assert_eq!(ids, ["a", "b"]);
        assert_eq!(
            found.bad,
            ["A.toml", "d.TOML", "my profile.toml", "a%2b.toml"]
        );
    }

    #[test]
    fn a_profile_renamed_in_letter_case_only_is_no_step() {
        // Windows still finds `ab.toml` as `AB.toml`, so the rename isn't a
        // deletion. `AB` isn't a valid id, so the name is reported and ignored.
        let env = Env::new();
        env.write(&env.profile_path("ab"), &profile_text("Mine"));
        let mut core = env.open();
        assert_eq!(core.snapshot().profiles[&profile("ab")].name, "Mine");

        std::fs::rename(env.profile_path("ab"), env.profiles().join("AB.toml")).unwrap();
        core.rescan(at(1));
        assert_eq!(core.history.status(), (false, false));
        assert!(!core.snapshot().profiles.contains_key(&profile("ab")));
        assert_eq!(core.status().problems.len(), 1);

        std::fs::rename(env.profiles().join("AB.toml"), env.profile_path("ab")).unwrap();
        core.rescan(at(2));
        assert_eq!(core.snapshot().profiles[&profile("ab")].name, "Mine");
        assert!(core.status().problems.is_empty());
    }

    #[test]
    fn a_broken_file_at_startup_means_defaults_and_is_not_written() {
        let env = Env::new();
        let settings = "version = 1\nauto_switch = 5\n";
        let broken = "this isn't [ toml\n";
        env.write(&env.settings(), settings);
        env.write(&env.profile_path("alt"), broken);
        let core = env.open();
        assert!(core.snapshot().settings == AppSettings::default());
        assert!(file_status(&core, &env.settings()).edits_refused);
        assert!(file_status(&core, &env.profile_path("alt")).edits_refused);
        assert!(env.read(&env.settings()) == settings);
        assert!(env.read(&env.profile_path("alt")) == broken);
        let mut got = names(&env.profiles());
        got.sort();
        assert_eq!(got, ["alt.toml", "default.toml"]);
    }

    #[test]
    fn files_broken_at_startup_load_late_without_a_step() {
        let env = Env::new();
        env.write(&env.settings(), SETTINGS_OFF);
        env.write(&env.profile_path("alt"), &profile_text("First"));
        env.write(&env.profile_path("other"), "this isn't [ toml\n");
        env.write(&env.profile_path("third"), "this isn't [ toml\n");
        let mut core = env.open();
        assert_eq!(core.snapshot().profiles.len(), 2);

        env.write(&env.profile_path("alt"), &profile_text("Second"));
        core.rescan(at(1));
        assert_eq!(steps(&core), 1);
        core.history.undone();
        assert_eq!(core.history.status(), (false, true));

        // A file that's fixed late is loaded without a step, and redo is kept.
        env.write(&env.profile_path("other"), &profile_text("Late"));
        core.rescan(at(2));
        assert_eq!(core.snapshot().profiles[&profile("other")].name, "Late");
        assert_eq!(core.history.status(), (false, true));

        // Fixed with an edit to another file in the same scan: one step, with the loaded file
        // already in its `before`.
        env.write(&env.settings(), SETTINGS_ON);
        env.write(&env.profile_path("alt"), &profile_text("Third"));
        env.write(&env.profile_path("third"), &profile_text("Fixed"));
        let before = core.snapshot();
        core.rescan(at(3));
        assert_eq!(core.history.status(), (true, false));
        assert_eq!(steps(&core), 1);
        let step = core.history.last().unwrap();
        assert_eq!(step.label, "Edited 2 config files");
        assert!(!Arc::ptr_eq(&step.before, &before));
        assert!(Arc::ptr_eq(&step.after, &core.snapshot()));
        let (old, new) = (&step.before, &step.after);
        assert!(!old.settings.auto_switch);
        assert_eq!(old.profiles[&profile("third")].name, "Fixed");
        assert_eq!(old.profiles[&profile("alt")].name, "Second");
        assert_eq!(new.profiles[&profile("alt")].name, "Third");
        assert!(old.profiles[&profile("other")] == new.profiles[&profile("other")]);
    }

    #[test]
    fn edits_to_two_files_are_one_step_and_other_changes_are_none() {
        let env = Env::new();
        env.write(&env.settings(), SETTINGS_OFF);
        env.write(&env.profile_path("alt"), &profile_text("First"));
        let mut core = env.open();
        assert_eq!(core.history.status(), (false, false));
        let before = core.snapshot();

        // Two files between two rescans: one step with exactly the old and new configs.
        env.write(&env.settings(), SETTINGS_ON);
        env.write(&env.profile_path("alt"), &profile_text("Second"));
        core.rescan(at(1));
        assert_eq!(steps(&core), 1);
        let step = core.history.last().unwrap();
        assert_eq!(step.label, "Edited 2 config files");
        assert!(Arc::ptr_eq(&step.before, &before));
        assert!(Arc::ptr_eq(&step.after, &core.snapshot()));
        assert!(!before.settings.auto_switch);
        assert!(core.snapshot().settings.auto_switch);
        assert_eq!(core.snapshot().profiles[&profile("alt")].name, "Second");

        // A change that's the same again isn't a change.
        core.rescan(at(2));
        assert_eq!(steps(&core), 1);

        // Line endings and the final newline: only the bytes are updated. A run of continuous
        // changes stays open.
        record_change(&mut core);
        assert_eq!(steps(&core), 2);
        let crlf = profile_text("Second").replace('\n', "\r\n");
        let crlf = crlf.trim_end().to_owned();
        env.write(&env.profile_path("alt"), &crlf);
        let now = core.snapshot();
        core.rescan(at(3));
        assert!(Arc::ptr_eq(&now, &core.snapshot()));
        let file = &core.profiles[&profile("alt")].file;
        assert!(file.raw.as_deref() == Some(crlf.as_bytes()));
        assert!(file.text.as_deref() == Some(profile_text("Second").as_str()));
        assert!(env.read(&env.profile_path("alt")) == crlf);
        record_change(&mut core);
        assert_eq!(steps(&core), 2);

        // A comment: the text is updated, there's no step, and the run ends.
        let commented = format!("# note\n{}", profile_text("Second"));
        env.write(&env.profile_path("alt"), &commented);
        core.rescan(at(4));
        assert!(Arc::ptr_eq(&now, &core.snapshot()));
        let file = &core.profiles[&profile("alt")].file;
        assert!(file.text.as_deref() == Some(commented.as_str()));
        assert_eq!(steps(&core), 2);
        record_change(&mut core);
        assert_eq!(steps(&core), 3);

        // A real change in a file with CRLF is a step, and the same text with CRLF again isn't.
        let edited = commented.replace("Second", "Third").replace('\n', "\r\n");
        env.write(&env.profile_path("alt"), &edited);
        core.rescan(at(5));
        assert_eq!(steps(&core), 4);
        assert_eq!(core.snapshot().profiles[&profile("alt")].name, "Third");
        core.rescan(at(6));
        assert_eq!(steps(&core), 4);
        assert!(env.read(&env.profile_path("alt")) == edited);
    }
}
