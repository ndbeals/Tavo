//! `tavo-gui`: the tavo window.
#![windows_subsystem = "windows"]

mod args;
mod assets;
#[cfg(any(test, feature = "fake"))]
mod fake;
#[cfg(test)]
mod guards;
mod model;
// The shell reads part of it; the pages and the IPC connection (Task 24) read and build the rest.
#[allow(dead_code)]
mod protocol;
mod session;
mod shell;
mod theme;
mod widgets;

use std::process::ExitCode;

use gpui_kit::component::TitleBar;
use gpui_kit::*;

use args::GuiArgs;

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
    application().with_assets(assets::AppAssets).run(move |cx| {
        gpui_kit::init(cx);
        assets::load_fonts(cx);
        theme::init(cx);
        widgets::set_material_icons(true, cx);
        shell::bind_keys(cx);
        // A fake build has no daemon to say where the config folder is.
        #[cfg(feature = "fake")]
        if let Some(dir) = std::env::var_os("TAVO_FAKE_THEMES_DIR") {
            theme::watch(dir.into(), cx);
        }
        #[cfg(feature = "fake")]
        let (connection, opening) = fake::connect(args.screen.as_deref(), cx);
        #[cfg(not(feature = "fake"))]
        let (connection, opening) = (session::Connection::none(), model::Opening::default());
        let (width, height) = (1280., 760.);
        // A dev screen may need a taller window.
        #[cfg(feature = "fake")]
        let (width, height) = (args.screen.as_deref())
            .and_then(fake::screens::find)
            .map_or((width, height), |screen| screen.size);
        let options = WindowOptions {
            titlebar: Some(TitlebarOptions {
                title: Some("tavo".into()),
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
        let session = cx.new(|cx| session::Session::new(connection, cx));
        let (window, _) = open_window(options, cx, |window, cx| {
            cx.new(|cx| shell::Shell::open(opening, session, window, cx))
        })
        .expect("failed to open the window");
        quit_on_close(window, cx);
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
