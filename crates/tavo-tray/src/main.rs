//! `tavo-tray`: the notification-area icon. The daemon starts it; it closes when its connection
//! to the daemon ends.
//!
//! `tavo-tray [--instance <name>] [--log-level <filter>]`. Exits 0 when its daemon goes away or
//! after Quit, `EXIT_ALREADY_RUNNING` (3) when a tray already runs for the instance, 1 on startup
//! errors (including no daemon to connect to).

#![cfg_attr(windows, windows_subsystem = "windows")]

mod args;
mod logging;
#[cfg(windows)]
mod msg_loop;
mod session;
mod ui;

use std::process::ExitCode;
use tavo_core::PRODUCT_NAME;

#[cfg(not(windows))]
fn main() -> ExitCode {
    eprintln!("tavo-tray runs only on Windows");
    ExitCode::FAILURE
}

#[cfg(windows)]
fn main() -> ExitCode {
    use std::path::Path;
    use std::time::{Duration, Instant};

    use tavo_ipc::lifecycle::{EXIT_ALREADY_RUNNING, GUI_EXE_ENV, find_exe};
    use tavo_ipc::lock::{self, LockError};
    use tavo_ipc::{Instance, Paths};
    use tracing::{error, info};
    use tray_icon::menu::{Menu, MenuEvent, MenuItem};
    use tray_icon::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};

    use crate::args::TrayArgs;
    use crate::session::{CONNECT_RETRY, Request, STOP_TIMEOUT};

    let args = TrayArgs::parse();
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
    let lock = match lock::acquire_tray(&paths) {
        Ok(lock) => lock,
        Err(LockError::AlreadyRunning { .. }) => return ExitCode::from(EXIT_ALREADY_RUNNING as u8),
        Err(e) => return startup_error(format!("could not take the tray lock: {e}")),
    };
    if let Err(e) = logging::init(&paths.log_dir, args.log_level.as_deref()) {
        return startup_error(e);
    }

    let quitter = msg_loop::quitter();
    let (requests, requests_rx) = tokio::sync::mpsc::unbounded_channel();
    let (connected_tx, connected) = std::sync::mpsc::channel();
    let (tips, tips_rx) = std::sync::mpsc::channel::<String>();
    let ipc_instance = instance.clone();
    let tip_instance = instance.clone();
    let ipc = std::thread::spawn(move || {
        match tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        {
            Ok(runtime) => runtime.block_on(async {
                let client = session::connect_with_retry(&ipc_instance, CONNECT_RETRY).await;
                let _ = connected_tx.send(client.is_some());
                if let Some(client) = client {
                    let on_profile = |name: String| {
                        let _ = tips.send(ui::tooltip(&tip_instance, Some(&name)));
                        quitter.wake();
                    };
                    session::run(client, requests_rx, on_profile).await;
                }
            }),
            Err(e) => {
                error!(error = %e, "could not start the async runtime");
                let _ = connected_tx.send(false);
            }
        }
        quitter.quit();
    });
    if connected.recv() != Ok(true) {
        error!("no tavod to follow; exiting");
        return ExitCode::FAILURE;
    }

    let gui = find_exe(GUI_EXE_ENV, "tavo-gui.exe");
    let open = MenuItem::new(
        format!("Open {PRODUCT_NAME}"),
        ui::open_enabled(gui.as_deref()),
        None,
    );
    let quit = MenuItem::new(format!("Quit {PRODUCT_NAME}"), true, None);
    let menu = Menu::new();
    if let Err(e) = menu.append_items(&[&open, &quit]) {
        error!(error = %e, "could not build the menu");
        return ExitCode::FAILURE;
    }
    let icon = match TrayIconBuilder::new()
        .with_tooltip(ui::tooltip(&instance, None))
        .with_icon(ui::app_icon())
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .build()
    {
        Ok(icon) => icon,
        Err(e) => {
            error!(error = %e, "could not add the tray icon");
            return ExitCode::FAILURE;
        }
    };
    info!(instance = instance.name(), gui = ?gui, "tray started");

    let open_gui = |gui: Option<&Path>| {
        if let Some(gui) = gui {
            launch_gui(gui, &instance);
        }
    };
    msg_loop::run(|| {
        while let Ok(tip) = tips_rx.try_recv() {
            if let Err(e) = icon.set_tooltip(Some(tip)) {
                tracing::warn!(error = %e, "could not set the tooltip");
            }
        }
        while let Ok(event) = TrayIconEvent::receiver().try_recv() {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                open_gui(gui.as_deref());
            }
        }
        while let Ok(event) = MenuEvent::receiver().try_recv() {
            if event.id() == open.id() {
                open_gui(gui.as_deref());
            } else if event.id() == quit.id() {
                let _ = requests.send(Request::Quit);
            }
        }
    });

    drop(icon);
    // Bounded: a connection stuck closing must not keep the tray (and its exe) around.
    let deadline = Instant::now() + STOP_TIMEOUT;
    while !ipc.is_finished() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
    }
    info!("tray stopped");
    drop(lock);
    ExitCode::SUCCESS
}

/// Starts `tavo-gui.exe` for the same instance, detached. The GUI brings an open window to the
/// front itself.
#[cfg(windows)]
fn launch_gui(gui: &std::path::Path, instance: &tavo_ipc::Instance) {
    use std::process::{Command, Stdio};

    let mut cmd = Command::new(gui);
    cmd.arg("--instance")
        .arg(instance.name())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if let Some(dir) = gui.parent().filter(|d| d.is_dir()) {
        cmd.current_dir(dir);
    }
    if let Err(e) = tavo_ipc::lifecycle::spawn_detached(&mut cmd) {
        tracing::warn!(error = %e, gui = %gui.display(), "could not start the window");
    }
}

/// Reports an error from before logging is up (nowhere visible without a console) and returns
/// the startup-failure exit code.
#[cfg(windows)]
fn startup_error(e: impl std::fmt::Display) -> ExitCode {
    eprintln!("tavo-tray: {e}");
    ExitCode::FAILURE
}
