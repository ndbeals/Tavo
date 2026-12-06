//! Config files on disk: safe writes, backups, the core of the config store (which loads the files,
//! follows edits made by hand, and makes, saves and undoes edits), and the [`ConfigStore] that
//! runs it.
//!
//! # The store
//!
//! One task owns the [`Core]. It's synchronous and does file work, so each call to it moves it
//! onto the blocking pool and gets it back afterwards: input and IPC never wait for a file. The
//! task does one thing at a time:
//!
//! - **Commands** from [`ConfigStore] run in the order they were sent.
//! - **Hand edits** are noticed by the file watcher (see `watch`) and looked at once the files have
//!   been quiet for 300 ms (2 s at most). The store's own saves make events as well. They find
//!   nothing new, since the core recognises its own writes by their contents.
//! - **A look every 30 s** in case the watcher missed something, and whenever it failed or lost
//!   events (which also makes the watches again, at most once in 10 s: one asked for sooner waits
//!   its turn). A watcher that can't start, or panics, only means hand edits are noticed by the
//!   periodic look alone.
//! - **Saves of continuous edits** when the core says they're due.
//!
//! After every call the new config is published on [`ConfigStore::config] if it's a different
//! `Arc`, and the status and undo and redo availability on [`ConfigStore::status] and
//! [`ConfigStore::history] if they differ.
//!
//! If a call panics, the core is gone: the store logs that (never the panic's message, which could
//! hold the contents of a file) and ends. Every command waiting or sent later gets
//! [`StoreError::Stopped], and the receivers keep their last values. Changes that weren't saved
//! yet are lost then; at a normal end ([`ConfigStore::shutdown], or every handle dropped) the core
//! saves them first.

mod backup;
mod core;
mod edit;
mod fs;
mod history;
#[cfg(test)]
mod tavo_tests;
#[cfg(test)]
mod test_fs;
mod transaction;
mod watch;
#[cfg(windows)]
mod win32;

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use tavo_core::config::Settings;
use tavo_ipc::{ConfigStatus, HistoryStatus};
use tokio::sync::{mpsc, oneshot, watch as watch_channel};
use tokio::time::Instant;
use tracing::error;

pub use self::core::{BackupInfo, Config, EditError, FileKey, StorePaths};
use self::core::{Core, Now};
pub use self::edit::{Change, EditMeta, Pace};
use self::fs::RealFs;
use self::watch::{Hints, Places, Quiet, RESCAN_EVERY, Watching};

/// The soonest the store wakes for a save after its last wake-up, so a deadline that doesn't move
/// can't keep it spinning.
const MIN_WAKE: Duration = Duration::from_millis(50);

/// Why a call to the store failed.
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error(transparent)]
    Edit(#[from] EditError),
    /// The store has ended: it was shut down, or a call to it panicked.
    #[error("the config store has stopped")]
    Stopped,
}

/// Work for the core, which runs on the blocking pool.
type Job = Box<dyn FnOnce(&mut Core<RealFs>) + Send>;

enum Command {
    Run(Job),
    /// Save what's unsaved, stop, and say so.
    Shutdown(oneshot::Sender<()>),
}

/// The config files, loaded and followed, and everything that can be done to them. Cheap to clone:
/// every clone talks to the same store.
#[derive(Clone)]
pub struct ConfigStore {
    commands: mpsc::UnboundedSender<Command>,
    config: watch_channel::Receiver<Arc<Config>>,
    status: watch_channel::Receiver<ConfigStatus>,
    #[allow(dead_code, reason = "no IPC method reads it yet")]
    history: watch_channel::Receiver<HistoryStatus>,
}

impl ConfigStore {
    /// Opens the files on the blocking pool and starts following them. Never fails: a file with
    /// an error means defaults for it (see [`Core::open]), and if opening itself panics the store
    /// is started already stopped, with the problem in its status, so the daemon still runs.
    pub async fn start(paths: StorePaths) -> ConfigStore {
        let places = Places {
            config_dir: paths.config.path.clone(),
        };
        let fallback = paths.clone();
        // Listening starts first, so a change made while the files are read isn't missed. If
        // setting it up panics, the files still open and the periodic look still finds hand edits.
        let watching = Watching::new(places);
        let hints = watching.hints();
        let watching = refresh_watching(watching, true, false, Instant::now()).await;
        let opened = tokio::task::spawn_blocking(move || {
            let core = Core::open(RealFs, paths);
            let view = View::of(&core);
            (core, view)
        })
        .await;
        let (core, view) = match opened {
            Ok(opened) => opened,
            Err(e) => {
                // No payload: it could hold the contents of a file.
                error!(
                    panicked = e.is_panic(),
                    "the config files couldn't be opened; running without them"
                );
                return ConfigStore::stopped(&fallback, "the config files couldn't be opened");
            }
        };
        let (commands, received) = mpsc::unbounded_channel();
        let (config_out, config) = watch_channel::channel(view.config);
        let (status_out, status) = watch_channel::channel(view.status);
        let (history_out, history) = watch_channel::channel(view.history);
        tokio::spawn(run(
            core,
            watching,
            hints,
            received,
            Outputs {
                config: config_out,
                status: status_out,
                history: history_out,
            },
        ));
        ConfigStore {
            commands,
            config,
            status,
            history,
        }
    }

    /// A store that has already ended: every call fails, the config is empty and the status says
    /// why.
    pub fn stopped(paths: &StorePaths, problem: &str) -> ConfigStore {
        let (commands, received) = mpsc::unbounded_channel();
        drop(received);
        let empty = Arc::new(Config {
            profiles: BTreeMap::new(),
            settings: Settings::default(),
        });
        let (_, config) = watch_channel::channel(empty);
        let (_, status) = watch_channel::channel(ConfigStatus {
            config_dir: paths.config.path.display().to_string(),
            problems: vec![problem.to_owned()],
            files: Vec::new(),
        });
        let (_, history) = watch_channel::channel(HistoryStatus::default());
        ConfigStore {
            commands,
            config,
            status,
            history,
        }
    }

    /// What's wrong with the config files, for `config.status`.
    pub fn status(&self) -> watch_channel::Receiver<ConfigStatus> {
        self.status.clone()
    }

    /// Runs `work` on the core, and gives back what it returns.
    async fn call<R: Send + 'static>(
        &self,
        work: impl FnOnce(&mut Core<RealFs>, Now) -> R + Send + 'static,
    ) -> Result<R, StoreError> {
        let (reply, answer) = oneshot::channel();
        let job: Job = Box::new(move |core| {
            // If this panics, `reply` is dropped on the way out and the caller gets `Stopped`.
            let _ = reply.send(work(core, clock()));
        });
        self.commands
            .send(Command::Run(job))
            .map_err(|_| StoreError::Stopped)?;
        answer.await.map_err(|_| StoreError::Stopped)
    }

    /// Saves what's unsaved and stops the store. Returns once that's done, or at once if the
    /// store had ended already. Commands sent after this fail with [`StoreError::Stopped`].
    pub async fn shutdown(&self) {
        let (done, finished) = oneshot::channel();
        if self.commands.send(Command::Shutdown(done)).is_ok() {
            let _ = finished.await;
        }
    }

    /// Returns once every call sent before it has run and what it changed has been published (a
    /// call's reply comes before that). At once if the store has stopped.
    pub async fn published(&self) {
        let _ = self.call(|_, _| ()).await;
    }

    /// The config in use. It changes only when its values do.
    pub fn config(&self) -> watch_channel::Receiver<Arc<Config>> {
        self.config.clone()
    }

    /// Whether there's something to undo or redo.
    pub fn history(&self) -> watch_channel::Receiver<HistoryStatus> {
        self.history.clone()
    }
}

/// The calls the GUI makes, one for each of the core's edits.
impl ConfigStore {
    /// See [`Core::edit`].
    pub async fn edit(
        &self,
        files: Vec<FileKey>,
        meta: EditMeta,
        change: Change,
    ) -> Result<(), StoreError> {
        self.call(move |core, now| core.edit(&files, meta, change, now))
            .await?
            .map_err(Into::into)
    }

    /// See [`Core::undo`].
    pub async fn undo(&self) -> Result<Option<String>, StoreError> {
        self.call(|core, now| core.undo(now))
            .await?
            .map_err(Into::into)
    }

    /// See [`Core::redo`].
    pub async fn redo(&self) -> Result<Option<String>, StoreError> {
        self.call(|core, now| core.redo(now))
            .await?
            .map_err(Into::into)
    }

    /// See [`Core::skip`].
    #[allow(dead_code, reason = "no IPC method makes this call yet")]
    pub async fn skip(&self) -> Result<Option<String>, StoreError> {
        self.call(|core, _| core.skip()).await
    }

    /// The status, the config in use and [`Core::applied_texts`], all from the same moment.
    pub async fn located(
        &self,
    ) -> Result<(ConfigStatus, Arc<Config>, BTreeMap<String, String>), StoreError> {
        self.call(|core, _| (core.status(), core.snapshot(), core.applied_texts()))
            .await
    }

    /// See [`Core::list_backups`].
    pub async fn backups(&self) -> Result<Vec<BackupInfo>, StoreError> {
        self.call(|core, _| core.list_backups()).await
    }

    /// See [`Core::restore_backup`].
    pub async fn restore_backup(&self, name: String) -> Result<Option<String>, StoreError> {
        self.call(move |core, now| core.restore_backup(&name, now))
            .await?
            .map_err(Into::into)
    }

    /// See [`Core::checkpoint`].
    #[allow(dead_code, reason = "no IPC method makes this call yet")]
    pub async fn checkpoint(&self) -> Result<(), StoreError> {
        self.call(|core, now| core.checkpoint(now))
            .await?
            .map_err(Into::into)
    }
}

fn clock() -> Now {
    Now {
        mono: std::time::Instant::now(),
        wall: SystemTime::now(),
    }
}

/// What the status says once the store has stopped after a panic.
const STOPPED_PROBLEM: &str = "the config store stopped; restart the daemon";

/// What the store publishes, as the core has it after a call.
struct View {
    config: Arc<Config>,
    status: ConfigStatus,
    history: HistoryStatus,
}

impl View {
    fn of(core: &Core<RealFs>) -> View {
        let (can_undo, can_redo) = core.history.status();
        View {
            config: core.snapshot(),
            status: core.status(),
            history: HistoryStatus { can_undo, can_redo },
        }
    }
}

/// Where the store publishes.
struct Outputs {
    config: watch_channel::Sender<Arc<Config>>,
    status: watch_channel::Sender<ConfigStatus>,
    history: watch_channel::Sender<HistoryStatus>,
}

impl Outputs {
    /// Publishes what's new: a config that's a different `Arc`, anything else that differs.
    fn publish(&self, view: View) {
        self.config.send_if_modified(|current| {
            let changed = !Arc::ptr_eq(current, &view.config);
            if changed {
                *current = view.config;
            }
            changed
        });
        send_if_changed(&self.status, view.status);
        send_if_changed(&self.history, view.history);
    }
}

fn send_if_changed<T: PartialEq>(out: &watch_channel::Sender<T>, value: T) {
    out.send_if_modified(|current| {
        let changed = *current != value;
        if changed {
            *current = value;
        }
        changed
    });
}

/// How the store's task ended.
enum End {
    /// A call panicked: the core is gone.
    Panicked,
    /// Shut down on request, or every handle was dropped. The core saves what's unsaved.
    Asked(Option<oneshot::Sender<()>>),
}

/// The store's task.
async fn run(
    core: Core<RealFs>,
    mut watching: Option<Watching>,
    hints: Arc<Hints>,
    mut commands: mpsc::UnboundedReceiver<Command>,
    out: Outputs,
) {
    // Always there between calls. Only a call that panicked leaves it empty, and ends the store.
    let mut core = Some(core);
    // A look soon after starting: folders made while opening need watching, and a file could have
    // been edited after it was read and before it was watched.
    let mut quiet = Quiet::default();
    quiet.note(Instant::now());
    let mut next_rescan = Instant::now() + RESCAN_EVERY;
    let mut earliest = Instant::now();
    let end = loop {
        let save = core
            .as_ref()
            .and_then(Core::next_deadline)
            .map(|due| Instant::from_std(due).max(earliest));
        // A reset the watcher asked for too soon after the last waits for its turn.
        let reset_at = watching.as_ref().and_then(Watching::reset_due_at);
        let wake = [quiet.due_at(), Some(next_rescan), save, reset_at]
            .into_iter()
            .flatten()
            .min()
            .unwrap_or(next_rescan);
        tokio::select! {
            command = commands.recv() => match command {
                Some(Command::Run(job)) => {
                    if !step(&mut core, job, &out).await {
                        break End::Panicked;
                    }
                }
                Some(Command::Shutdown(done)) => break End::Asked(Some(done)),
                None => break End::Asked(None),
            },
            () = hints.arrived() => quiet.note(Instant::now()),
            () = tokio::time::sleep_until(wake) => {
                let now = Instant::now();
                let settled = quiet.take_if_due(now);
                let periodic = now >= next_rescan;
                let reset_due = reset_at.is_some_and(|at| now >= at);
                let rescan = settled || periodic || reset_due;
                if rescan {
                    next_rescan = now + RESCAN_EVERY;
                    if let Some(w) = watching.take() {
                        watching = refresh_watching(w, periodic, hints.take_reset(), now).await;
                    }
                }
                let job: Job = Box::new(move |core| {
                    let now = clock();
                    if rescan {
                        core.rescan(now);
                    }
                    core.tick(now);
                });
                if !step(&mut core, job, &out).await {
                    break End::Panicked;
                }
                earliest = Instant::now() + MIN_WAKE;
            }
        }
    };
    // Whatever was queued behind this fails now, rather than waiting for the final save.
    drop(commands);
    let (End::Asked(done), Some(mut core)) = (end, core) else {
        out.status.send_modify(|status| {
            status.problems.push(STOPPED_PROBLEM.to_owned());
        });
        return;
    };
    let saved = tokio::task::spawn_blocking(move || {
        // The watcher goes first, so the final save's own events find nobody.
        drop(watching);
        core.shutdown(clock());
        View::of(&core)
    })
    .await;
    match saved {
        Ok(view) => out.publish(view),
        Err(e) => error!(
            panicked = e.is_panic(),
            "the final save of the config failed; changes that weren't saved are lost"
        ),
    }
    if let Some(done) = done {
        let _ = done.send(());
    }
}

/// Runs `job` on the core on the blocking pool, puts the core back, and publishes what the core
/// has afterwards (see [`View`]). Says whether it worked: if the job panicked, the core is gone
/// (`slot` stays empty) and the store is over.
async fn step(slot: &mut Option<Core<RealFs>>, job: Job, out: &Outputs) -> bool {
    let Some(core) = slot.take() else {
        return false;
    };
    let done = tokio::task::spawn_blocking(move || {
        let mut core = core;
        job(&mut core);
        let view = View::of(&core);
        (core, view)
    })
    .await;
    match done {
        Ok((core, view)) => {
            *slot = Some(core);
            out.publish(view);
            true
        }
        Err(e) => {
            // No payload: it could hold the contents of a file.
            error!(
                panicked = e.is_panic(),
                "a call to the config store failed, so it has stopped; changes that weren't saved \
                 are lost"
            );
            false
        }
    }
}

/// Puts the watches right, on the blocking pool. `None` if that panicked: the store goes on
/// without a watcher, and finds hand edits by its periodic look alone.
async fn refresh_watching(
    mut watching: Watching,
    periodic: bool,
    reset: bool,
    now: Instant,
) -> Option<Watching> {
    let done = tokio::task::spawn_blocking(move || {
        watching.refresh(periodic, reset, now);
        watching
    })
    .await;
    match done {
        Ok(watching) => Some(watching),
        Err(e) => {
            error!(
                panicked = e.is_panic(),
                "the file watcher failed; hand edits to the config are found by the periodic look \
                 only"
            );
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config_edit::apply_edit;
    use tavo_core::config::{Edit, ProfileId};

    /// Time for the look the store takes about 300 ms after something happened (and for the
    /// watches it sets up first) to be over. A hand edit made after this can only reach the
    /// config through the watcher: the periodic look is 30 s away, and the test gives it 10 s.
    const WATCHES_READY: Duration = Duration::from_secs(1);

    /// Waits until the config satisfies `ok`.
    async fn config_where(store: &ConfigStore, ok: impl FnMut(&Arc<Config>) -> bool) {
        let mut config = store.config();
        let found = tokio::time::timeout(Duration::from_secs(10), config.wait_for(ok)).await;
        found.expect("the config didn't change in time").unwrap();
    }

    /// A call that panics ends the store, and the status says so.
    #[tokio::test]
    async fn a_panicked_store_reports_that_it_stopped() {
        let tmp = tempfile::tempdir().unwrap();
        let store = ConfigStore::start(StorePaths::under(tmp.path())).await;
        let stopped = store.call(|_, _| -> () { panic!("a test panic") }).await;
        assert!(matches!(stopped, Err(StoreError::Stopped)));
        let mut status = store.status();
        let found = tokio::time::timeout(
            Duration::from_secs(10),
            status.wait_for(|status| status.problems.iter().any(|p| p == STOPPED_PROBLEM)),
        )
        .await;
        found.expect("the status didn't say it stopped").unwrap();
    }

    /// Hand edits reach `config()` through the watcher, and what the store saves itself is never
    /// taken for a hand edit, so it adds no undo step.
    #[tokio::test]
    async fn a_hand_edit_reaches_the_config_and_the_stores_own_saves_add_no_undo_steps() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = StorePaths::under(tmp.path());
        let settings = paths.config.path.join("settings.toml");
        let default = paths.config.path.join("profiles").join("default.toml");
        let default_id = ProfileId::new("default").unwrap();
        let store = ConfigStore::start(paths).await;
        assert!(store.config().borrow().settings.app.auto_switch);
        assert!(store.config().borrow().profiles.contains_key(&default_id));
        assert!(store.status().borrow().problems.is_empty());

        // The config folder is watched once the look after starting has been made.
        tokio::time::sleep(WATCHES_READY).await;
        std::fs::write(&settings, "version = 1\nauto_switch = false\n").unwrap();
        config_where(&store, |config| !config.settings.app.auto_switch).await;

        std::fs::write(&default, "version = 1\nname = \"Hand edited\"\n").unwrap();
        config_where(&store, |config| {
            config.profiles[&default_id].name == "Hand edited"
        })
        .await;

        // Then a save of the store's own, with the echo of the hand edits given time to arrive.
        let gaming = ProfileId::new("gaming").unwrap();
        let edit = Edit::CreateProfile {
            id: gaming,
            name: Some("Gaming".into()),
            parent: None,
        };
        apply_edit(&store, edit).await.unwrap();
        assert!(default.with_file_name("gaming.toml").is_file());
        tokio::time::sleep(Duration::from_millis(1200)).await;

        // Three steps: the edit, and before it the two hand edits. Nothing in between.
        let undone = store.undo().await.unwrap();
        assert_eq!(undone.as_deref(), Some("Created profile Gaming"));
        let undone = store.undo().await.unwrap();
        assert_eq!(undone.as_deref(), Some("Edited profiles/default.toml"));
        let undone = store.undo().await.unwrap();
        assert_eq!(undone.as_deref(), Some("Edited settings.toml"));
        assert_eq!(store.undo().await.unwrap(), None);
        assert!(store.config().borrow().settings.app.auto_switch);

        store.shutdown().await;
        assert!(matches!(store.undo().await, Err(StoreError::Stopped)));
    }

    /// Undo availability is published after an edit.
    #[tokio::test]
    async fn history_is_published() {
        let tmp = tempfile::tempdir().unwrap();
        let store = ConfigStore::start(StorePaths::under(tmp.path())).await;
        assert!(!store.history().borrow().can_undo);
        let edit = Edit::CreateProfile {
            id: ProfileId::new("gaming").unwrap(),
            name: None,
            parent: None,
        };
        apply_edit(&store, edit).await.unwrap();
        let mut history = store.history();
        let found = tokio::time::timeout(Duration::from_secs(10), history.wait_for(|h| h.can_undo));
        found.await.expect("can_undo wasn't published").unwrap();
        store.shutdown().await;
    }
}
