//! The shell against the fake daemon: what it shows, and what its controls ask for.

use std::time::Duration;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    AnyWindowHandle, AppContext as _, Bounds, ElementId, Entity, TestAppContext, WindowBounds,
    WindowOptions, px, size,
};

// Not `super::*`: the module's `gpui_kit::*` would shadow `#[test]`.
use super::switcher::battery_tone;
use super::{Shell, Switcher, bind_keys, open_root, switcher, switcher_mode};
use crate::fake::FakeDaemon;
use crate::model::{ActiveReason, HistoryStatus, Opening, ProfileId, View};
use crate::protocol::{DeviceKind, DeviceSwitcher, Inbound, Request, Update};
use crate::session::Session;
use crate::widgets::Tone;

fn id(s: &str) -> ProfileId {
    ProfileId::new(s).unwrap()
}

fn open(cx: &mut TestAppContext, daemon: FakeDaemon) -> (AnyWindowHandle, Entity<Session>) {
    let (window, session, _) = open_with_shell(cx, daemon);
    (window, session)
}

fn open_with_shell(
    cx: &mut TestAppContext,
    daemon: FakeDaemon,
) -> (AnyWindowHandle, Entity<Session>, Entity<Shell>) {
    let mut session = None;
    let opened = cx.update(|cx| {
        gpui_kit::init(cx);
        crate::assets::load_fonts(cx);
        crate::theme::init(cx);
        bind_keys(cx);
        let connection = crate::fake::serve(daemon, cx);
        let model = cx.new(|cx| Session::new(connection, cx));
        session = Some(model.clone());
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds {
                origin: Default::default(),
                size: size(px(1280.), px(760.)),
            })),
            ..Default::default()
        };
        let opening = Opening::default();
        gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| Shell::open(opening, model, window, cx))
        })
    });
    let (handle, shell) = cx
        .foreground_executor()
        .block_test(opened)
        .expect("open window");
    cx.run_until_parked();
    (handle, session.expect("made above"), shell)
}

/// A dialog belongs to the view it was opened on, so a save waiting in one is left with it.
#[gpui_kit::test]
fn leaving_the_view_closes_its_dialog(cx: &mut TestAppContext) {
    let (window, _, shell) = open_with_shell(cx, FakeDaemon::seeded());
    let answer = cx
        .update_window(window, |_, window, cx| {
            crate::dialogs::confirm::quit_ghub(window, cx)
        })
        .unwrap();
    cx.run_until_parked();
    assert!(shown(window, "dialog-confirm", cx));
    cx.update_window(window, |_, window, cx| {
        shell.update(cx, |shell, cx| shell.show(View::Settings, window, cx))
    })
    .unwrap();
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    assert!(!shown(window, "dialog-confirm", cx));
    cx.spawn(|_| async move { assert!(!answer.await) }).detach();
    cx.run_until_parked();
}

fn shown(window: AnyWindowHandle, id: impl Into<ElementId>, cx: &mut TestAppContext) -> bool {
    let id = id.into();
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.try_find(id).is_some()
    })
    .unwrap()
}

fn click(window: AnyWindowHandle, id: impl Into<ElementId>, cx: &mut TestAppContext) {
    let id = id.into();
    cx.update_window(window, |_, window, cx| window.click(id, cx))
        .unwrap();
    cx.run_until_parked();
}

fn press(window: AnyWindowHandle, key: &str, cx: &mut TestAppContext) {
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.press(key, cx);
    })
    .unwrap();
    cx.run_until_parked();
}

/// Opens the picker and takes the row above Shooter's (the list is in id order).
fn pick_racing(window: AnyWindowHandle, cx: &mut TestAppContext) {
    click(window, "profile-picker", cx);
    press(window, "up", cx);
    press(window, "enter", cx);
}

fn active(session: &Entity<Session>, cx: &mut TestAppContext) -> (ProfileId, ActiveReason) {
    session.read_with(cx, |s, _| {
        let active = &s.state().profiles.as_ref().unwrap().active;
        (active.id.clone(), active.reason)
    })
}

fn pin(session: &Entity<Session>, cx: &mut TestAppContext) -> Option<ProfileId> {
    session.read_with(cx, |s, _| {
        s.state()
            .profiles
            .as_ref()
            .unwrap()
            .settings
            .app
            .pinned
            .clone()
    })
}

#[gpui_kit::test]
fn elevated_window_does_not_connect(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::assets::load_fonts(cx);
        crate::theme::init(cx);
    });
    let open = |elevated, cx: &mut TestAppContext| {
        let mut connected = false;
        let opened = cx.update(|cx| {
            let connect = |cx: &mut gpui_kit::App| {
                connected = true;
                crate::fake::connect(None, cx)
            };
            open_root(WindowOptions::default(), elevated, connect, cx)
        });
        let window = cx
            .foreground_executor()
            .block_test(opened)
            .expect("open window");
        cx.run_until_parked();
        (window, connected)
    };
    let (elevated, normal) = (open(true, cx), open(false, cx));
    assert!(!elevated.1);
    assert!(shown(elevated.0, "elevated", cx));
    assert!(!shown(elevated.0, "page-Buttons", cx));

    assert!(normal.1);
    assert!(shown(normal.0, "page-Buttons", cx));
    assert!(!shown(normal.0, "elevated", cx));
}

#[test]
fn automatic_uses_dropdown_for_one_and_rail_for_two() {
    use DeviceSwitcher::{Automatic, Dropdown, Rail};
    assert_eq!(switcher_mode(Automatic, 1), Switcher::Dropdown);
    assert_eq!(switcher_mode(Automatic, 2), Switcher::Rail);
    assert_eq!(switcher_mode(Rail, 1), Switcher::Rail);
    assert_eq!(switcher_mode(Dropdown, 3), Switcher::Dropdown);
}

#[gpui_kit::test]
fn offline_devices_count_for_the_switcher(cx: &mut TestAppContext) {
    let mut daemon = FakeDaemon::seeded();
    // The connected mouse and the offline headset.
    daemon.devices.retain(|d| d.kind != DeviceKind::Keyboard);
    let (window, _) = open(cx, daemon);
    assert!(shown(window, "rail", cx));
}

#[test]
fn battery_tone_is_amber_only_below_the_warning() {
    assert_eq!(battery_tone(41, 15, false), Tone::Ok);
    assert_eq!(battery_tone(15, 15, false), Tone::Warn);
    assert_eq!(battery_tone(4, 15, true), Tone::Bad);
}

#[test]
fn battery_tooltip_words() {
    let daemon = FakeDaemon::seeded();
    let reading = daemon.devices[0].battery.as_ref().unwrap();
    assert_eq!(
        switcher::battery_words(reading, std::time::SystemTime::now()),
        "4.02 V · read 3 min ago · not charging"
    );
}

#[gpui_kit::test]
fn picking_a_profile_sends_use_profile(cx: &mut TestAppContext) {
    let (window, session) = open(cx, FakeDaemon::seeded());
    pick_racing(window, cx);
    assert_eq!(active(&session, cx), (id("racing"), ActiveReason::Manual));
    assert_eq!(pin(&session, cx), None);
}

#[gpui_kit::test]
fn picking_while_pinned_moves_the_pin(cx: &mut TestAppContext) {
    let mut daemon = FakeDaemon::seeded();
    daemon.settings.app.pinned = Some(id("shooter"));
    let (window, session) = open(cx, daemon);
    pick_racing(window, cx);
    assert_eq!(pin(&session, cx), Some(id("racing")));
    assert_eq!(active(&session, cx), (id("racing"), ActiveReason::Pinned));
}

/// R8: the picker shows the active profile, also when the daemon changes it by itself.
#[gpui_kit::test]
fn picker_follows_the_active_profile(cx: &mut TestAppContext) {
    let (_, session, shell) = open_with_shell(cx, FakeDaemon::seeded());
    let picked = |cx: &mut TestAppContext| {
        shell.read_with(cx, |shell, cx| {
            shell.picker.read(cx).selected_value().cloned()
        })
    };
    assert_eq!(picked(cx).as_deref(), Some("Shooter"));
    session
        .update(cx, |s, cx| s.request(Request::UseProfile(id("games")), cx))
        .detach();
    cx.run_until_parked();
    assert_eq!(picked(cx).as_deref(), Some("Games"));
}

/// In both modes a pick selects the device; the dropdown closes itself.
#[gpui_kit::test]
fn picking_a_device_selects_it(cx: &mut TestAppContext) {
    let name = |session: &Entity<Session>, cx: &mut TestAppContext| {
        session.read_with(cx, |s, _| s.selected_device().unwrap().info.name.clone())
    };
    let (window, session) = open(cx, FakeDaemon::seeded());
    click(window, ("rail", 1usize), cx);
    assert_eq!(name(&session, cx), "G915 TKL");

    let mut daemon = FakeDaemon::seeded();
    daemon.settings.gui.device_switcher = DeviceSwitcher::Dropdown;
    let (window, session) = open(cx, daemon);
    assert!(!shown(window, "rail", cx));
    click(window, "device-block", cx);
    assert!(shown(window, "device-menu", cx));
    click(window, ("device", 1usize), cx);
    assert_eq!(name(&session, cx), "G915 TKL");
    assert!(!shown(window, "device-menu", cx));
}

#[gpui_kit::test]
fn pin_button_toggles_the_pin(cx: &mut TestAppContext) {
    let (window, session) = open(cx, FakeDaemon::seeded());
    click(window, "pin", cx);
    assert_eq!(pin(&session, cx), Some(id("shooter")));
    click(window, "pin", cx);
    assert_eq!(pin(&session, cx), None);
}

#[gpui_kit::test]
fn profiles_page_hides_the_picker(cx: &mut TestAppContext) {
    let (window, _) = open(cx, FakeDaemon::seeded());
    assert!(shown(window, "profile-picker", cx));
    click(window, "nav-Profiles", cx);
    assert!(!shown(window, "profile-picker", cx));
}

/// Ctrl+, opens Settings; Ctrl+Z and Ctrl+Y reach the daemon only when it has a step.
#[gpui_kit::test]
fn shortcuts_follow_the_history(cx: &mut TestAppContext) {
    let (outbound, mut requests) = tokio::sync::mpsc::unbounded_channel();
    let (replies, inbound) = tokio::sync::mpsc::unbounded_channel();
    let mut daemon = FakeDaemon::seeded();
    daemon.history = HistoryStatus {
        can_undo: true,
        can_redo: true,
    };
    for message in daemon.snapshot() {
        replies.send(message).unwrap();
    }
    let window = cx.update(|cx| {
        gpui_kit::init(cx);
        crate::assets::load_fonts(cx);
        crate::theme::init(cx);
        bind_keys(cx);
        let connection = crate::session::Connection { outbound, inbound };
        let session = cx.new(|cx| Session::new(connection, cx));
        let opening = Opening::default();
        gpui_kit::open_window(Default::default(), cx, |window, cx| {
            cx.new(|cx| Shell::open(opening, session, window, cx))
        })
    });
    let window = cx
        .foreground_executor()
        .block_test(window)
        .expect("open window")
        .0;
    cx.run_until_parked();

    let mut sent = || {
        std::iter::from_fn(|| requests.try_recv().ok())
            .map(|envelope| envelope.request)
            .collect::<Vec<_>>()
    };
    for key in ["ctrl-y", "ctrl-shift-z", "ctrl-z"] {
        press(window, key, cx);
    }
    assert_eq!(sent(), [Request::Redo, Request::Redo, Request::Undo]);
    // The title bar's buttons do the same.
    click(window, "redo", cx);
    click(window, "undo", cx);
    assert_eq!(sent(), [Request::Redo, Request::Undo]);

    // Nothing left to redo: neither the keys nor the button ask.
    let history = HistoryStatus {
        can_undo: true,
        can_redo: false,
    };
    replies
        .send(Inbound::Update(Update::History(history)))
        .unwrap();
    cx.run_until_parked();
    for key in ["ctrl-y", "ctrl-shift-z"] {
        press(window, key, cx);
    }
    click(window, "redo", cx);
    assert_eq!(sent(), []);

    assert!(shown(window, "profile-picker", cx));
    press(window, "ctrl-,", cx);
    assert!(shown(window, "page-Settings", cx));
}
