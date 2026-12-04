//! Edits made through the core: changing, saving and undoing.
//!
//! # One-off edits
//!
//! [`Core::edit`] and the other one-off edits (`save_settings`, `create_profile`) work like this:
//!
//! 1. Save what's unsaved (except a file that failed: that waits for its turn, and an edit that
//!    touches it is refused), then look at the files again, so a hand edit made just before is
//!    its own undo step.
//! 2. Apply the change to the config in use, and see which files it changes. A file with an error
//!    (or any other reason `refusal` gives) means the edit is refused, and so does a change to a
//!    file the edit didn't list.
//! 3. Build and check all the new text, write the files (see `transaction`), and only then make
//!    the change live and put it in the history. If it can't be saved, nothing has changed.
//!
//! If a file was edited by hand between reading and writing, the files already written are put
//! back, the files are looked at again (that's the hand edit's step), and the edit is applied
//! again with [`tavo_config::rebase`], up to three times: the edit's `before` and `after`
//! against what the files hold now. A [`Change`] can only be called once, so this is how it's
//! "run again".
//!
//! # Continuous edits
//!
//! A drag or typing goes live at once and is one undo step for the whole run. It's saved when
//! it's been quiet for 500 ms, and at least every 2 seconds ([`Core::tick`] does it,
//! [`Core::next_deadline`] says when). Until then it's unsaved: for each file, an `Unsaved` holds
//! the value the file held when the change began (`base`), what the file held when it was last
//! looked at (`seen`) and the live value (`draft`). Everything that builds the config puts the
//! drafts on top of the files' values. Each file is saved, fails, and is tried again on its own,
//! with its own times, so one that can't be saved never holds up the others.
//!
//! - If a hand edit changes a file that has a draft, the drag's step is closed, the draft is put
//!   on top of the hand edit with `rebase`, that is the hand edit's own step (its `before` is the
//!   config with the draft, so undoing it removes the hand edit and keeps the drag), and the result
//!   is saved at once. More movement starts a new step. A draft that can't be put on top is set
//!   aside in the backup folder and dropped, with a note, and so is the draft of a file deleted by
//!   hand: the deletion wins.
//! - If saving a file keeps failing, its change stays live and shows as unsaved, further edits to
//!   that file (and undo or redo of a step that touches it) are refused, and saving is tried
//!   again every couple of seconds.
//! - At [`Core::shutdown`] (and at a checkpoint) every file is tried, and what can't be saved at
//!   shutdown is written to the backup folder as a kept copy.
//!
//! # Undo and redo
//!
//! A step holds the whole config before and after. Undoing it applies only what differs between
//! the two, per file, on top of the file's value now: the step's other value if the file still
//! holds the one the step left, and a `rebase` otherwise. Files can change without a step (a
//! comment, a late load), so a file is never replaced whole. The history moves only after
//! everything is saved. A profile file deleted by hand is not brought back over: a change that
//! would write it again is kept as the file's new state.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use tavo_config::{ConfigFile, ProfileFile, SettingsFile, rebase};
use tavo_core::config::{AppSettings, ProfileId, default_profile};
use tracing::warn;

use super::core::{Config, Core, EditError, FileKey, Now, ProfileEntry};
use super::fs::Fs;
use super::history::Step;
use super::transaction::{Failure, Order, Target, changed_files, invalid};

/// A save is due this long after the last change.
const SAVE_QUIET: Duration = Duration::from_millis(500);
/// A save is due this long after the first unsaved change, however busy it is.
const SAVE_LONGEST: Duration = Duration::from_secs(2);
/// How long after its `failures`th failure in a row a save is tried again: 2 s, 5 s, 15 s, then
/// every 30 s.
fn retry_after(failures: u32) -> Duration {
    Duration::from_secs(match failures {
        0 | 1 => 2,
        2 => 5,
        3 => 15,
        _ => 30,
    })
}
/// How many times an edit is started again when a file was edited by hand under it.
const ATTEMPTS: usize = 3;

// ---- What the outside sees ----

/// How an edit is saved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pace {
    /// Saved before the edit returns, and an undo step of its own.
    Discrete,
    /// Live at once and saved soon (see [`Core::tick`]), and one step with the run of edits it
    /// belongs to.
    Continuous,
}

/// What an edit is called and how it behaves.
#[derive(Clone, Debug)]
pub struct EditMeta {
    /// What the user sees for the undo step, such as "Created profile work".
    pub label: String,
    /// What the edit is about. A continuous edit merges into the open step only if it has the same
    /// target.
    pub target: String,
    pub pace: Pace,
}

/// A change to the config. It's called at most once, on the config in use after the files were
/// looked at. Use [`tavo_config::rebase`] in it for an edit that replaces a whole profile.
pub type Change = Box<dyn FnOnce(&mut Config) -> Result<(), String> + Send>;

/// Why a merge with a hand edit can't be done, for the `Err` of a [`Change`].
pub fn merge_failed(what: &str) -> String {
    format!(
        "{what} can't be combined with what's in the file now: for example the same id was added \
         twice"
    )
}

// ---- Unsaved changes ----

/// One file's value, as far as edits go.
#[derive(Clone, PartialEq)]
pub(super) enum FileValue {
    Settings(Box<AppSettings>),
    Profile(ProfileFile),
}

/// Builds the config an edit wants, from the config in use.
type BuildEdit<'a, F> = dyn FnMut(&Core<F>, &Config) -> Result<Config, EditError> + 'a;

struct SaveFailure {
    /// Says which file and why, never what's in it.
    message: String,
    /// How many saves in a row have failed.
    failures: u32,
    retry_at: Instant,
}

/// One file's unsaved change. Each is saved, fails and is tried again on its own.
struct Unsaved {
    /// What the change is on top of: the file's value when it began, or when a hand edit was last
    /// put under it.
    base: FileValue,
    /// What the file held when it was last looked at (`None`: no file). A different value now
    /// means a hand edit.
    seen: Option<FileValue>,
    /// The live value.
    draft: FileValue,
    /// The first unsaved change since this file was last saved, and the latest.
    since: Instant,
    last: Instant,
    /// A hand edit changed the file and the draft was put on top of it, which is still to be
    /// saved (at once).
    rebased: bool,
    failure: Option<SaveFailure>,
}

impl Unsaved {
    /// Puts the draft on top of the file as it is now, after a hand edit. `false` if the two can't
    /// be put together, or the file was deleted: the deletion wins.
    fn put_on_top(&mut self, file_now: Option<FileValue>) -> bool {
        let Some(file) = file_now else { return false };
        let merged = match (&self.base, &self.draft, &file) {
            (FileValue::Settings(base), FileValue::Settings(draft), FileValue::Settings(file)) => {
                rebase(
                    &SettingsFile((**base).clone()),
                    &SettingsFile((**draft).clone()),
                    &SettingsFile((**file).clone()),
                )
                .map(|merged| FileValue::Settings(Box::new(merged.0)))
            }
            (FileValue::Profile(base), FileValue::Profile(draft), FileValue::Profile(file)) => {
                rebase(base, draft, file).map(FileValue::Profile)
            }
            _ => None,
        };
        let Some(merged) = merged else { return false };
        self.draft = merged;
        self.base = file.clone();
        self.seen = Some(file);
        true
    }

    /// When this file is next due: 500 ms after the last change, and at most 2 seconds after the
    /// first; or, if the last save failed, the next try.
    fn due(&self) -> Instant {
        match &self.failure {
            Some(failure) => failure.retry_at,
            None => (self.last + SAVE_QUIET).min(self.since + SAVE_LONGEST),
        }
    }
}

/// What the core remembers about unsaved changes.
#[derive(Default)]
pub(super) struct EditState {
    files: BTreeMap<FileKey, Unsaved>,
    /// Unsaved changes that were dropped because they couldn't be put on top of a hand edit.
    dropped: Vec<String>,
}

impl EditState {
    /// Whether `key` has changes that aren't saved.
    pub(super) fn is_unsaved(&self, key: &FileKey) -> bool {
        self.files.contains_key(key)
    }

    /// Why `key` can't be edited because of changes that couldn't be saved. Only the file that
    /// failed is refused.
    pub(super) fn unsaved_refusal(&self, key: &FileKey) -> Option<String> {
        let failure = self.files.get(key)?.failure.as_ref()?;
        Some(format!(
            "it has changes that couldn't be saved yet ({}), so they're kept and saving is tried \
             again",
            failure.message
        ))
    }

    /// Puts the unsaved values on top of `config`.
    pub(super) fn overlay(&self, config: &mut Config) {
        for (key, unsaved) in &self.files {
            match (key, &unsaved.draft) {
                (FileKey::Settings, FileValue::Settings(settings)) => {
                    config.settings = (**settings).clone();
                }
                (FileKey::Profile(id), FileValue::Profile(profile)) => {
                    config.profiles.insert(id.clone(), profile.0.clone());
                }
                _ => {}
            }
        }
    }

    /// These files were saved.
    fn saved(&mut self, saved: &BTreeSet<FileKey>) {
        self.files.retain(|key, _| !saved.contains(key));
    }

    /// The files to save, profiles first and then the settings (the order edits write in).
    fn to_save(&self, which: Which, now: Instant) -> Vec<FileKey> {
        let wanted = |unsaved: &Unsaved| match which {
            Which::All => true,
            Which::Due => unsaved.due() <= now,
            Which::NotFailed => unsaved.failure.is_none(),
            Which::Rebased => false,
        };
        let files = self.files.iter().filter(|(_, unsaved)| wanted(unsaved));
        let mut keys: Vec<FileKey> = files.map(|(key, _)| key.clone()).collect();
        keys.sort_by_key(|key| matches!(key, FileKey::Settings));
        keys
    }

    /// A file whose unsaved change was put on top of a hand edit, and isn't saved yet.
    fn rebased(&self, except: &BTreeSet<FileKey>) -> Option<FileKey> {
        let mut files = self.files.iter();
        let found = files.find(|(key, unsaved)| unsaved.rebased && !except.contains(*key));
        found.map(|(key, _)| key.clone())
    }
}

/// The value of `key` in `config`.
fn value_of(config: &Config, key: &FileKey) -> Option<FileValue> {
    match key {
        FileKey::Settings => Some(FileValue::Settings(Box::new(config.settings.clone()))),
        FileKey::Profile(id) => config
            .profiles
            .get(id)
            .cloned()
            .map(|profile| FileValue::Profile(ProfileFile(profile))),
    }
}

/// Every profile in the form its file gives it.
fn loaded(config: &mut Config) {
    for profile in config.profiles.values_mut() {
        *profile = ProfileFile(profile.clone()).as_loaded().0;
    }
}

pub(super) fn changed_again() -> EditError {
    EditError::Invalid(
        "the files kept changing while the edit was made, so it wasn't: try again".to_owned(),
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Direction {
    Undo,
    Redo,
}

/// Which unsaved files to save.
#[derive(Clone, Copy)]
enum Which {
    /// All of them, even those that failed and aren't due.
    All,
    /// Those that are due: a normal save whose time has come, or a failed one to try again.
    Due,
    /// Those that haven't failed, before an edit, undo or redo: a failed file waits for its time
    /// (an edit that touches it is refused).
    NotFailed,
    /// Only those that were just put on top of a hand edit.
    Rebased,
}

// ---- The edits ----

impl<F: Fs> Core<F> {
    /// Makes an edit. `files` lists every file `change` may touch; a change to any other file is
    /// an error. The edit is refused if a file it changes has an error, or any other reason
    /// `refusal` gives.
    ///
    /// A [`Pace::Discrete`] edit is saved before this returns, and is an undo step of its own. If
    /// it can't be saved nothing changes. A [`Pace::Continuous`] edit is live at once and saved
    /// soon (see [`Core::tick`]).
    ///
    /// Blocks on file access, and waits with `fs.pause` if a file is locked.
    pub fn edit(
        &mut self,
        files: &[FileKey],
        meta: EditMeta,
        change: Change,
        now: Now,
    ) -> Result<(), EditError> {
        let mut change = Some(change);
        let mut first: Option<(Config, Config)> = None;
        let mut build = |core: &Core<F>, fresh: &Config| -> Result<Config, EditError> {
            let Some(change) = change.take() else {
                // Started again after a hand edit: the same change, as a merge.
                let Some((before, after)) = &first else {
                    return Err(changed_again());
                };
                return core.apply_again(before, after, fresh);
            };
            let mut after = fresh.clone();
            change(&mut after).map_err(EditError::Invalid)?;
            loaded(&mut after);
            first = Some((fresh.clone(), after.clone()));
            Ok(after)
        };
        self.run_edit(&meta, Some(files), now, &mut build)
    }

    /// Saves the settings. `base` is what the editor started from and `draft` what it wants: only
    /// the difference is applied, so a hand edit made since `base` stays. Gives the settings that
    /// were saved.
    pub fn save_settings(
        &mut self,
        base: &AppSettings,
        draft: AppSettings,
        now: Now,
    ) -> Result<AppSettings, EditError> {
        let meta = EditMeta {
            label: "Settings".to_owned(),
            target: "settings".to_owned(),
            pace: Pace::Discrete,
        };
        let file = |settings: &AppSettings| SettingsFile(settings.clone());
        let mut build = |_: &Core<F>, current: &Config| -> Result<Config, EditError> {
            let Some(merged) = rebase(&file(base), &file(&draft), &file(&current.settings)) else {
                return Err(match file(&draft).check() {
                    Err(diagnostics) => invalid("settings.toml", &diagnostics),
                    Ok(()) => EditError::Invalid(merge_failed("the settings")),
                });
            };
            let mut after = current.clone();
            after.settings = merged.0;
            Ok(after)
        };
        self.run_edit(&meta, None, now, &mut build)?;
        Ok(self.current.settings.clone())
    }

    /// Adds the profile `id`, named `name` (its id if none is given, or the name is empty), whose
    /// parent is `parent`, if any. The id must not be taken, and the parent must exist.
    pub fn create_profile(
        &mut self,
        id: ProfileId,
        name: Option<String>,
        parent: Option<ProfileId>,
        now: Now,
    ) -> Result<(), EditError> {
        let name = name
            .map(|name| name.trim().to_owned())
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| id.as_str().to_owned());
        let meta = EditMeta {
            label: format!("Created profile {name}"),
            target: "profiles".to_owned(),
            pace: Pace::Discrete,
        };
        let mut build = |_: &Core<F>, current: &Config| -> Result<Config, EditError> {
            if current.profiles.contains_key(&id) {
                return Err(EditError::Invalid(format!(
                    "there's already a profile {}",
                    id.as_str()
                )));
            }
            if let Some(parent) = &parent
                && !current.profiles.contains_key(parent)
            {
                return Err(EditError::Invalid(format!(
                    "there's no profile {}",
                    parent.as_str()
                )));
            }
            let mut after = current.clone();
            let mut profile = default_profile();
            profile.name.clone_from(&name);
            profile.parent.clone_from(&parent);
            after.profiles.insert(id.clone(), profile);
            Ok(after)
        };
        self.run_edit(&meta, None, now, &mut build)
    }

    /// Undoes the newest step and says what it was called, or `None` if there's nothing to undo.
    /// If a file can't be changed or saved, nothing changes, history included.
    pub fn undo(&mut self, now: Now) -> Result<Option<String>, EditError> {
        self.step(Direction::Undo, now)
    }

    /// Redoes the newest undone step. See [`Core::undo`].
    pub fn redo(&mut self, now: Now) -> Result<Option<String>, EditError> {
        self.step(Direction::Redo, now)
    }

    /// Drops the newest undo step without undoing it, for one that can't be undone, so the older
    /// ones can be reached. Says what it was called, or `None` if there's nothing to undo. The
    /// files aren't touched.
    pub fn skip(&mut self) -> Option<String> {
        self.history.skip()
    }

    /// Ends the run of continuous edits, so the next one is a step of its own, and saves what's
    /// pending, every file on its own. If any can't be saved the others still are, and this gives
    /// the first error.
    pub fn checkpoint(&mut self, now: Now) -> Result<(), EditError> {
        self.history.close();
        self.save_files(Which::All, now)
    }

    /// Saves the files whose save is due, or is to be tried again. Each file is on its own: one
    /// that can't be saved doesn't hold up the others, nor is tried again before its time.
    pub fn tick(&mut self, now: Now) {
        // A failure is kept for the status and logged.
        let _ = self.save_files(Which::Due, now);
    }

    /// When [`Core::tick`] next has something to do, if it has: the earliest of every file's
    /// normal save and every failed file's next try.
    pub fn next_deadline(&self) -> Option<Instant> {
        self.edits.files.values().map(Unsaved::due).min()
    }

    /// Saves what's pending, every file on its own. What can't be saved (a file with an error,
    /// say) is written to the backup folder as a copy kept aside, and the path is logged.
    pub fn shutdown(&mut self, now: Now) {
        let _ = self.save_files(Which::All, now);
        for (key, unsaved) in std::mem::take(&mut self.edits.files) {
            self.keep_aside(&key, &unsaved.draft, now);
        }
    }

    /// Writes an unsaved change to the backup folder, as a file of its own, and says where.
    fn keep_aside(&self, key: &FileKey, draft: &FileValue, now: Now) -> Option<PathBuf> {
        let name = self.display_name(key);
        let text = match draft {
            FileValue::Settings(settings) => SettingsFile((**settings).clone()).patch(""),
            FileValue::Profile(profile) => profile.patch(""),
        };
        let Ok(text) = text else {
            warn!(file = %name, "unsaved changes can't be set aside: they can't be written as a file");
            return None;
        };
        let kept = self
            .backups
            .keep(&self.fs, &name, "unsaved", text.as_bytes(), now.wall);
        match kept {
            Ok(path) => {
                warn!(file = %name, kept = %path.display(), "unsaved changes were set aside");
                Some(path)
            }
            Err(e) => {
                warn!(file = %name, error = %e, "unsaved changes couldn't be set aside");
                None
            }
        }
    }

    // ---- Running an edit ----

    /// Runs an edit: `build` gives the config the edit wants from the config in use, and is called
    /// again after a hand edit got in the way. `allowed` is the files it may change, if it says.
    fn run_edit(
        &mut self,
        meta: &EditMeta,
        allowed: Option<&[FileKey]>,
        now: Now,
        build: &mut BuildEdit<'_, F>,
    ) -> Result<(), EditError> {
        if meta.pace == Pace::Discrete {
            self.flush(now);
        }
        for _ in 0..ATTEMPTS {
            self.rescan(now);
            let before = self.snapshot();
            let mut after = build(self, &before)?;
            loaded(&mut after);
            let keys = changed_files(&before, &after);
            if keys.is_empty() {
                return Ok(());
            }
            for key in &keys {
                if allowed.is_some_and(|files| !files.contains(key)) {
                    return Err(EditError::Invalid(format!(
                        "the change touched {}, which it didn't list",
                        self.display_name(key)
                    )));
                }
            }
            self.fit(&keys)?;
            let after = Arc::new(after);
            if meta.pace == Pace::Continuous {
                return self.go_live(meta, before, after, &keys, now);
            }
            // A one-off edit is saved before it's live.
            let target = Target {
                config: after,
                scope: keys.clone(),
                force: BTreeSet::new(),
                order: Order::Forward,
            };
            match self.write_config(&target, now) {
                Ok(()) => {
                    self.edits.dropped.clear();
                    let after = self.finish_write(&keys);
                    if *after != *before {
                        let step = Step {
                            label: meta.label.clone(),
                            target: Some(meta.target.clone()),
                            before,
                            after,
                        };
                        self.history.push(step);
                    }
                    return Ok(());
                }
                Err(Failure::Changed) => {}
                Err(Failure::Error(e)) => return Err(e),
            }
        }
        Err(changed_again())
    }

    /// Whether every file in `keys` can be changed right now.
    fn fit(&self, keys: &BTreeSet<FileKey>) -> Result<(), EditError> {
        for key in keys {
            if let Some(reason) = self.refusal(key) {
                return Err(EditError::Refused {
                    file: self.display_name(key),
                    reason,
                });
            }
        }
        Ok(())
    }

    /// The config an edit wants, worked out again on `fresh` (after a hand edit) from what the
    /// first try changed (`before` to `after`).
    fn apply_again(
        &self,
        before: &Config,
        after: &Config,
        fresh: &Config,
    ) -> Result<Config, EditError> {
        let keys = changed_files(before, after);
        let mut out = fresh.clone();
        if keys.contains(&FileKey::Settings) {
            let merged = rebase(
                &SettingsFile(before.settings.clone()),
                &SettingsFile(after.settings.clone()),
                &SettingsFile(fresh.settings.clone()),
            )
            .ok_or_else(|| EditError::Invalid(merge_failed("the settings")))?;
            out.settings = merged.0;
        }
        for key in &keys {
            let FileKey::Profile(id) = key else {
                continue;
            };
            match (
                before.profiles.get(id),
                after.profiles.get(id),
                fresh.profiles.get(id),
            ) {
                (Some(before), Some(after), Some(fresh)) => {
                    let merged = rebase(
                        &ProfileFile(before.clone()),
                        &ProfileFile(after.clone()),
                        &ProfileFile(fresh.clone()),
                    )
                    .ok_or_else(|| EditError::Invalid(merge_failed(&self.display_name(key))))?;
                    out.profiles.insert(id.clone(), merged.0);
                }
                // A removal stands, whatever was edited.
                (_, None, _) => {
                    out.profiles.remove(id);
                }
                // A profile added again (after a hand edit made no profile of that id).
                (None, Some(after), None) => {
                    out.profiles.insert(id.clone(), after.clone());
                }
                _ => {
                    return Err(EditError::Invalid(format!(
                        "{} changed while the edit was made",
                        self.display_name(key)
                    )));
                }
            }
        }
        Ok(out)
    }

    /// After files were written: updates what depends on them, and gives the config in use. It's
    /// the same `Arc` if the values didn't change.
    pub(super) fn finish_write(&mut self, saved: &BTreeSet<FileKey>) -> Arc<Config> {
        self.edits.saved(saved);
        let config = self.build_config();
        if config != *self.current {
            self.current = Arc::new(config);
        }
        self.report();
        self.snapshot()
    }

    // ---- Continuous edits ----

    /// Makes a continuous edit live. It's saved later, but is checked now, so that one that
    /// couldn't be saved is refused when it's made.
    fn go_live(
        &mut self,
        meta: &EditMeta,
        before: Arc<Config>,
        after: Arc<Config>,
        keys: &BTreeSet<FileKey>,
        now: Now,
    ) -> Result<(), EditError> {
        for key in keys {
            if value_of(&after, key).is_none() {
                return Err(EditError::Invalid(
                    "a profile can only be removed by an edit that's saved at once".to_owned(),
                ));
            }
            let target = Target {
                config: Arc::clone(&after),
                scope: BTreeSet::from([key.clone()]),
                force: BTreeSet::new(),
                order: Order::Forward,
            };
            // A file's first unsaved change is tried in full, to see that its layout can be
            // edited. The rest need only be valid.
            if self.edits.is_unsaved(key) {
                self.check_value(key, &after)?;
            } else {
                self.plan_writes(&target)?;
            }
        }
        let mut starts = Vec::new();
        for key in keys {
            if !self.edits.is_unsaved(key)
                && let (Some(base), Some(draft)) = (value_of(&before, key), value_of(&after, key))
            {
                let seen = self.file_value(key);
                starts.push((key.clone(), base, seen, draft));
            }
        }
        for (key, base, seen, draft) in starts {
            let (since, last, rebased, failure) = (now.mono, now.mono, false, None);
            let unsaved = Unsaved {
                base,
                seen,
                draft,
                since,
                last,
                rebased,
                failure,
            };
            self.edits.files.insert(key, unsaved);
        }
        for key in keys {
            if let (Some(unsaved), Some(draft)) =
                (self.edits.files.get_mut(key), value_of(&after, key))
            {
                unsaved.draft = draft;
                unsaved.last = now.mono;
            }
        }
        self.edits.dropped.clear();
        self.current = Arc::new(self.build_config());
        self.history.record(Step {
            label: meta.label.clone(),
            target: Some(meta.target.clone()),
            before,
            after: Arc::clone(&self.current),
        });
        Ok(())
    }

    /// Checks that the value of `key` in `config` is valid.
    fn check_value(&self, key: &FileKey, config: &Config) -> Result<(), EditError> {
        let name = self.display_name(key);
        let checked = match value_of(config, key) {
            Some(FileValue::Settings(settings)) => SettingsFile(*settings).check(),
            Some(FileValue::Profile(profile)) => profile.check(),
            None => Ok(()),
        };
        checked.map_err(|diagnostics| invalid(&name, &diagnostics))
    }

    /// What the file holds now, as far as edits go (`None`: there's no file).
    pub(super) fn file_value(&self, key: &FileKey) -> Option<FileValue> {
        match key {
            FileKey::Settings => Some(FileValue::Settings(Box::new(self.file_settings()))),
            FileKey::Profile(id) => {
                let good = self.profiles.get(id)?.file.good.as_ref()?;
                Some(FileValue::Profile(good.value.clone()))
            }
        }
    }

    /// Saves unsaved files, each on its own, and gives the first error. A file that fails is
    /// kept, marked, and tried again later; the others are still saved. A file that was put on top
    /// of a hand edit while this ran is saved too.
    fn save_files(&mut self, which: Which, now: Now) -> Result<(), EditError> {
        let mut queue = self.edits.to_save(which, now.mono);
        let mut tried = BTreeSet::new();
        let mut first_error = None;
        loop {
            let next = queue.iter().find(|key| !tried.contains(*key)).cloned();
            let Some(key) = next.or_else(|| self.edits.rebased(&tried)) else {
                break;
            };
            tried.insert(key.clone());
            if let Err(e) = self.save_file(&key, now) {
                first_error.get_or_insert(e);
            }
            queue.retain(|queued| self.edits.is_unsaved(queued));
        }
        first_error.map_or(Ok(()), Err)
    }

    /// Saves one unsaved file: first any hand edits are taken in (the unsaved values go on top of
    /// them), then it's written. If that fails, the change stays live and unsaved, the file is
    /// refused further edits, and [`Core::next_deadline`] says when to try again.
    fn save_file(&mut self, key: &FileKey, now: Now) -> Result<(), EditError> {
        let saved = BTreeSet::from([key.clone()]);
        for _ in 0..ATTEMPTS {
            self.rescan_inner(now);
            let Some(unsaved) = self.edits.files.get_mut(key) else {
                return Ok(());
            };
            unsaved.rebased = false;
            if let Some(reason) = self.base_refusal(key) {
                let file = self.display_name(key);
                return Err(self.save_failed(key, EditError::Refused { file, reason }, now));
            }
            let target = Target {
                config: self.snapshot(),
                scope: saved.clone(),
                force: BTreeSet::new(),
                order: Order::Forward,
            };
            match self.write_config(&target, now) {
                Ok(()) => {
                    self.finish_write(&saved);
                    return Ok(());
                }
                Err(Failure::Changed) => {}
                Err(Failure::Error(e)) => return Err(self.save_failed(key, e, now)),
            }
        }
        Err(self.save_failed(key, changed_again(), now))
    }

    fn save_failed(&mut self, key: &FileKey, error: EditError, now: Now) -> EditError {
        let message = error.to_string();
        if let Some(unsaved) = self.edits.files.get_mut(key) {
            let last = unsaved.failure.as_ref();
            // Said once: the same failure on every retry would fill the log.
            if last.is_none_or(|last| last.message != message) {
                warn!(error = %error, "could not save changes, which stay live until they can be saved");
            }
            let failures = last.map_or(0, |last| last.failures).saturating_add(1);
            unsaved.failure = Some(SaveFailure {
                message,
                failures,
                retry_at: now.mono + retry_after(failures),
            });
        }
        error
    }

    /// Saves what a hand edit just had unsaved changes put on top of.
    pub(super) fn save_after_hand_edit(&mut self, now: Now) {
        // A failure is kept for the status and logged.
        let _ = self.save_files(Which::Rebased, now);
    }

    fn flush(&mut self, now: Now) {
        // A failure is kept for the status and logged.
        let _ = self.save_files(Which::NotFailed, now);
    }

    /// After a look at the files: puts each unsaved change on top of its file if a hand edit
    /// changed it. That's the hand edit's own step, because the config built next has the result.
    /// One that can't be put on top is set aside in the backup folder and dropped, with a note.
    /// Says whether any is still to be saved.
    pub(super) fn rebase_unsaved(&mut self, now: Now) -> bool {
        let keys: Vec<FileKey> = self.edits.files.keys().cloned().collect();
        for key in keys {
            let file_now = self.file_value(&key);
            let Some(unsaved) = self.edits.files.get_mut(&key) else {
                continue;
            };
            if file_now == unsaved.seen {
                continue;
            }
            let why = match file_now {
                None => "the file was deleted by hand",
                Some(_) => "they couldn't be combined with an edit made by hand",
            };
            if unsaved.put_on_top(file_now) {
                unsaved.rebased = true;
                continue;
            }
            let Some(lost) = self.edits.files.remove(&key) else {
                continue;
            };
            let name = self.display_name(&key);
            let kept = match self.keep_aside(&key, &lost.draft, now) {
                Some(path) => format!("a copy is in {}", path.display()),
                None => "a copy couldn't be set aside".to_owned(),
            };
            warn!(file = %name, "unsaved changes were dropped: {why}");
            self.edits.dropped.push(format!(
                "unsaved changes to {name} were dropped: {why} ({kept})"
            ));
        }
        self.edits.files.values().any(|unsaved| unsaved.rebased)
    }

    /// What's wrong with the edits: those dropped, and each file that can't be saved.
    pub(super) fn edit_problems(&self) -> Vec<String> {
        let mut problems = self.edits.dropped.clone();
        for (key, unsaved) in &self.edits.files {
            if let Some(failure) = &unsaved.failure {
                problems.push(format!(
                    "changes to {} aren't saved: {}; saving is tried again",
                    self.display_name(key),
                    failure.message
                ));
            }
        }
        problems
    }

    // ---- Undo and redo ----

    fn step(&mut self, direction: Direction, now: Now) -> Result<Option<String>, EditError> {
        self.flush(now);
        for _ in 0..ATTEMPTS {
            self.rescan(now);
            let next = match direction {
                Direction::Undo => self.history.next_undo(),
                Direction::Redo => self.history.next_redo(),
            };
            let Some(step) = next else {
                return Ok(None);
            };
            let label = step.label.clone();
            let (from, to) = match direction {
                Direction::Undo => (Arc::clone(&step.after), Arc::clone(&step.before)),
                Direction::Redo => (Arc::clone(&step.before), Arc::clone(&step.after)),
            };
            let order = match direction {
                Direction::Undo => Order::Reverse,
                Direction::Redo => Order::Forward,
            };
            let target = self.restore_target(&from, &to, order)?;
            self.fit(&target.scope)?;
            // A profile that was removed isn't known any more: its file is made again.
            for key in &target.scope {
                if let FileKey::Profile(id) = key {
                    self.profiles
                        .entry(id.clone())
                        .or_insert_with(|| ProfileEntry::new(false));
                }
            }
            match self.write_config(&target, now) {
                Ok(()) => {
                    self.edits.dropped.clear();
                    self.finish_write(&target.scope);
                    match direction {
                        Direction::Undo => self.history.undone(),
                        Direction::Redo => self.history.redone(),
                    }
                    return Ok(Some(label));
                }
                Err(Failure::Changed) => {}
                Err(Failure::Error(e)) => return Err(e),
            }
        }
        Err(changed_again())
    }

    /// What to write to go from `from` to `to`, a step's two configs, on top of what's in the files
    /// now.
    fn restore_target(
        &self,
        from: &Config,
        to: &Config,
        order: Order,
    ) -> Result<Target, EditError> {
        let current = self.snapshot();
        let mut config = (*current).clone();
        let mut scope = BTreeSet::new();
        let mut force = BTreeSet::new();
        let changed = changed_files(from, to);
        if changed.contains(&FileKey::Settings) {
            config.settings = if current.settings == from.settings {
                to.settings.clone()
            } else {
                rebase(
                    &SettingsFile(from.settings.clone()),
                    &SettingsFile(to.settings.clone()),
                    &SettingsFile(current.settings.clone()),
                )
                .map(|merged| merged.0)
                .ok_or_else(|| EditError::Invalid(merge_failed("the settings")))?
            };
            scope.insert(FileKey::Settings);
        }
        for key in &changed {
            let FileKey::Profile(id) = key else {
                continue;
            };
            let name = self.display_name(key);
            // The file as it is now.
            let file_now = self
                .profiles
                .get(id)
                .and_then(|slot| slot.file.good.as_ref())
                .map(|good| &good.value);
            match (from.profiles.get(id), to.profiles.get(id)) {
                (Some(was), Some(wanted)) => {
                    let (was, wanted) = (ProfileFile(was.clone()), ProfileFile(wanted.clone()));
                    let value = match file_now {
                        Some(now) if *now == was => wanted.clone(),
                        Some(now) => rebase(&was, &wanted, now)
                            .ok_or_else(|| EditError::Invalid(merge_failed(&name)))?,
                        None => wanted.clone(),
                    };
                    config.profiles.insert(id.clone(), value.0);
                }
                (Some(_), None) => {
                    if file_now.is_none() {
                        continue;
                    }
                    config.profiles.remove(id);
                    force.insert(key.clone());
                }
                (None, Some(wanted)) => {
                    // The file has come back by hand since: it stays.
                    if file_now.is_some() {
                        continue;
                    }
                    config.profiles.insert(id.clone(), wanted.clone());
                }
                (None, None) => continue,
            }
            scope.insert(key.clone());
        }
        Ok(Target {
            config: Arc::new(config),
            scope,
            force,
            order,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::io;

    use tavo_core::config::Profile;

    use super::super::core::tests::{
        Env, SETTINGS_OFF, SETTINGS_ON, at, at_ms, file_status, names, steps,
    };
    use super::super::test_fs::{Op, TestFs};
    use super::*;

    type TestCore = Core<TestFs>;

    fn id(name: &str) -> ProfileId {
        ProfileId::new(name).unwrap()
    }

    fn meta(pace: Pace) -> EditMeta {
        EditMeta {
            label: "A change".to_owned(),
            target: "test".to_owned(),
            pace,
        }
    }

    /// A profile file's text: its name only, so every other value is its default.
    fn profile_text(name: &str) -> String {
        format!("version = 1\nname = \"{name}\"\n")
    }

    /// Edits profile `name`'s file.
    fn edit_profile(
        core: &mut TestCore,
        name: &str,
        pace: Pace,
        now: Now,
        change: impl FnOnce(&mut Profile) + Send + 'static,
    ) -> Result<(), EditError> {
        let profile_id = id(name);
        let key = FileKey::Profile(profile_id.clone());
        let change: Change = Box::new(move |config| {
            let profile = config
                .profiles
                .get_mut(&profile_id)
                .ok_or_else(|| "no such profile".to_owned())?;
            change(profile);
            Ok(())
        });
        // Each profile is a target of its own, so that edits of two profiles are two steps.
        let meta = EditMeta {
            target: format!("test {name}"),
            ..meta(pace)
        };
        core.edit(&[key], meta, change, now)
    }

    fn rename(core: &mut TestCore, profile: &str, name: &str, now: Now) -> Result<(), EditError> {
        let name = name.to_owned();
        edit_profile(core, profile, Pace::Discrete, now, move |p| p.name = name)
    }

    /// One move of a slider: the name becomes `v{value}`, live.
    fn drag(core: &mut TestCore, profile: &str, value: u8, now: Now) -> Result<(), EditError> {
        edit_profile(core, profile, Pace::Continuous, now, move |p| {
            p.name = format!("v{value}");
        })
    }

    fn live_name(core: &TestCore, profile: &str) -> String {
        core.snapshot().profiles[&id(profile)].name.clone()
    }

    /// What profile `name`'s file holds.
    fn saved(env: &Env, profile: &str) -> Profile {
        ProfileFile::read(&env.read(&env.profile_path(profile)))
            .unwrap()
            .value
            .0
    }

    fn saved_name(env: &Env, profile: &str) -> String {
        saved(env, profile).name
    }

    /// Every backup: its name and text.
    fn backup_files(env: &Env) -> Vec<(String, String)> {
        let dir = env.data().join("backups");
        let text = |name: String| {
            let bytes = std::fs::read(dir.join(&name)).unwrap();
            (name, String::from_utf8_lossy(&bytes).into_owned())
        };
        names(&dir).into_iter().map(text).collect()
    }

    /// The profile's name in each config of the history: `before` and `after` of each step.
    fn step_names(core: &TestCore, profile: &str) -> Vec<String> {
        let profile = id(profile);
        let name = |config: &Config| config.profiles[&profile].name.clone();
        core.history.configs().map(name).collect()
    }

    #[test]
    fn a_one_off_edit_is_saved_and_a_hand_edit_before_it_is_its_own_step() {
        let env = Env::new();
        let mine = |name: &str| format!("# my profile\n{}", profile_text(name));
        env.write(&env.settings(), SETTINGS_OFF);
        env.write(&env.profile_path("main"), &mine("First"));
        let mut core = env.open();

        // A hand edit comes just before the edit: its own step, and the comment stays.
        env.write(&env.profile_path("main"), &mine("Hand"));
        rename(&mut core, "main", "Edited", at(1)).unwrap();
        assert_eq!(env.read(&env.profile_path("main")), mine("Edited"));
        assert_eq!(live_name(&core, "main"), "Edited");
        assert_eq!(steps(&core), 2);
        assert_eq!(
            step_names(&core, "main"),
            ["First", "Hand", "Hand", "Edited"]
        );
        assert_eq!(core.history.last().unwrap().label, "A change");
        assert_eq!(core.history.status(), (true, false));
        // The old file was backed up first.
        let backups = backup_files(&env);
        assert_eq!(backups.len(), 1);
        assert!(backups[0].0.starts_with("profiles-main-"));
        assert_eq!(backups[0].1, mine("Hand"));
        // What was written isn't a hand edit.
        let now = core.snapshot();
        core.rescan(at(2));
        assert!(Arc::ptr_eq(&now, &core.snapshot()));
        assert_eq!(steps(&core), 2);

        // An edit that changes nothing isn't a step, and an edit clears redo.
        rename(&mut core, "main", "Edited", at(3)).unwrap();
        assert_eq!(steps(&core), 2);
        assert_eq!(core.undo(at(4)).unwrap().as_deref(), Some("A change"));
        assert_eq!(core.history.status(), (true, true));
        rename(&mut core, "main", "Again", at(5)).unwrap();
        assert_eq!(core.history.status(), (true, false));

        // A file with an error is never written, and the edit says which.
        let broken = "this isn't [ toml\n";
        env.write(&env.profile_path("main"), broken);
        let before = core.snapshot();
        let err = rename(&mut core, "main", "Nope", at(6)).unwrap_err();
        assert!(matches!(&err, EditError::Refused { file, .. } if file == "profiles/main.toml"));
        assert_eq!(env.read(&env.profile_path("main")), broken);
        assert!(Arc::ptr_eq(&before, &core.snapshot()));
        assert_eq!(core.history.status(), (true, false));
        // So are broken settings, for a change to the settings.
        let flip = || -> Change {
            Box::new(|config| {
                config.settings.auto_switch = !config.settings.auto_switch;
                Ok(())
            })
        };
        let settings = [FileKey::Settings];
        env.write(&env.settings(), broken);
        let err = core
            .edit(&settings, meta(Pace::Discrete), flip(), at(7))
            .unwrap_err();
        assert!(matches!(&err, EditError::Refused { file, .. } if file == "settings.toml"));
        env.write(&env.settings(), SETTINGS_OFF);

        // A change to a file the edit didn't list is an error, and nothing is written.
        env.write(&env.profile_path("main"), &mine("Fixed"));
        let own = [FileKey::Profile(id("main"))];
        let err = core
            .edit(&own, meta(Pace::Discrete), flip(), at(9))
            .unwrap_err();
        assert!(matches!(&err, EditError::Invalid(why) if why.contains("settings.toml")));
        assert_eq!(env.read(&env.settings()), SETTINGS_OFF);
    }

    #[test]
    fn a_locked_file_is_retried_and_if_it_stays_locked_nothing_changes() {
        let env = Env::new();
        env.write(&env.profile_path("main"), &profile_text("First"));
        let mut core = env.open();
        let before = core.snapshot();
        let path = env.profile_path("main");

        // Locked every time: tried again three times, then the edit fails and nothing changes.
        env.fs
            .fail_with(Op::Replace, &path, 4, || io::Error::from_raw_os_error(32));
        let err = rename(&mut core, "main", "Edited", at(1)).unwrap_err();
        assert!(matches!(&err, EditError::Save { file, .. } if file == "profiles/main.toml"));
        assert_eq!(env.fs.pauses().len(), 3);
        assert_eq!(env.read(&path), profile_text("First"));
        assert!(Arc::ptr_eq(&before, &core.snapshot()));
        assert_eq!(core.history.status(), (false, false));
        assert_eq!(names(path.parent().unwrap()), ["default.toml", "main.toml"]);

        // Locked for a moment (access denied, as an editor's save can cause): saved.
        env.fs
            .fail_with(Op::Replace, &path, 2, || io::Error::from_raw_os_error(5));
        rename(&mut core, "main", "Edited", at(2)).unwrap();
        assert_eq!(env.fs.pauses().len(), 5);
        assert_eq!(saved_name(&env, "main"), "Edited");
        assert_eq!(steps(&core), 1);

        // A read-only file has no error code and isn't tried again.
        env.fs.fail(Op::Replace, &path, 1);
        let before = core.snapshot();
        let err = rename(&mut core, "main", "Third", at(3)).unwrap_err();
        assert!(matches!(&err, EditError::Save { .. }));
        assert_eq!(env.fs.pauses().len(), 5);
        assert_eq!(saved_name(&env, "main"), "Edited");
        assert!(Arc::ptr_eq(&before, &core.snapshot()));
        assert_eq!(steps(&core), 1);

        // A file that's changed by hand just before the write is merged with, not overwritten:
        // the edit is made again on top of it, after the hand edit's own step.
        let hand = format!("# mine\n{}apps = [\"game.exe\"]\n", profile_text("Hand"));
        let (hand_path, hand_text) = (path.clone(), hand.clone());
        env.fs.before(Op::Replace, &path, move || {
            std::fs::write(&hand_path, &hand_text).unwrap();
        });
        edit_profile(&mut core, "main", Pace::Discrete, at(4), |p| {
            p.auto_switch = false;
        })
        .unwrap();
        let file = saved(&env, "main");
        assert_eq!(file.name, "Hand");
        assert_eq!(file.apps, ["game.exe"]);
        assert!(!file.auto_switch);
        assert!(env.read(&path).starts_with("# mine\n"));
        assert_eq!(steps(&core), 3);
    }

    #[test]
    fn continuous_edits_are_saved_on_time_and_at_shutdown_as_one_step() {
        let env = Env::new();
        env.write(&env.profile_path("main"), &profile_text("First"));
        let mut core = env.open();
        let t = |ms: u64| at_ms(10_000 + ms);
        let path = env.profile_path("main");

        // A drag: live at once, nothing saved yet, one step.
        for (i, value) in [40, 30, 20].into_iter().enumerate() {
            drag(&mut core, "main", value, t(100 * i as u64)).unwrap();
        }
        assert_eq!(live_name(&core, "main"), "v20");
        assert_eq!(steps(&core), 1);
        assert_eq!(env.read(&path), profile_text("First"));
        assert!(file_status(&core, &path).unsaved_changes);
        assert_eq!(core.next_deadline(), Some(t(200).mono + SAVE_QUIET));
        core.tick(t(699));
        assert_eq!(env.read(&path), profile_text("First"));
        core.tick(t(700));
        assert_eq!(saved_name(&env, "main"), "v20");
        assert!(!file_status(&core, &path).unsaved_changes);
        assert_eq!(core.next_deadline(), None);
        assert_eq!(steps(&core), 1);

        // Moving on after a save is still the same step. In a long drag a save is due every
        // two seconds, however busy it is.
        for i in 0..5u64 {
            drag(&mut core, "main", 90 - i as u8, t(5_000 + 400 * i)).unwrap();
        }
        assert_eq!(steps(&core), 1);
        assert_eq!(core.next_deadline(), Some(t(5_000).mono + SAVE_LONGEST));
        core.tick(t(6_999));
        assert_eq!(saved_name(&env, "main"), "v20");
        core.tick(t(7_000));
        assert_eq!(saved_name(&env, "main"), "v86");

        // At shutdown what's pending is saved.
        drag(&mut core, "main", 10, t(8_000)).unwrap();
        core.shutdown(t(8_001));
        assert_eq!(saved_name(&env, "main"), "v10");
        assert_eq!(steps(&core), 1);

        // A one-off edit saves what's pending first, and ends the run.
        let mut core = env.open();
        drag(&mut core, "main", 70, t(20_000)).unwrap();
        rename(&mut core, "main", "Named", t(20_010)).unwrap();
        assert_eq!(saved_name(&env, "main"), "Named");
        assert_eq!(steps(&core), 2);
        drag(&mut core, "main", 60, t(20_020)).unwrap();
        assert_eq!(steps(&core), 3);
        core.checkpoint(t(20_030)).unwrap();
        assert_eq!(saved_name(&env, "main"), "v60");
        drag(&mut core, "main", 50, t(20_040)).unwrap();
        assert_eq!(steps(&core), 4);
    }

    #[test]
    fn a_hand_edit_before_a_drag_is_saved_keeps_both_and_is_undone_first() {
        let env = Env::new();
        env.write(&env.profile_path("main"), &profile_text("First"));
        let mut core = env.open();
        let t = |ms: u64| at_ms(10_000 + ms);
        let path = env.profile_path("main");

        drag(&mut core, "main", 20, t(0)).unwrap();
        drag(&mut core, "main", 25, t(100)).unwrap();
        // The hand edit adds an app while the drag isn't saved.
        env.write(
            &path,
            &format!("# mine\n{}apps = [\"game.exe\"]\n", profile_text("First")),
        );
        core.rescan(t(200));
        // Both are in the file, which was saved at once, with the comment.
        let file = saved(&env, "main");
        assert_eq!(file.name, "v25");
        assert_eq!(file.apps, ["game.exe"]);
        assert!(env.read(&path).starts_with("# mine\n"));
        assert_eq!(live_name(&core, "main"), "v25");
        assert!(!file_status(&core, &path).unsaved_changes);
        // The drag's step stops where the hand edit came in. The hand edit is its own step.
        assert_eq!(steps(&core), 2);
        // More movement is a new step.
        drag(&mut core, "main", 30, t(300)).unwrap();
        assert_eq!(steps(&core), 3);
        core.checkpoint(t(400)).unwrap();

        // Undo reverses the newest first: the movement, then the hand edit, then the drag.
        core.undo(t(500)).unwrap();
        assert_eq!(saved_name(&env, "main"), "v25");
        core.undo(t(600)).unwrap();
        let file = saved(&env, "main");
        assert!(file.apps.is_empty());
        assert_eq!(file.name, "v25");
        assert!(env.read(&path).starts_with("# mine\n"));
        core.undo(t(700)).unwrap();
        assert_eq!(saved_name(&env, "main"), "First");
        assert_eq!(core.undo(t(800)).unwrap(), None);
        core.redo(t(900)).unwrap();
        core.redo(t(1000)).unwrap();
        assert_eq!(saved_name(&env, "main"), "v25");
        assert_eq!(saved(&env, "main").apps, ["game.exe"]);

        // A comment alone ends the run, and isn't a step.
        let mut core = env.open();
        drag(&mut core, "main", 11, t(20_000)).unwrap();
        env.write(&path, &format!("# more\n{}", env.read(&path)));
        core.rescan(t(20_100));
        assert_eq!(steps(&core), 1);
        drag(&mut core, "main", 12, t(20_200)).unwrap();
        assert_eq!(steps(&core), 2);
        core.tick(t(25_000));
        assert_eq!(saved_name(&env, "main"), "v12");
        assert!(env.read(&path).starts_with("# more\n"));
    }

    #[test]
    fn skip_drops_the_newest_step_without_writing() {
        let env = Env::new();
        env.write(&env.profile_path("main"), &profile_text("First"));
        let mut core = env.open();
        assert_eq!(core.skip(), None);
        rename(&mut core, "main", "Edited", at(1)).unwrap();
        env.write(
            &env.profile_path("main"),
            &format!("# mine\n{}", profile_text("Hand")),
        );
        core.rescan(at(2));
        assert_eq!(steps(&core), 2);
        let text = env.read(&env.profile_path("main"));

        assert_eq!(core.skip().as_deref(), Some("Edited profiles/main.toml"));
        assert_eq!(steps(&core), 1);
        assert_eq!(env.read(&env.profile_path("main")), text);
        assert_eq!(live_name(&core, "main"), "Hand");
        assert_eq!(backup_files(&env).len(), 1);
    }

    #[test]
    fn a_file_deleted_during_a_drag_stays_deleted_and_the_drag_is_kept_aside() {
        let env = Env::new();
        env.write(&env.profile_path("main"), &profile_text("First"));
        let mut core = env.open();
        let t = |ms: u64| at_ms(10_000 + ms);
        let path = env.profile_path("main");

        drag(&mut core, "main", 20, t(0)).unwrap();
        std::fs::remove_file(&path).unwrap();
        core.rescan(t(100));
        core.tick(t(5_000));
        assert!(!path.exists());
        assert_eq!(core.next_deadline(), None);
        assert!(!core.snapshot().profiles.contains_key(&id("main")));
        let problems = core.status().problems;
        assert!(problems.len() == 1 && problems[0].contains("deleted by hand"));
        let backups = backup_files(&env);
        assert_eq!(backups.len(), 1);
        assert!(backups[0].0.contains(".unsaved."));
        let kept = ProfileFile::read(&backups[0].1).unwrap().value;
        assert_eq!(kept.0.name, "v20");
    }

    #[test]
    fn retry_after_backs_off() {
        assert_eq!(retry_after(1), Duration::from_secs(2));
        assert_eq!(retry_after(2), Duration::from_secs(5));
        assert_eq!(retry_after(3), Duration::from_secs(15));
        assert_eq!(retry_after(9), Duration::from_secs(30));
    }

    #[test]
    fn a_read_only_file_fails_without_a_temporary_file_and_backs_off() {
        let env = Env::new();
        env.write(&env.profile_path("main"), &profile_text("First"));
        let mut core = env.open();
        let path = env.profile_path("main");
        let t = |ms: u64| at_ms(10_000 + ms);
        let mut read_only = std::fs::metadata(&path).unwrap().permissions();
        let original = read_only.clone();
        read_only.set_readonly(true);
        std::fs::set_permissions(&path, read_only).unwrap();

        drag(&mut core, "main", 20, t(0)).unwrap();
        let key = FileKey::Profile(id("main"));
        let mut due = t(500);
        for (tries, wait) in [(1, 2), (2, 5), (3, 15)] {
            core.tick(due);
            let failure = core.edits.files[&key].failure.as_ref().unwrap();
            assert_eq!(failure.failures, tries);
            assert_eq!(names(path.parent().unwrap()), ["default.toml", "main.toml"]);
            let next = core.next_deadline().unwrap();
            assert_eq!(next, due.mono + Duration::from_secs(wait));
            due = Now {
                mono: next,
                wall: due.wall + Duration::from_secs(wait),
            };
        }
        assert_eq!(env.read(&path), profile_text("First"));
        std::fs::set_permissions(&path, original).unwrap();
    }

    #[test]
    fn a_save_that_keeps_failing_is_retried_and_blocks_only_that_file() {
        let env = Env::new();
        env.write(&env.profile_path("main"), &profile_text("First"));
        env.write(&env.profile_path("other"), &profile_text("Second"));
        let mut core = env.open();
        let t = |ms: u64| at_ms(10_000 + ms);
        let (a, b) = (env.profile_path("main"), env.profile_path("other"));

        drag(&mut core, "main", 20, t(0)).unwrap();
        env.fs.fail(Op::Replace, &a, 1);
        core.tick(t(500));
        // Live, unsaved and said so; edits to the file are refused; the next try is later.
        assert_eq!(live_name(&core, "main"), "v20");
        assert_eq!(env.read(&a), profile_text("First"));
        assert!(file_status(&core, &a).unsaved_changes);
        assert!(file_status(&core, &a).edits_refused);
        assert!(!core.status().problems.is_empty());
        let err = drag(&mut core, "main", 30, t(600)).unwrap_err();
        assert!(matches!(&err, EditError::Refused { file, .. } if file == "profiles/main.toml"));
        assert_eq!(core.next_deadline(), Some(t(500).mono + retry_after(1)));
        core.tick(t(2_499));
        assert_eq!(env.read(&a), profile_text("First"));
        core.tick(t(2_500));
        assert_eq!(saved_name(&env, "main"), "v20");
        assert!(!file_status(&core, &a).unsaved_changes);
        assert!(core.status().problems.is_empty());

        // A file that can't be saved doesn't hold up the others. Profile 1 is dragged and then its
        // file is broken by hand; profile 2 is dragged meanwhile.
        let u = |ms: u64| at_ms(100_000 + ms);
        let broken = "this isn't [ toml\n";
        let good_a = env.read(&a);
        drag(&mut core, "main", 30, u(0)).unwrap();
        env.write(&a, broken);
        drag(&mut core, "other", 40, u(100)).unwrap();
        assert_eq!(core.next_deadline(), Some(u(500).mono));
        core.tick(u(500));
        assert!(file_status(&core, &a).unsaved_changes && file_status(&core, &a).edits_refused);
        assert!(!file_status(&core, &b).edits_refused);
        let problems = core.status().problems;
        assert!(problems.len() == 1 && problems[0].contains("profiles/main.toml"));
        // Profile 2's save is on time (its own 500 ms), and profile 1 isn't tried again before its
        // time.
        assert_eq!(saved_name(&env, "other"), "Second");
        assert_eq!(core.next_deadline(), Some(u(600).mono));
        core.tick(u(599));
        assert_eq!(saved_name(&env, "other"), "Second");
        core.tick(u(600));
        assert_eq!(saved_name(&env, "other"), "v40");
        assert!(!file_status(&core, &b).unsaved_changes);
        assert_eq!(env.read(&a), broken);
        assert_eq!(core.next_deadline(), Some(u(500).mono + retry_after(1)));

        // Profile 2 is still edited, as a run or one-off, and undone and redone; profile 1 is
        // refused, and so is undoing the step that touches it.
        drag(&mut core, "other", 30, u(700)).unwrap();
        let err = drag(&mut core, "main", 10, u(710)).unwrap_err();
        assert!(matches!(&err, EditError::Refused { file, .. } if file == "profiles/main.toml"));
        rename(&mut core, "other", "Named", u(720)).unwrap();
        assert_eq!(saved_name(&env, "other"), "Named");
        assert_eq!(core.undo(u(730)).unwrap().as_deref(), Some("A change"));
        core.redo(u(740)).unwrap();
        assert_eq!(saved_name(&env, "other"), "Named");
        core.undo(u(750)).unwrap();
        core.undo(u(760)).unwrap();
        assert_eq!(saved_name(&env, "other"), "Second");
        let status = core.history.status();
        let err = core.undo(u(770)).unwrap_err();
        assert!(matches!(&err, EditError::Refused { file, .. } if file == "profiles/main.toml"));
        assert_eq!(core.history.status(), status);
        core.redo(u(780)).unwrap();
        core.redo(u(790)).unwrap();
        assert_eq!(core.next_deadline(), Some(u(500).mono + retry_after(1)));

        // Profile 2 fails too: both are listed, and each is tried on its own time.
        drag(&mut core, "other", 10, u(800)).unwrap();
        let good_b = env.read(&b);
        env.write(&b, broken);
        core.tick(u(1_300));
        let problems = core.status().problems;
        assert_eq!(problems.len(), 2);
        assert!(
            problems[0].contains("profiles/main.toml")
                && problems[1].contains("profiles/other.toml")
        );
        assert_eq!(core.next_deadline(), Some(u(2_500).mono));
        // Profile 1's file is fixed: it's saved when its time comes, and its problem goes.
        env.write(&a, &good_a);
        core.tick(u(2_499));
        assert_eq!(saved_name(&env, "main"), "v20");
        core.tick(u(2_500));
        assert_eq!(saved_name(&env, "main"), "v30");
        assert!(!file_status(&core, &a).unsaved_changes && !file_status(&core, &a).edits_refused);
        let problems = core.status().problems;
        assert!(problems.len() == 1 && problems[0].contains("profiles/other.toml"));
        // A checkpoint tries every file, and says if one still can't be saved.
        let err = core.checkpoint(u(2_600)).unwrap_err();
        assert!(matches!(&err, EditError::Refused { file, .. } if file == "profiles/other.toml"));
        assert_eq!(core.next_deadline(), Some(u(2_600).mono + retry_after(2)));
        env.write(&b, &good_b);
        core.checkpoint(u(3_000)).unwrap();
        assert_eq!(saved_name(&env, "other"), "v10");
        assert!(core.status().problems.is_empty());
        assert_eq!(core.next_deadline(), None);

        // At shutdown every file is tried: what can't be saved is set aside, and the file isn't
        // touched.
        drag(&mut core, "main", 5, u(4_000)).unwrap();
        drag(&mut core, "other", 6, u(4_100)).unwrap();
        env.write(&a, broken);
        core.shutdown(u(4_200));
        assert_eq!(saved_name(&env, "other"), "v6");
        assert_eq!(env.read(&a), broken);
        let kept: Vec<(String, String)> = backup_files(&env)
            .into_iter()
            .filter(|(name, _)| name.contains(".unsaved."))
            .collect();
        assert_eq!(kept.len(), 1);
        assert!(kept[0].0.starts_with("profiles-main-"));
        let kept = ProfileFile::read(&kept[0].1).unwrap().value;
        assert_eq!(kept.0.name, "v5");
    }

    #[test]
    fn settings_save_keeps_hand_edits_and_create_profile_refuses_a_taken_id_or_missing_parent() {
        let env = Env::new();
        env.write(&env.settings(), SETTINGS_ON);
        env.write(&env.profile_path("main"), &profile_text("First"));
        let mut core = env.open();
        let base = core.snapshot().settings.clone();

        // A hand edit to the settings is kept by a save of the editor's own change.
        env.write(&env.settings(), "version = 1\npinned = \"main\"\n");
        let mut draft = base.clone();
        draft.auto_switch = false;
        let saved_settings = core.save_settings(&base, draft, at(1)).unwrap();
        assert!(!saved_settings.auto_switch);
        assert_eq!(saved_settings.pinned, Some(id("main")));
        let file = env.read(&env.settings());
        assert!(file.contains("auto_switch = false") && file.contains("pinned = \"main\""));
        // The hand edit is a step of its own, and so is the save.
        assert_eq!(steps(&core), 2);

        // A new profile is written as a file of its own, with its parent.
        core.create_profile(id("work"), None, Some(id("main")), at(2))
            .unwrap();
        let file = saved(&env, "work");
        assert_eq!(
            (file.name.as_str(), file.parent.clone()),
            ("work", Some(id("main")))
        );
        assert_eq!(core.history.last().unwrap().label, "Created profile work");
        assert!(matches!(
            core.create_profile(id("main"), None, None, at(3)),
            Err(EditError::Invalid(_))
        ));
        assert!(matches!(
            core.create_profile(id("x"), None, Some(id("nope")), at(4)),
            Err(EditError::Invalid(_))
        ));
        assert_eq!(steps(&core), 3);
    }

    #[test]
    fn if_the_second_file_cant_be_written_the_first_is_put_back_unless_edited_by_hand() {
        let env = Env::new();
        env.write(&env.settings(), SETTINGS_OFF);
        env.write(&env.profile_path("main"), &profile_text("First"));
        let mut core = env.open();
        let both = [FileKey::Settings, FileKey::Profile(id("main"))];
        let change = || -> Change {
            Box::new(|config| {
                config.settings.pinned = Some(id("main"));
                let profile = config.profiles.get_mut(&id("main")).unwrap();
                profile.name = "Edited".to_owned();
                Ok(())
            })
        };

        // The profile is written first, then the settings. The settings can't be, so the profile is
        // put back exactly, and nothing else has changed.
        let before = core.snapshot();
        env.fs.fail(Op::Replace, &env.settings(), 1);
        let err = core
            .edit(&both, meta(Pace::Discrete), change(), at(1))
            .unwrap_err();
        assert!(matches!(&err, EditError::Save { file, .. } if file == "settings.toml"));
        assert_eq!(env.read(&env.profile_path("main")), profile_text("First"));
        assert_eq!(env.read(&env.settings()), SETTINGS_OFF);
        assert!(Arc::ptr_eq(&before, &core.snapshot()));
        assert_eq!(core.history.status(), (false, false));
        assert_eq!(
            names(&env.config().join("profiles")),
            ["default.toml", "main.toml"]
        );
        // What the core knows is still right: the same edit works now.
        core.edit(&both, meta(Pace::Discrete), change(), at(2))
            .unwrap();
        assert_eq!(saved_name(&env, "main"), "Edited");
        assert!(env.read(&env.settings()).contains("pinned = \"main\""));
        assert_eq!(steps(&core), 1);

        // The profile is edited by hand after it was written, before the settings fail: the hand
        // edit stays, the error says so, and it's picked up as a hand edit.
        env.write(&env.profile_path("main"), &profile_text("First"));
        env.write(&env.settings(), SETTINGS_OFF);
        core.rescan(at(3));
        let steps_before = steps(&core);
        let hand = profile_text("Hand");
        let (hand_path, hand_text) = (env.profile_path("main"), hand.clone());
        env.fs.before(Op::Replace, &env.settings(), move || {
            std::fs::write(&hand_path, &hand_text).unwrap();
        });
        env.fs.fail(Op::Replace, &env.settings(), 1);
        let err = core
            .edit(&both, meta(Pace::Discrete), change(), at(4))
            .unwrap_err();
        assert!(matches!(&err, EditError::Save { file, .. } if file == "settings.toml"));
        assert!(err.to_string().contains("profiles/main.toml"));
        assert_eq!(env.read(&env.profile_path("main")), hand);
        assert_eq!(env.read(&env.settings()), SETTINGS_OFF);
        assert_eq!(steps(&core), steps_before);
        core.rescan(at(5));
        assert_eq!(live_name(&core, "main"), "Hand");
        assert_eq!(steps(&core), steps_before + 1);
    }

    #[test]
    fn undo_and_redo_bring_back_a_deleted_profile_and_an_undo_that_cant_be_saved_changes_nothing() {
        let env = Env::new();
        env.write(&env.profile_path("main"), &profile_text("First"));
        let mut core = env.open();
        let main = FileKey::Profile(id("main"));

        // A deleted profile comes back with its settings, and goes again.
        let original = saved(&env, "main");
        core.edit(
            std::slice::from_ref(&main),
            meta(Pace::Discrete),
            Box::new(|config| {
                config.profiles.remove(&id("main"));
                Ok(())
            }),
            at(1),
        )
        .unwrap();
        assert!(!env.profile_path("main").exists());
        core.undo(at(2)).unwrap();
        assert!(saved(&env, "main") == original);
        assert!(core.snapshot().profiles[&id("main")] == original);
        core.redo(at(3)).unwrap();
        assert!(!env.profile_path("main").exists());
        core.undo(at(4)).unwrap();

        // An undo that can't be saved changes nothing, history included.
        rename(&mut core, "main", "Edited", at(5)).unwrap();
        let status = core.history.status();
        let snapshot = core.snapshot();
        let text = env.read(&env.profile_path("main"));
        env.fs
            .fail_with(Op::Replace, &env.profile_path("main"), 4, || {
                io::Error::from_raw_os_error(32)
            });
        let err = core.undo(at(6)).unwrap_err();
        assert!(matches!(&err, EditError::Save { .. }));
        assert_eq!(core.history.status(), status);
        assert!(Arc::ptr_eq(&snapshot, &core.snapshot()));
        assert_eq!(env.read(&env.profile_path("main")), text);
        assert!(core.undo(at(7)).unwrap().is_some());
        assert!(saved(&env, "main") == original);
    }

    #[test]
    fn nothing_to_undo_is_not_an_error() {
        let env = Env::new();
        let mut core = env.open();
        assert_eq!(core.undo(at(1)).unwrap(), None);
        assert_eq!(core.redo(at(2)).unwrap(), None);
        core.checkpoint(at(3)).unwrap();
        core.tick(at(4));
        assert_eq!(core.next_deadline(), None);
    }
}
