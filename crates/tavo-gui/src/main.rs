//! `tavo-gui`: the tavo window.
#![windows_subsystem = "windows"]

mod args;
mod assets;
mod diagram;
mod dialogs;
#[cfg(any(test, feature = "fake"))]
mod fake;
#[cfg(test)]
mod guards;
mod logging;
mod model;
mod pages;
mod process;
// Some of it waits for the daemon tasks: the real connection doesn't build those parts yet.
#[allow(dead_code)]
mod protocol;
mod session;
mod shell;
mod theme;
mod widgets;

use tavo_core::PRODUCT_NAME;
use std::process::ExitCode;

use gpui_kit::component::TitleBar;
use gpui_kit::*;
use tavo_ipc::Instance;

use args::GuiArgs;
use process::Claim;

fn main() -> ExitCode {
    let args = GuiArgs::parse();
    // Dev screens show the fake daemon's data, so only a fake build has them.
    if let Some(screen) = &args.screen {
        #[cfg(feature = "fake")]
        let (known, why) = (fake::screens::find(screen).is_some(), "no such screen");
        #[cfg(not(feature = "fake"))]
        let (known, why) = (false, "dev screens need a fake build");
        if !known {
            // The capture script relies on the non-zero exit.
            eprintln!("--screen {screen}: {why}");
            return ExitCode::from(2);
        }
    }
    let instance = match args.instance.as_deref() {
        Some(name) => Instance::new(name),
        None => Instance::from_env(),
    };
    let instance = match instance {
        Ok(instance) => instance,
        Err(e) => {
            eprintln!("tavo-gui: {e}");
            return ExitCode::from(2);
        }
    };
    // A fake build touches no real folder, so it logs to stderr.
    #[cfg(feature = "fake")]
    let log_to: Option<std::path::PathBuf> = None;
    #[cfg(not(feature = "fake"))]
    let log_to = tavo_ipc::Paths::for_instance(&instance)
        .ok()
        .map(|p| p.log_dir);
    if let Err(e) = logging::init(log_to.as_deref(), args.log_level.as_deref()) {
        // The window works without a log.
        eprintln!("tavo-gui: {e}");
    }
    let elevated = tavo_ipc::is_elevated();
    // The elevated window's dev screen shows it without anything running as administrator.
    #[cfg(feature = "fake")]
    let elevated = elevated || args.screen.as_deref() == Some("elevated");
    // A dev screen (fake builds only) never hands off to an open window. An elevated window must
    // not be the one a normal launch raises.
    let listener = if args.screen.is_some() || elevated {
        None
    } else {
        match process::claim(&instance) {
            Claim::First(listener) => Some(listener),
            Claim::SentShow => return ExitCode::SUCCESS,
            Claim::GaveUp => return ExitCode::FAILURE,
        }
    };
    application().with_assets(assets::AppAssets).run(move |cx| {
        gpui_kit::init(cx);
        assets::load_fonts(cx);
        theme::init(cx);
        widgets::set_material_icons(true, cx);
        widgets::init(cx);
        shell::bind_keys(cx);
        #[cfg(feature = "fake")]
        let log_dir = Some(std::path::PathBuf::from(r"D:\Example\tavo\logs"));
        #[cfg(not(feature = "fake"))]
        let log_dir = log_to;
        if let Some(dir) = log_dir {
            cx.set_global(pages::settings::LogDir(dir));
        }
        // A fake build has no daemon to say where the config folder is.
        #[cfg(feature = "fake")]
        if let Some(dir) = std::env::var_os("TAVO_FAKE_THEMES_DIR") {
            theme::watch(dir.into(), cx);
        }
        let (width, height) = (1280., 760.);
        // A dev screen may need a taller window.
        #[cfg(feature = "fake")]
        let (width, height) = (args.screen.as_deref())
            .and_then(fake::screens::find)
            .map_or((width, height), |screen| screen.size);
        let options = WindowOptions {
            titlebar: Some(TitlebarOptions {
                title: Some(PRODUCT_NAME.into()),
                ..TitleBar::title_bar_options()
            }),
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(width), px(height)),
                cx,
            ))),
            window_min_size: Some(size(px(960.), px(640.))),
            ..TitleBar::window_options()
        };
        #[cfg(feature = "fake")]
        let connect = |cx: &mut App| fake::connect(args.screen.as_deref(), cx);
        #[cfg(not(feature = "fake"))]
        let connect = |cx: &mut App| {
            tracing::info!(instance = instance.name(), "opening the window");
            let connection = session::ipc::connect(instance.clone(), cx);
            (connection, model::Opening::default())
        };
        let opened = shell::open_root(options, elevated, connect, cx);
        cx.spawn(async move |cx| {
            let window = opened.await.expect("failed to open the window");
            cx.update(|cx| {
                quit_on_close(window, cx);
                if let Some(listener) = listener {
                    process::raise_on_show(listener, window, cx);
                }
            });
        })
        .detach();
    });
    ExitCode::SUCCESS
}

/// Closing the window quits the app.
fn quit_on_close(window: AnyWindowHandle, cx: &mut App) {
    let id = window.window_id();
    cx.on_window_closed(move |cx, closed| {
        if closed == id {
            cx.quit();
        }
    })
    .detach();
}
