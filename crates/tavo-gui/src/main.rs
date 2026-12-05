//! `tavo-gui`: the tavo window.
#![windows_subsystem = "windows"]

mod args;
mod assets;
// Parts of the next four have no reader until the shell (Task 6) and the pages; remove the
// `allow`s as they do.
#[cfg(any(test, feature = "fake"))]
#[allow(dead_code)]
mod fake;
#[cfg(test)]
mod guards;
#[allow(dead_code)]
mod model;
#[allow(dead_code)]
mod protocol;
#[allow(dead_code)]
mod session;
#[cfg(any(test, feature = "fake"))]
mod smoke;
mod theme;

use std::process::ExitCode;

use gpui_kit::component::{ActiveTheme as _, TitleBar};
use gpui_kit::*;

use args::GuiArgs;

fn main() -> ExitCode {
    let args = GuiArgs::parse();
    // Dev screens show the fake daemon's data, so only a fake build has them.
    if let Some(screen) = &args.screen
        && (!cfg!(feature = "fake") || screen != "smoke")
    {
        eprintln!("--screen {screen}: no such screen (fake builds have: smoke)");
        return ExitCode::from(2);
    }
    application().with_assets(assets::AppAssets).run(move |cx| {
        gpui_kit::init(cx);
        assets::load_fonts(cx);
        theme::init(cx);
        // A fake build has no daemon to say where the config folder is.
        #[cfg(feature = "fake")]
        if let Some(dir) = std::env::var_os("TAVO_FAKE_THEMES_DIR") {
            theme::watch(dir.into(), cx);
        }
        let options = WindowOptions {
            titlebar: Some(TitlebarOptions {
                title: Some("tavo".into()),
                ..TitleBar::title_bar_options()
            }),
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(1280.), px(760.)),
                cx,
            ))),
            window_min_size: Some(size(px(960.), px(640.))),
            ..TitleBar::window_options()
        };
        #[cfg(feature = "fake")]
        if args.screen.is_some() {
            let (window, _) =
                open_window(options, cx, smoke::Smoke::build).expect("failed to open the window");
            quit_on_close(window, cx);
            return;
        }
        #[cfg(feature = "fake")]
        let connection = fake::connect(args.screen.as_deref(), cx);
        #[cfg(not(feature = "fake"))]
        let connection = session::Connection::none();
        let session = cx.new(|cx| session::Session::new(connection, cx));
        let (window, _) = open_window(options, cx, |_, cx| {
            cx.new(|_| Placeholder { _session: session })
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

/// The window until the shell exists: title bar and an empty page.
struct Placeholder {
    /// Kept alive for the window's life.
    _session: Entity<session::Session>,
}

impl Render for Placeholder {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(cx.theme().background)
            .child(TitleBar::new())
    }
}
