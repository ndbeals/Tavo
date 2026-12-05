//! Writing one change that can span several files.
//!
//! All the new text is built and checked before anything is written: each new value is checked
//! with `ConfigFile::check`, patched into the file's latest text, and read back to be sure it is
//! the value that was meant. Then the files are written one by one, each only if it still holds
//! the bytes it was last read with, in an order that leaves nothing pointing at something that
//! isn't there if the daemon stops halfway:
//!
//! 1. the profiles' files, then `settings.toml` (the other way round when undoing).
//!
//! If a write fails, or a file turns out to have changed, the files already written are put back,
//! each only if it still holds exactly the text that was written. Nothing in the core's state
//! changes until every file is written.

use std::collections::BTreeSet;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use tavo_config::{ConfigFile, Diagnostic, PatchError, ProfileFile, SettingsFile, Severity};
use tavo_core::config::{ProfileId, Settings};
use tracing::warn;

use super::core::{Config, Core, EditError, FileKey, Now, ProfileEntry, RETRIES, RETRY_WAIT, Read};
use super::fs::{Fs, Replaced};

/// The order the profiles' files and `settings.toml` are written in.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Order {
    /// Profiles, then settings: a deleted profile is gone from the files before the settings that
    /// name it are.
    Forward,
    /// Settings, then profiles: what undoing a change in the forward order needs.
    Reverse,
}

/// What to leave on disk.
pub(super) struct Target {
    /// The whole config the files should hold.
    pub(super) config: Arc<Config>,
    /// The files that may be written. A file that already holds its value in `config` isn't.
    pub(super) scope: BTreeSet<FileKey>,
    /// Files whose old bytes are backed up even if they were backed up a moment ago, because a
    /// whole file is being deleted.
    pub(super) force: BTreeSet<FileKey>,
    pub(super) order: Order,
}

/// Why a write didn't happen.
pub(super) enum Failure {
    /// A file isn't what it was last read as, so a hand edit came first. Nothing was changed.
    Changed,
    Error(EditError),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Profiles,
    Settings,
}

/// One file's write.
pub(super) struct Write {
    key: FileKey,
    path: PathBuf,
    /// The file's name as people see it.
    name: String,
    /// The bytes the file has now (`None`: it doesn't exist), which the write is conditional on.
    expected: Option<Vec<u8>>,
    /// The bytes to leave (`None`: delete the file).
    new: Option<Vec<u8>>,
    private: bool,
    /// Back up `expected` first.
    backup: bool,
    force: bool,
    /// The folder to make first, if the file is new.
    parent: Option<PathBuf>,
    phase: Phase,
}

/// The files whose content differs between two configs.
pub(super) fn changed_files(before: &Config, after: &Config) -> BTreeSet<FileKey> {
    let mut keys = BTreeSet::new();
    if before.settings != after.settings {
        keys.insert(FileKey::Settings);
    }
    let ids = before.profiles.keys().chain(after.profiles.keys());
    for id in ids {
        if before.profiles.get(id) != after.profiles.get(id) {
            keys.insert(FileKey::Profile(id.clone()));
        }
    }
    keys
}

/// The error for a value that isn't valid: the first problem, which never shows a value.
pub(super) fn invalid(name: &str, diagnostics: &[Diagnostic]) -> EditError {
    let first = diagnostics
        .iter()
        .find(|d| d.severity == Severity::Error)
        .or(diagnostics.first());
    let detail = match first {
        Some(d) if d.path.0.is_empty() => d.message.clone(),
        Some(d) => format!("{}: {}", d.path, d.message),
        None => "it isn't valid".to_owned(),
    };
    EditError::Invalid(format!("{name}: {detail}"))
}

fn patch_failed(name: &str, error: PatchError) -> EditError {
    match error {
        PatchError::Layout { line } => EditError::Refused {
            file: name.to_owned(),
            reason: format!(
                "line {line} is laid out in a way that can't be changed without rearranging the \
                 file, so the change isn't saved: edit the file by hand instead"
            ),
        },
        PatchError::Unreadable(_) => EditError::Refused {
            file: name.to_owned(),
            reason: "the file has an error".to_owned(),
        },
        PatchError::Mismatch => EditError::Invalid(format!(
            "{name} can't be saved as asked: it would read back as something else"
        )),
    }
}

fn is_locked(error: &io::Error) -> bool {
    // Sharing violation, lock violation, access denied. A read-only file also fails with
    // `PermissionDenied`, but has no code, and isn't going to change.
    matches!(error.raw_os_error(), Some(32 | 33 | 5))
}

impl<F: Fs> Core<F> {
    /// The settings as the file holds them now.
    pub(super) fn file_settings(&self) -> Settings {
        self.settings
            .good
            .as_ref()
            .map(|good| good.value.0.clone())
            .unwrap_or_default()
    }

    /// Builds and checks the new text of every file in `target.scope` that has to change, in the
    /// order to write them in. Writes nothing.
    pub(super) fn plan_writes(&self, target: &Target) -> Result<Vec<Write>, EditError> {
        let mut writes = Vec::new();
        for key in &target.scope {
            match key {
                FileKey::Settings => writes.extend(self.plan_settings(&target.config)?),
                FileKey::Profile(id) => {
                    let force = target.force.contains(key);
                    writes.extend(self.plan_profile(id, &target.config, force)?);
                }
            }
        }
        let rank = |phase: Phase| match (phase, target.order) {
            (Phase::Profiles, Order::Forward) | (Phase::Settings, Order::Reverse) => 0,
            _ => 1,
        };
        writes.sort_by_key(|write| rank(write.phase));
        Ok(writes)
    }

    /// `value` patched into `old` (`None`: the file is new), checked and read back. `None` if the
    /// file already says it.
    fn new_text<T: ConfigFile>(
        &self,
        name: &str,
        value: &T,
        old: Option<&str>,
    ) -> Result<Option<String>, EditError> {
        value
            .check()
            .map_err(|diagnostics| invalid(name, &diagnostics))?;
        let old = old.unwrap_or("");
        let text = value.patch(old).map_err(|e| patch_failed(name, e))?;
        match T::read(&text) {
            Ok(read) if read.value == value.as_loaded() => {}
            _ => {
                return Err(EditError::Invalid(format!(
                    "{name} can't be saved: what would be written doesn't read back as the change"
                )));
            }
        }
        Ok((text != old).then_some(text))
    }

    fn plan_settings(&self, config: &Config) -> Result<Option<Write>, EditError> {
        let key = FileKey::Settings;
        let new = SettingsFile(config.settings.clone());
        let old = self.settings.good.as_ref().map(|good| &good.value);
        if old.is_some_and(|old| *old == new) {
            return Ok(None);
        }
        let name = self.display_name(&key);
        let Some(text) = self.new_text(&name, &new, self.settings.text.as_deref())? else {
            return Ok(None);
        };
        Ok(Some(Write {
            path: self.path_of(&key),
            key,
            name,
            expected: self.settings.raw.clone(),
            new: Some(text.into_bytes()),
            private: false,
            backup: true,
            force: false,
            parent: None,
            phase: Phase::Settings,
        }))
    }

    fn plan_profile(
        &self,
        id: &ProfileId,
        config: &Config,
        force: bool,
    ) -> Result<Option<Write>, EditError> {
        let key = FileKey::Profile(id.clone());
        let name = self.display_name(&key);
        let path = self.path_of(&key);
        let slot = self.profiles.get(id);
        let expected = slot.and_then(|slot| slot.file.raw.clone());
        let Some(new) = config.profiles.get(id) else {
            // Deleting a file. It's always backed up.
            if expected.is_none() {
                return Ok(None);
            }
            return Ok(Some(Write {
                key,
                path,
                name,
                expected,
                new: None,
                private: false,
                backup: true,
                force: true,
                parent: None,
                phase: Phase::Profiles,
            }));
        };
        let new = ProfileFile(new.clone());
        let old = slot
            .and_then(|slot| slot.file.good.as_ref())
            .map(|good| &good.value);
        if old.is_some_and(|old| *old == new) {
            return Ok(None);
        }
        let old_text = slot.and_then(|slot| slot.file.text.as_deref());
        let Some(text) = self.new_text(&name, &new, old_text)? else {
            return Ok(None);
        };
        let parent = expected
            .is_none()
            .then(|| path.parent().map(Path::to_path_buf))
            .flatten();
        Ok(Some(Write {
            key,
            path,
            name,
            expected,
            new: Some(text.into_bytes()),
            private: false,
            backup: true,
            force,
            parent,
            phase: Phase::Profiles,
        }))
    }

    /// Plans and writes `target`. On success the files and the core's record of them hold the new
    /// text. Otherwise nothing has changed.
    pub(super) fn write_config(&mut self, target: &Target, now: Now) -> Result<(), Failure> {
        let writes = self.plan_writes(target).map_err(Failure::Error)?;
        if writes.is_empty() {
            return Ok(());
        }
        self.execute(&writes, now)
    }

    fn execute(&mut self, writes: &[Write], now: Now) -> Result<(), Failure> {
        // Every backup first: if one can't be made, nothing has been changed.
        for write in writes {
            let Some(old) = write.expected.as_deref().filter(|_| write.backup) else {
                continue;
            };
            let daemon = self.file_settings().daemon;
            self.backups.interval = Duration::from_secs(u64::from(daemon.backup_minutes) * 60);
            self.backups.keep = daemon.backup_keep.into();
            let made = self
                .backups
                .rolling(&self.fs, &write.name, old, now.wall, write.force);
            if let Err(e) = made {
                let reason =
                    format!("the old file couldn't be backed up, so nothing was changed: {e}");
                return Err(Failure::Error(EditError::Save {
                    file: write.name.clone(),
                    source: io::Error::new(e.kind(), reason),
                }));
            }
        }
        let mut done: Vec<&Write> = Vec::new();
        for write in writes {
            match self.write_one(write) {
                Ok(Replaced::Done) => done.push(write),
                Ok(Replaced::Changed) => {
                    self.put_back(&done);
                    return Err(Failure::Changed);
                }
                Err(e) => {
                    let lost = self.put_back(&done);
                    let source = if lost.is_empty() {
                        e
                    } else {
                        let reason = format!(
                            "{e}; also {}, so the next look at the files takes what's there in as a \
                             hand edit",
                            lost.join(" and ")
                        );
                        io::Error::new(e.kind(), reason)
                    };
                    return Err(Failure::Error(EditError::Save {
                        file: write.name.clone(),
                        source,
                    }));
                }
            }
        }
        for write in writes {
            self.record_written(write);
        }
        Ok(())
    }

    fn write_one(&self, write: &Write) -> io::Result<Replaced> {
        if let Some(parent) = &write.parent {
            self.fs.create_dir(parent, false)?;
        }
        self.replace_retrying(
            &write.path,
            write.expected.as_deref(),
            write.new.as_deref(),
            write.private,
        )
    }

    /// Puts back the files in `done`, newest first, each only if it still holds exactly what was
    /// written. Says what couldn't be.
    fn put_back(&self, done: &[&Write]) -> Vec<String> {
        let mut lost = Vec::new();
        for write in done.iter().rev() {
            let back = self.replace_retrying(
                &write.path,
                write.new.as_deref(),
                write.expected.as_deref(),
                write.private,
            );
            match back {
                Ok(Replaced::Done) => {}
                Ok(Replaced::Changed) => {
                    warn!(file = %write.name, "not put back: it was changed since it was written");
                    lost.push(format!("{} was changed by someone else", write.name));
                }
                Err(e) => {
                    warn!(file = %write.name, error = %e, "could not put back a file");
                    lost.push(format!("{} couldn't be put back ({e})", write.name));
                }
            }
        }
        lost
    }

    /// `fs.replace`, tried again a few times if another program has the file open.
    fn replace_retrying(
        &self,
        path: &Path,
        expected: Option<&[u8]>,
        new: Option<&[u8]>,
        private: bool,
    ) -> io::Result<Replaced> {
        let mut result = self.fs.replace(path, expected, new, private);
        for _ in 0..RETRIES {
            match &result {
                Err(e) if is_locked(e) => {
                    self.fs.pause(RETRY_WAIT);
                    result = self.fs.replace(path, expected, new, private);
                }
                _ => break,
            }
        }
        result
    }

    /// Takes in a file that was just written, so that the next look at it finds nothing new.
    fn record_written(&mut self, write: &Write) {
        let read = || match &write.new {
            Some(bytes) => Read::Bytes(bytes.clone()),
            None => Read::Missing,
        };
        match &write.key {
            FileKey::Settings => {
                self.settings.observe(read());
                self.settings.apply();
            }
            FileKey::Profile(id) => {
                // A profile made by this write has no slot yet.
                let slot = self
                    .profiles
                    .entry(id.clone())
                    .or_insert_with(|| ProfileEntry::new(false));
                slot.file.observe(read());
                slot.file.apply();
            }
        }
    }
}
