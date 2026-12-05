//! What every page shares: its header, and whether it may edit and save.

use std::path::{Path, PathBuf};

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::settings::open_folder;
use crate::dialogs::save_to_mouse;
use crate::model::ProfileId;
use crate::protocol::{DeviceState, GhubState, Presence};
use crate::session::{Session, State};
use crate::shell::problems::{Problem, profile_error};
use crate::theme::ActivePalette as _;
use crate::widgets::{Banner, Button, Dimmed};

/// What a page may do with the profile it shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PageState {
    /// The profile's file takes no edits.
    pub read_only: bool,
    /// "Save to mouse" can run now: the mouse is awake and nothing else holds it. A profile
    /// without a slot can still be saved: the dialog asks for one.
    pub can_save: bool,
    /// The mouse answers: it is awake and nothing else holds it.
    pub live: bool,
}

/// Whether the daemon says the config file at `path`, under the config folder, takes no edits.
pub fn refuses_edits(state: &State, path: &[&str]) -> bool {
    state.config.as_ref().is_some_and(|config| {
        let mut file = PathBuf::from(&config.config_dir);
        file.extend(path);
        let mut files = config.files.iter();
        files.any(|f| f.edits_refused && Path::new(&f.path) == file)
    })
}

pub fn page_state(state: &State, device: Option<&DeviceState>, profile: &ProfileId) -> PageState {
    let read_only = refuses_edits(state, &["profiles", &format!("{profile}.toml")]);
    let awake = device.is_some_and(|d| d.presence == Presence::Connected);
    let live = awake && state.ghub == GhubState::NotRunning;
    PageState {
        read_only,
        can_save: !read_only && live,
        live,
    }
}

/// 25c: why `profile` takes no edits here, with the way to its file. `None` while it does.
pub fn read_only_banner(state: &State, profile: &ProfileId) -> Option<impl IntoElement + use<>> {
    let config = state.config.as_ref()?;
    let file = format!("{profile}.toml");
    if !refuses_edits(state, &["profiles", &file]) {
        return None;
    }
    // Without an error to show, the file is only named.
    let what = match profile_error(config, profile) {
        Some(Problem {
            line: Some(line),
            message,
            ..
        }) => format!(" line {line} · {message}"),
        _ => String::new(),
    };
    let path = PathBuf::from(&config.config_dir)
        .join("profiles")
        .join(&file);
    let open = Button::new("banner-open", "Open file")
        .on_click(move |_, _, cx| open_folder(path.clone(), cx));
    let banner = Banner::new("This profile's file has a problem, so it's read-only here.")
        .location(format!(
            "profiles/{file}{what} · the last good version stays in use"
        ))
        .action(open);
    Some(
        div()
            .id("read-only-banner")
            .test_support()
            .flex_none()
            .child(banner),
    )
}

/// 23b: a sleeping mouse's pages still take edits.
pub fn asleep_hint(
    device: Option<&DeviceState>,
    may: PageState,
    cx: &App,
) -> Option<impl IntoElement + use<>> {
    let asleep = device.is_some_and(|d| d.presence == Presence::Asleep);
    (asleep && !may.read_only).then(|| {
        div()
            .id("asleep-hint")
            .test_support()
            .flex_none()
            .px(px(16.))
            .py(px(8.))
            .text_size(px(12.))
            .line_height(px(16.))
            .text_color(cx.palette().muted_text)
            .child("Pages stay editable while the mouse sleeps.")
    })
}

/// A page's body, or the part of it, that shows a profile: while that is read-only, at half
/// strength and out of the mouse's reach (the wheel still scrolls). Call it after the last child.
/// The controls in it are the page's to disable, for the keyboard.
pub fn read_only_body<E>(body: E, read_only: bool) -> AnyElement
where
    E: Styled + ParentElement + IntoElement,
{
    if !read_only {
        return body.into_any_element();
    }
    let cover = div().absolute().inset_0().block_mouse_except_scroll();
    Dimmed::new(body.relative().opacity(0.5).child(cover)).into_any_element()
}

/// A page's header, 55 high with its hairline: the title, the profile line under it and the
/// actions at the right, 8 apart. With no line the title stands in the middle.
pub fn page_header<L: IntoElement>(
    title: &'static str,
    line: Option<L>,
    actions: Vec<AnyElement>,
    cx: &App,
) -> impl IntoElement + use<L> {
    let p = cx.palette();
    let titles = div()
        .min_w_0()
        .child(
            div()
                .text_size(px(15.))
                .line_height(px(20.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(title),
        )
        .when_some(line, |titles, line| {
            titles.child(
                div()
                    .h(px(18.))
                    .truncate()
                    .text_size(px(13.))
                    .line_height(px(18.))
                    .text_color(p.muted_text)
                    .child(line),
            )
        });
    div()
        .flex_none()
        .min_h(px(55.))
        .flex()
        .items_center()
        .justify_between()
        .gap(px(8.))
        .px(px(16.))
        .py(px(8.))
        .border_b_1()
        .border_color(p.border)
        .child(titles)
        .child(div().flex().flex_none().gap(px(8.)).children(actions))
}

/// The header's "Save to mouse": it opens the confirm for `profile`, the one the page shows.
pub fn save_button(state: PageState, session: &Entity<Session>, profile: &ProfileId) -> Button {
    let (session, profile) = (session.clone(), profile.clone());
    Button::save_to_mouse("save-to-mouse")
        .disabled(!state.can_save)
        .on_click(move |_, window, cx| save_to_mouse::open(&session, profile.clone(), window, cx))
}

#[cfg(test)]
mod tests {
    // Not `super::*`: the module's `gpui_kit::*` would shadow `#[test]`.
    use super::page_state;
    use crate::fake::FakeDaemon;
    use crate::model::ProfileId;
    use crate::protocol::{GhubState, Presence};
    use crate::session::State;

    #[test]
    fn asleep_keeps_editing_but_not_saving() {
        let daemon = FakeDaemon::seeded();
        let state = State {
            config: Some(daemon.config.clone()),
            ..State::default()
        };
        let shooter = ProfileId::new("shooter").unwrap();
        let mut mouse = daemon.devices[0].clone();
        let at = |state: &State, mouse: &_| page_state(state, Some(mouse), &shooter);
        let awake = at(&state, &mouse);
        assert_eq!((awake.read_only, awake.can_save), (false, true));
        mouse.presence = Presence::Asleep;
        let asleep = at(&state, &mouse);
        assert_eq!((asleep.read_only, asleep.can_save), (false, false));

        // G HUB holds the mouse, and a broken file is read-only.
        mouse.presence = Presence::Connected;
        let ghub = State {
            ghub: GhubState::Running,
            ..state.clone()
        };
        assert!(!at(&ghub, &mouse).can_save);
        let mut broken = state.clone();
        let config = broken.config.as_mut().unwrap();
        config.files.push(tavo_ipc::ConfigFileStatus {
            path: format!(r"{}\profiles\shooter.toml", config.config_dir),
            diagnostics: Vec::new(),
            edits_refused: true,
            unsaved_changes: false,
        });
        let broken = at(&broken, &mouse);
        assert_eq!((broken.read_only, broken.can_save), (true, false));
    }
}
