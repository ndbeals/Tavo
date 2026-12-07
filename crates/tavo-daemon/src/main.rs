//! `tavod`: the headless daemon that owns the mouse.
//!
//! `tavod [--instance <name>] [--no-hid] [--tray] [--config-dir <path>] [--log-level <filter>]`. Exits 0
//! after a clean shutdown, `EXIT_ALREADY_RUNNING` (3) when the instance lock is held, 1 on startup
//! errors.

// No console window when started detached; a terminal's console is attached in main instead.
#![cfg_attr(windows, windows_subsystem = "windows")]

mod args;
mod battery_log;
mod buttons;
mod config;
mod config_edit;
#[cfg(windows)]
mod console_win;
mod devices;
mod diagnostics;
mod focus;
#[cfg(windows)]
mod focus_hook_win;
#[cfg(windows)]
mod focus_win;
mod games;
mod ghub;
mod input;
mod local_time;
mod logging;
mod onboard;
mod priority;
#[cfg(windows)]
mod procs_win;
mod profiles;
mod rpc;
#[cfg(windows)]
mod session_win;
mod tray;

use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use tavo_hidpp::battery_curve::find_ghub_curve;
use tavo_ipc::lifecycle::{EXIT_ALREADY_RUNNING, STOP_TIMEOUT};
use tavo_ipc::lock::{self, LockError};
use tavo_ipc::{Event, Instance, Paths, transport};
use tokio::sync::broadcast::{self, error::RecvError};
use tokio::sync::{mpsc, watch};
use tokio_util::sync::CancellationToken;
use tracing::{error, info, warn};

use crate::args::DaemonArgs;
use crate::buttons::ButtonEngine;
use crate::config::{Config, ConfigStore, StorePaths};
use crate::devices::{DeviceManager, HidOpener, NoDevices, Opener};
use crate::focus::FocusService;
use crate::ghub::{NoProcesses, Processes, Quitter};
#[cfg(windows)]
use crate::input::SendInputTyper;
use crate::input::{NoTyper, Typer};
use crate::profiles::{DeviceDpi, ProfileEngine};
use crate::rpc::DaemonRpc;

/// How long stopping may take in all: IPC connections, then the devices.
const SHUTDOWN_BUDGET: Duration = Duration::from_secs(4);
/// The part of [`SHUTDOWN_BUDGET`] IPC connections get to close.
const IPC_SHUTDOWN: Duration = Duration::from_millis(1500);
/// How long leftover runtime tasks (e.g. a blocking HID call) may delay the exit.
const RUNTIME_SHUTDOWN: Duration = Duration::from_secs(1);
/// The part of the devices' turn the profile engine gets to finish its write in flight.
const ENGINE_STOP: Duration = Duration::from_millis(500);
/// Events waiting for their slowest subscriber.
const EVENT_CAPACITY: usize = 256;
/// How often the app in front is asked for when the focus hook couldn't start.
#[cfg(windows)]
const FOCUS_POLL: Duration = Duration::from_secs(1);

// The daemon must be gone before `tavo daemon stop` gives up waiting.
const _: () =
    assert!(SHUTDOWN_BUDGET.as_millis() + RUNTIME_SHUTDOWN.as_millis() < STOP_TIMEOUT.as_millis());
// The devices get time after the IPC server.
const _: () = assert!(IPC_SHUTDOWN.as_millis() < SHUTDOWN_BUDGET.as_millis());

fn main() -> ExitCode {
    #[cfg(windows)]
    console_win::attach_parent_console();
    let args = DaemonArgs::parse();

    let instance = match args.instance.as_deref() {
        Some(name) => Instance::new(name),
        None => Instance::from_env(),
    };
    let instance = match instance {
        Ok(instance) => instance,
        Err(e) => return startup_error(e),
    };
    let paths = match Paths::for_instance(&instance) {
        Ok(paths) => paths,
        Err(e) => return startup_error(format!("could not create the instance directory: {e}")),
    };
    let lock = match lock::acquire(&paths) {
        Ok(lock) => lock,
        Err(LockError::AlreadyRunning { pid }) => {
            let pid = pid.map_or_else(|| "unknown".to_owned(), |p| p.to_string());
            eprintln!("tavod is already running (pid {pid})");
            return ExitCode::from(EXIT_ALREADY_RUNNING as u8);
        }
        Err(e) => return startup_error(format!("could not take the instance lock: {e}")),
    };
    // Chosen, not created: the config store decides what a missing folder means.
    let flag = args.config_dir.as_deref().map(std::path::Path::new);
    let config_dir = match tavo_ipc::config_dir(&instance, &paths, flag) {
        Ok(dir) => dir,
        Err(e) => return startup_error(format!("could not choose the config folder: {e}")),
    };
    let set_level = match logging::init(&paths.log_dir, args.log_level.as_deref()) {
        Ok(set_level) => set_level,
        Err(e) => return startup_error(e),
    };
    info!(
        config_dir = %config_dir.path.display(),
        custom = config_dir.custom,
        "config folder"
    );
    if !tavo_ipc::is_elevated() {
        tracing::warn!("not running as administrator: typing won't reach apps running as admin");
    }
    let store_paths = StorePaths {
        config: config_dir,
        backups: paths.backup_dir.clone(),
    };

    // Only the default instance talks to the real mouse; the others stay ordinary, so tests and
    // development runs don't compete with the system.
    let urgent = instance.is_default();
    if urgent {
        priority::raise_process();
    }
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .on_thread_start(move || {
            if urgent {
                priority::make_thread_urgent("runtime");
            }
        })
        .build()
    {
        Ok(runtime) => runtime,
        Err(e) => {
            error!(error = %e, "could not start the async runtime");
            return ExitCode::FAILURE;
        }
    };
    let code = match runtime.block_on(run(
        &instance,
        args.no_hid,
        args.tray,
        CancellationToken::new(),
        &paths,
        store_paths,
        set_level,
    )) {
        Ok(()) => {
            info!("tavod stopped");
            ExitCode::SUCCESS
        }
        Err(e) => {
            error!("startup failed: {e}");
            // Also straight to stderr: the log filter may hide this crate's target.
            eprintln!("tavod: startup failed: {e}");
            ExitCode::FAILURE
        }
    };
    // Bounded: a blocking HID call still in flight must not keep the process alive.
    runtime.shutdown_timeout(RUNTIME_SHUTDOWN);
    drop(lock);
    code
}

/// Reports an error from before logging is up and returns the startup-failure exit code.
fn startup_error(e: impl std::fmt::Display) -> ExitCode {
    eprintln!("tavod: {e}");
    ExitCode::FAILURE
}

/// Serves the instance until `shutdown` is cancelled (`daemon.shutdown`) or an OS signal arrives
/// (Ctrl+C, console close), then shuts down in order.
async fn run(
    instance: &Instance,
    no_hid: bool,
    tray: bool,
    shutdown: CancellationToken,
    paths: &Paths,
    store_paths: StorePaths,
    set_level: Option<logging::SetLevel>,
) -> Result<(), String> {
    let listener =
        transport::bind(instance).map_err(|e| format!("could not bind the IPC endpoint: {e}"))?;
    // A config with errors never stops the daemon: a file with an error just means defaults.
    let store = ConfigStore::start(store_paths).await;
    let focus = start_focus();
    // Only the default instance opens devices: others are for development and tests.
    let hid = !no_hid && instance.is_default();
    let opener: Arc<dyn Opener> = if hid {
        Arc::new(HidOpener::default())
    } else {
        Arc::new(NoDevices)
    };
    let events = broadcast::channel(EVENT_CAPACITY).0;
    let devices = DeviceManager::start(opener, events.clone(), paths, find_ghub_curve);
    tokio::spawn(follow_settings(store.config(), devices.clone(), set_level));
    // Only the default instance sees G HUB's processes, so no other can end them.
    let processes: Arc<dyn Processes> = match hid {
        #[cfg(windows)]
        true => Arc::new(procs_win::WinProcesses),
        _ => Arc::new(NoProcesses),
    };
    let quitter = Arc::new(Quitter::new(instance, no_hid, processes));
    let quit_first = store.config().borrow().settings.daemon.quit_ghub_on_start;
    tokio::spawn(ghub::quit_on_start(
        quit_first,
        quitter.clone(),
        devices.clone(),
    ));
    // Only the default instance types: others never have a real mouse to type for.
    let typer: Arc<dyn Typer> = match hid {
        #[cfg(windows)]
        true => Arc::new(SendInputTyper::new()),
        _ => Arc::new(NoTyper),
    };
    let (profile_tx, profile_rx) = mpsc::unbounded_channel();
    let buttons = Arc::new(ButtonEngine::start(
        typer.clone(),
        Arc::new(DeviceDpi::new(devices.clone())),
        profile_tx,
        events.clone(),
    ));
    tokio::spawn(forward_buttons(events.subscribe(), buttons.clone()));
    let engine = Arc::new(ProfileEngine::start(
        store.config(),
        focus.watch(),
        devices.clone(),
        events.clone(),
        buttons,
    ));
    #[cfg(windows)]
    {
        let (config, engine) = (store.config(), engine.clone());
        let set = move |running| engine.set_running(running);
        tokio::spawn(profiles::follow_running(config, procs_win::running, set));
    }
    // Only the default instance has a mouse whose lights could follow the session.
    #[cfg(windows)]
    if hid {
        match session_win::start() {
            Ok(mut events) => {
                let engine = engine.clone();
                tokio::spawn(async move {
                    while let Some(event) = events.recv().await {
                        engine.session(event);
                    }
                });
            }
            Err(e) => warn!(error = %e, "cannot watch for the session locking or sleeping"),
        }
    }
    tokio::spawn(run_profile_actions(profile_rx, engine.clone()));
    tokio::spawn(profiles::announce(
        store.clone(),
        engine.clone(),
        devices.clone(),
        events,
    ));
    let rpc = DaemonRpc::new(
        devices.clone(),
        store.clone(),
        engine.clone(),
        quitter,
        shutdown.clone(),
    );
    let module = rpc::module(rpc);
    let server = tokio::spawn(transport::serve(listener, module, shutdown.clone()));
    if tray::wants_tray(instance, tray) {
        // Elevated, the tray starts through Explorer; check by hand before this ships to main that
        // it can't start a second shell at sign-in (docs/followups.md).
        tokio::spawn(tray::start_tray(
            instance.clone(),
            paths.clone(),
            tavo_ipc::is_elevated(),
        ));
    }
    info!(
        instance = instance.name(),
        pid = std::process::id(),
        hid,
        "tavod started"
    );

    tokio::select! {
        () = shutdown.cancelled() => info!("shutdown requested, shutting down"),
        () = os_signal() => {}
    }

    shutdown.cancel();
    let rest = async {
        // The engine stops writing before the mice go back to onboard mode.
        // Bounded: a write stuck on a wedged mouse must not take the onboard restore's time. Past
        // the limit no new write starts anyway; only the one in flight may still finish.
        let devices = async {
            if tokio::time::timeout(ENGINE_STOP, engine.stop())
                .await
                .is_err()
            {
                warn!("the profile engine's last write didn't finish in {ENGINE_STOP:?}; going on");
            }
            devices.shutdown().await;
        };
        tokio::join!(devices, store.shutdown());
    };
    stop_in_order(server, rest, STOP_LIMITS).await;
    // The last handle on a SendInput typer: dropping it waits for the key-ups the button engine
    // handed over when it stopped.
    drop(typer);
    Ok(())
}

/// Keeps the battery poll and, unless it was given at start, the log level as the settings say.
async fn follow_settings(
    mut config: watch::Receiver<Arc<Config>>,
    devices: DeviceManager,
    set_level: Option<logging::SetLevel>,
) {
    let mut level = String::new();
    loop {
        let daemon = config.borrow_and_update().settings.daemon.clone();
        let minutes = u64::from(daemon.battery_poll_minutes);
        devices.set_battery_poll(Duration::from_secs(minutes * 60));
        devices.set_dpi_lights(daemon.dpi_lights);
        if let Some(set) = &set_level
            && level != daemon.log_level
        {
            level = daemon.log_level;
            set(&level);
        }
        if config.changed().await.is_err() {
            return;
        }
    }
}

/// Hands each mouse's buttons to the button engine. Missed reports could leave a key held down,
/// so falling behind lets go of everything.
async fn forward_buttons(mut events: broadcast::Receiver<Event>, buttons: Arc<ButtonEngine>) {
    loop {
        match events.recv().await {
            Ok(Event::Buttons { id, pressed }) => buttons.buttons(id, pressed),
            Ok(_) => {}
            Err(RecvError::Lagged(_)) => buttons.release_all(),
            Err(RecvError::Closed) => return,
        }
    }
}

/// Hands each profile button to the profile engine.
async fn run_profile_actions(
    mut actions: mpsc::UnboundedReceiver<tavo_core::config::ProfileAction>,
    engine: Arc<ProfileEngine>,
) {
    while let Some(action) = actions.recv().await {
        engine.profile_action(action);
    }
}

/// The app in front, from the focus hook. If the hook can't start, Windows is asked every
/// [`FOCUS_POLL`] instead, so switching by app still works.
fn start_focus() -> Arc<FocusService> {
    #[cfg(windows)]
    {
        use crate::focus::Focus;

        let focus = FocusService::new(focus_win::WindowsFocus);
        let service = focus.clone();
        match focus_hook_win::start() {
            Ok(mut apps) => {
                focus.hooked(true);
                tokio::spawn(async move {
                    while let Some(app) = apps.recv().await {
                        service.set(app);
                    }
                });
            }
            Err(e) => {
                warn!(error = %e, "cannot follow focus changes; asking for the app in front every second");
                tokio::spawn(async move {
                    let mut tick = tokio::time::interval(FOCUS_POLL);
                    loop {
                        tick.tick().await;
                        service.set(service.focused_app());
                    }
                });
            }
        }
        focus
    }
    #[cfg(not(windows))]
    FocusService::new(focus::FixedFocus(None))
}

/// Resolves on Ctrl+C or, on Windows, when the attached console window is closed (Windows
/// then allows a few seconds to clean up). Logs which one.
async fn os_signal() {
    let ctrl_c = async {
        match tokio::signal::ctrl_c().await {
            Ok(()) => info!("ctrl-c received, shutting down"),
            Err(e) => {
                warn!(error = %e, "cannot listen for ctrl-c");
                std::future::pending::<()>().await;
            }
        }
    };
    #[cfg(windows)]
    let console_closed = async {
        match tokio::signal::windows::ctrl_close() {
            Ok(mut close) => {
                close.recv().await;
                info!("console closed, shutting down");
            }
            Err(e) => {
                warn!(error = %e, "cannot listen for the console closing");
                std::future::pending::<()>().await;
            }
        }
    };
    #[cfg(not(windows))]
    let console_closed = std::future::pending::<()>();
    tokio::select! {
        () = ctrl_c => {}
        () = console_closed => {}
    }
}

/// How long each stage of stopping may take, counted from when stopping starts.
#[derive(Clone, Copy)]
struct StopLimits {
    /// The IPC server's connections.
    ipc: Duration,
    /// Everything.
    total: Duration,
}

const STOP_LIMITS: StopLimits = StopLimits {
    ipc: IPC_SHUTDOWN,
    total: SHUTDOWN_BUDGET,
};

/// Stops the IPC server, then the rest: the profile engine, the devices (spy off, onboard mode) and
/// the config store's last save. Each is bounded so the whole stop stays within
/// [`SHUTDOWN_BUDGET`]: a wedged connection or device is logged and abandoned, never waited on
/// forever (the daemon would keep its lock with the pipe already gone).
async fn stop_in_order<S, D>(server: S, devices: D, limits: StopLimits)
where
    S: Future<Output = Result<(), tokio::task::JoinError>>,
    D: Future<Output = ()>,
{
    let start = tokio::time::Instant::now();
    match tokio::time::timeout_at(start + limits.ipc, server).await {
        Ok(Ok(())) => {}
        Ok(Err(e)) => error!(error = %e, "IPC server task failed"),
        Err(_) => warn!(
            "IPC connections did not close within {:?}; exiting anyway",
            limits.ipc
        ),
    }
    if tokio::time::timeout_at(start + limits.total, devices)
        .await
        .is_err()
    {
        warn!("the devices did not shut down in time; exiting anyway");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::future::pending;
    use std::sync::atomic::{AtomicBool, Ordering};

    /// A hung IPC server still leaves the devices their turn, and a hung device still ends the
    /// stop within the budget.
    #[tokio::test(start_paused = true)]
    async fn stop_is_bounded_and_devices_get_their_turn() {
        let start = tokio::time::Instant::now();
        let reached = AtomicBool::new(false);
        let devices = async {
            reached.store(true, Ordering::SeqCst);
            pending::<()>().await;
        };
        stop_in_order(pending(), devices, STOP_LIMITS).await;
        assert!(reached.load(Ordering::SeqCst));
        assert!(start.elapsed() <= SHUTDOWN_BUDGET, "{:?}", start.elapsed());
    }
}
