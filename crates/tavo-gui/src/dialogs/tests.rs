//! The dialogs in a window whose daemon answers only when a test says so: a reply stays held
//! until `answer` releases it.

// Not `gpui_kit::*`: it would shadow `#[test]`.
use std::path::Path;

use gpui_kit::test::{TestEventExt as _, TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{
    AnyWindowHandle, AppContext as _, ElementId, InputEvent as _, Keystroke, MouseDownEvent,
    MouseUpEvent, Role, TestAppContext, px, size,
};
use tavo_ipc::{ConfigFileStatus, SaveReply};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};

use super::add_app::picked;
use super::delete_profile::delete_message;
use super::new_profile::new_id;
use super::save_to_mouse::slot_choices;
use crate::fake::FakeDaemon;
use crate::model::{Edit, Opening, ProfileId, View};
use crate::pages::testing::{self, press, type_over};
use crate::protocol::{
    Envelope, GhubState, Inbound, LinkWhen, Reply, Request, RequestError, Update,
};

const SHOOTER_EXE: &str = r"D:\Games\ExampleShooter\ExampleShooter.exe";
const BROWSER_EXE: &str = r"C:\Program Files\ExampleBrowser\ExampleBrowser.exe";

fn id(id: &str) -> ProfileId {
    ProfileId::new(id).unwrap()
}

fn slot_change(slot: u8) -> Request {
    Request::Edit(Edit::SetOnboardSlot {
        profile: id("shooter"),
        slot: Some(slot),
    })
}

fn save(profile: &str) -> Request {
    Request::SaveToMouse(id(profile))
}

struct Window {
    handle: AnyWindowHandle,
    requests: UnboundedReceiver<Envelope>,
    replies: UnboundedSender<Inbound>,
    daemon: FakeDaemon,
}

fn open_on(daemon: FakeDaemon, view: View, cx: &mut TestAppContext) -> Window {
    let opening = Opening {
        view,
        ..Opening::default()
    };
    // Tall enough for every Settings row.
    let tall = Some(size(px(1280.), px(1700.)));
    let (handle, requests, replies) = testing::open_on(&daemon, opening, tall, cx);
    Window {
        handle,
        requests,
        replies,
        daemon,
    }
}

fn open(view: View, cx: &mut TestAppContext) -> Window {
    open_on(FakeDaemon::seeded(), view, cx)
}

/// Shooter with no slot, so a save has to set one first.
fn host_mode(cx: &mut TestAppContext) -> Window {
    let mut daemon = FakeDaemon::seeded();
    daemon.profiles.get_mut(&id("shooter")).unwrap().onboard = None;
    open_on(daemon, View::Profiles, cx)
}

/// Lets a dialog finish entering or leaving.
fn settle(cx: &mut TestAppContext) {
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(1));
    cx.run_until_parked();
}

impl Window {
    /// Every request not yet looked at, each still unanswered.
    fn take(&mut self) -> Vec<Envelope> {
        std::iter::from_fn(|| self.requests.try_recv().ok()).collect()
    }

    fn sent(&mut self) -> Vec<Request> {
        self.take().into_iter().map(|e| e.request).collect()
    }

    /// Releases the reply to `envelope`: what the daemon does with it, then its answer.
    fn answer(&mut self, envelope: Envelope, cx: &mut TestAppContext) {
        for mut message in self.daemon.handle(envelope.request) {
            if let Inbound::Reply { id, .. } = &mut message {
                *id = envelope.id;
            }
            self.replies.send(message).unwrap();
        }
        settle(cx);
    }

    fn reply(&self, id: u64, result: Result<Reply, RequestError>, cx: &mut TestAppContext) {
        self.replies.send(Inbound::Reply { id, result }).unwrap();
        settle(cx);
    }

    fn fail(&self, envelope: &Envelope, message: &str, cx: &mut TestAppContext) {
        let error = RequestError {
            message: message.into(),
            code: Some(-32005),
        };
        self.reply(envelope.id, Err(error), cx);
    }

    fn report(&self, update: Update, cx: &mut TestAppContext) {
        self.replies.send(Inbound::Update(update)).unwrap();
        settle(cx);
    }

    fn click(&self, element: impl Into<ElementId>, cx: &mut TestAppContext) {
        let element = element.into();
        cx.update_window(self.handle, |_, window, cx| window.click(element, cx))
            .unwrap();
        settle(cx);
    }

    fn press(&self, key: &str, cx: &mut TestAppContext) {
        press(self.handle, key, cx);
        settle(cx);
    }

    /// (disabled, focused) of an element on screen.
    fn find(&self, element: impl Into<ElementId>, cx: &mut TestAppContext) -> Option<(bool, bool)> {
        let element = element.into();
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            let found = window.try_find(element);
            found.map(|f| (f.disabled() == Some(true), f.focused() == Some(true)))
        })
        .unwrap()
    }

    fn shows(&self, element: impl Into<ElementId>, cx: &mut TestAppContext) -> bool {
        self.find(element, cx).is_some()
    }

    /// Whether `element` is on screen inside `scope`: the page behind a dialog draws its own copy.
    fn shows_in(
        &self,
        scope: &'static str,
        element: impl Into<ElementId>,
        cx: &mut TestAppContext,
    ) -> bool {
        let element = element.into();
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.within(scope).try_find(element).is_some()
        })
        .unwrap()
    }

    fn enabled(&self, element: &'static str, cx: &mut TestAppContext) -> bool {
        !self.find(element, cx).expect(element).0
    }

    fn labelled(&self, label: &str, cx: &mut TestAppContext) -> bool {
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.try_find_by_label(label).is_some()
        })
        .unwrap()
    }

    /// Two whole clicks on the frame that is on screen for the first.
    fn double_click(&self, element: &'static str, cx: &mut TestAppContext) {
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            let position = window.find(element).bounds().center();
            window.pointer_move(position, None, cx);
            for _ in 0..2 {
                let down = MouseDownEvent {
                    position,
                    click_count: 1,
                    ..Default::default()
                };
                window.dispatch_event(down.to_platform_input(), cx);
                let up = MouseUpEvent {
                    position,
                    click_count: 1,
                    ..Default::default()
                };
                window.dispatch_event(up.to_platform_input(), cx);
            }
        })
        .unwrap();
        settle(cx);
    }

    /// Tabs to the dialog's confirm button and presses Enter twice before the next frame.
    fn enter_on_confirm(&self, cx: &mut TestAppContext) {
        for _ in 0..6 {
            if self.find("dialog-confirm", cx).is_some_and(|f| f.1) {
                break;
            }
            self.press("tab", cx);
        }
        assert!(self.find("dialog-confirm", cx).unwrap().1, "Tab reaches it");
        cx.update_window(self.handle, |_, window, cx| {
            let enter = Keystroke::parse("enter").unwrap();
            window.dispatch_keystroke(enter.clone(), cx);
            window.key_up("enter", cx);
            window.dispatch_keystroke(enter, cx);
            window.key_up("enter", cx);
        })
        .unwrap();
        settle(cx);
    }

    /// Enter from wherever focus is, and from the button if Tab reaches it.
    fn enter_nothing(&self, cx: &mut TestAppContext) {
        self.press("enter", cx);
        for _ in 0..4 {
            self.press("tab", cx);
            if self.find("dialog-confirm", cx).is_some_and(|f| f.1) {
                self.press("enter", cx);
            }
        }
    }

    /// Opens the save dialog from the page.
    fn ask_to_save(&mut self, cx: &mut TestAppContext) {
        self.click("save-to-mouse", cx);
        assert!(self.shows("dialog-confirm", cx));
        assert_eq!(self.sent(), [], "opening sends nothing");
    }
}

#[test]
fn ids_come_from_names() {
    let made = |name: &str, existing: &[ProfileId]| new_id(name, existing).map(|i| i.to_string());
    assert_eq!(made("Arena", &[]), Some("arena".into()));
    assert_eq!(made("My Game!", &[]), Some("my-game".into()));
    assert_eq!(made("Arena", &[id("arena")]), Some("arena-2".into()));
    let two = [id("arena"), id("arena-2")];
    assert_eq!(made("Arena", &two), Some("arena-3".into()));
    assert_eq!(made("con", &[]), Some("con-2".into()));
    assert_eq!(made("Игра", &[]), Some("profile".into()));
    assert_eq!(made("  ", &[]), None);
    // A long name still leaves an id with room for its number.
    let long = "a".repeat(100);
    let first = new_id(&long, &[]).unwrap();
    assert!(new_id(&long, &[first]).is_some());
}

#[test]
fn delete_message_names_children() {
    let names = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<Vec<_>>();
    assert_eq!(
        delete_message(
            "Games",
            &names(&["Shooter", "Strategy", "Racing"]),
            "Default"
        ),
        "Its children Shooter, Strategy and Racing move up to Default. You can undo this."
    );
    assert_eq!(
        delete_message("Desktop", &names(&["Browser"]), "Default"),
        "Its child Browser moves up to Default. You can undo this."
    );
    assert_eq!(
        delete_message("Shooter", &[], "Games"),
        "Shooter is removed. You can undo this."
    );
}

#[test]
fn used_slots_are_disabled() {
    let daemon = FakeDaemon::seeded();
    let profiles = daemon.snapshot().into_iter().find_map(|m| match m {
        Inbound::Update(Update::Profiles(all)) => Some(all),
        _ => None,
    });
    let profiles = profiles.unwrap();
    let used = |slot, by: Option<&str>| (slot, by.map(str::to_owned));
    // Its own slot is free to it.
    assert_eq!(
        slot_choices(&profiles, &id("shooter")),
        [
            used(2, None),
            used(3, Some("Racing")),
            used(4, None),
            used(5, None)
        ]
    );
    assert_eq!(
        slot_choices(&profiles, &id("strategy")),
        [
            used(2, Some("Shooter")),
            used(3, Some("Racing")),
            used(4, None),
            used(5, None)
        ]
    );
}

#[test]
fn browse_accepts_only_exe_or_folder() {
    let app = |path: &str| picked(Path::new(path), false);
    assert_eq!(app(r"D:\Games\a.EXE"), Some(r"D:\Games\a.EXE".into()));
    assert_eq!(app(r"D:\Games\notes.txt"), None);
    assert_eq!(app(r"D:\Games\a.exe.lnk"), None);
    assert_eq!(app(r"D:\Games\exe"), None);
    let dir = env!("CARGO_MANIFEST_DIR");
    assert_eq!(app(dir), None, "a folder is not an app");
    // A folder keeps its trailing backslash, once.
    let folder = picked(Path::new(dir), true).unwrap();
    assert!(
        folder.ends_with('\\') && !folder.ends_with(r"\\"),
        "{folder}"
    );
    assert_eq!(picked(Path::new(&folder), true), Some(folder));
    let file = Path::new(dir).join("Cargo.toml");
    assert_eq!(picked(&file, true), None);
}

#[gpui_kit::test]
fn new_child_profile_inherits_from_the_tree_selection(cx: &mut TestAppContext) {
    let mut w = open(View::Profiles, cx);
    w.click("profile-racing", cx);
    w.click("new-child-profile", cx);
    // A blank name creates nothing.
    assert!(!w.enabled("dialog-confirm", cx));
    w.press("enter", cx);
    w.click("dialog-confirm", cx);
    assert_eq!(w.sent(), []);

    type_over(w.handle, "Arena", cx);
    assert!(w.enabled("dialog-confirm", cx));
    w.press("enter", cx);
    let create = Request::Edit(Edit::CreateProfile {
        id: id("arena"),
        name: Some("Arena".into()),
        parent: Some(id("racing")),
    });
    assert_eq!(w.sent(), [create]);
    assert!(!w.shows("dialog-confirm", cx));
}

#[gpui_kit::test]
fn new_profile_goes_under_default_whatever_is_selected(cx: &mut TestAppContext) {
    let mut w = open(View::Profiles, cx);
    w.click("profile-racing", cx);
    w.click("new-profile", cx);
    type_over(w.handle, "Arena", cx);
    w.press("enter", cx);
    let create = Request::Edit(Edit::CreateProfile {
        id: id("arena"),
        name: Some("Arena".into()),
        parent: None,
    });
    assert_eq!(w.sent(), [create]);
}

/// Shooter with its report rate changed since the save: the dialog lists what a save would change.
#[gpui_kit::test]
fn the_save_dialog_lists_what_differs(cx: &mut TestAppContext) {
    let mut daemon = FakeDaemon::seeded();
    let rate = Edit::SetMouse {
        profile: id("shooter"),
        mouse: "g502-lightspeed".into(),
        settings: vec![crate::protocol::MouseSetting::ReportRate(Some(500))],
    };
    daemon.handle(Request::Edit(rate));
    let mut w = open_on(daemon, View::Profiles, cx);
    w.ask_to_save(cx);
    assert!(w.shows_in("save-diff", ("diff-row", 0usize), cx));
    assert!(!w.shows_in("save-diff", "diff-matches", cx));
}

#[gpui_kit::test]
fn the_save_dialog_says_when_nothing_differs(cx: &mut TestAppContext) {
    let mut w = open(View::Profiles, cx);
    w.ask_to_save(cx);
    assert!(w.shows_in("save-diff", "diff-matches", cx));
    assert!(!w.shows_in("save-diff", ("diff-row", 0usize), cx));
}

/// With no slot yet there is nothing on the mouse to compare with.
#[gpui_kit::test]
fn a_profile_with_no_slot_has_no_diff_in_the_save_dialog(cx: &mut TestAppContext) {
    let mut w = host_mode(cx);
    w.ask_to_save(cx);
    assert!(!w.shows("save-diff", cx));
}

/// A save to another slot overwrites that slot, which the diff of this one doesn't describe.
#[gpui_kit::test]
fn another_slot_is_not_compared(cx: &mut TestAppContext) {
    let mut w = open(View::Profiles, cx);
    w.ask_to_save(cx);
    w.click("save-slot", cx);
    w.press("down", cx);
    w.press("down", cx);
    w.press("enter", cx);
    assert!(
        !w.shows("save-diff", cx),
        "slot 2's diff says nothing of slot 4"
    );
    assert!(w.shows("save-moved", cx));
}

#[gpui_kit::test]
fn default_saves_to_slot_1_without_a_choice(cx: &mut TestAppContext) {
    let mut w = open(View::Profiles, cx);
    w.click("profile-default", cx);
    w.ask_to_save(cx);
    let selects = cx
        .update_window(w.handle, |_, window, cx| {
            window.render_frame(cx);
            let inside = window.within("save-slot").elements();
            (inside.iter())
                .filter(|e| e.role() == Some(Role::ComboBox))
                .count()
        })
        .unwrap();
    assert_eq!(selects, 0);
    w.click("dialog-confirm", cx);
    assert_eq!(w.sent(), [save("default")]);
}

/// The costliest bug: a second flash write from one confirm.
#[gpui_kit::test]
fn save_confirm_sends_one_save(cx: &mut TestAppContext) {
    for by_key in [false, true] {
        let mut w = open(View::Profiles, cx);
        w.ask_to_save(cx);
        // Enter alone doesn't confirm a dialog just opened.
        w.press("enter", cx);
        assert_eq!(w.sent(), []);

        match by_key {
            true => w.enter_on_confirm(cx),
            false => w.double_click("dialog-confirm", cx),
        }
        let mut held = w.take();
        assert_eq!(held.len(), 1, "by key: {by_key}: {held:?}");
        assert_eq!(held[0].request, save("shooter"));
        // The reply is held: click again and press Enter.
        w.click("dialog-confirm", cx);
        w.enter_nothing(cx);
        w.double_click("dialog-confirm", cx);
        assert_eq!(w.sent(), [], "by key: {by_key}");
        assert!(!w.enabled("dialog-confirm", cx));

        w.answer(held.remove(0), cx);
        assert!(!w.shows("dialog-confirm", cx), "a clean save closes");
        assert_eq!(w.sent(), []);
        // The next save is a new confirm.
        w.ask_to_save(cx);
        assert!(w.enabled("dialog-confirm", cx));
        cx.update(|cx| cx.refresh_windows());
    }
}

#[gpui_kit::test]
fn save_sets_the_slot_first(cx: &mut TestAppContext) {
    let mut w = host_mode(cx);
    w.ask_to_save(cx);
    w.click("dialog-confirm", cx);
    let mut held = w.take();
    let requests: Vec<_> = held.iter().map(|e| e.request.clone()).collect();
    // Slot 2 is the first free one. Sent is not set: nothing more until the reply.
    assert_eq!(requests, [slot_change(2)]);
    w.double_click("dialog-confirm", cx);
    w.press("enter", cx);
    // Another request's reply is not this one's.
    w.reply(held[0].id + 100, Ok(Reply::Done), cx);
    assert_eq!(w.sent(), []);

    w.answer(held.remove(0), cx);
    let mut held = w.take();
    let requests: Vec<_> = held.iter().map(|e| e.request.clone()).collect();
    assert_eq!(requests, [save("shooter")]);
    w.answer(held.remove(0), cx);
    assert!(!w.shows("dialog-confirm", cx));
    assert_eq!(w.sent(), []);
}

#[gpui_kit::test]
fn a_refused_slot_saves_nothing(cx: &mut TestAppContext) {
    let mut w = host_mode(cx);
    w.ask_to_save(cx);
    w.click("dialog-confirm", cx);
    let held = w.take();
    w.fail(&held[0], "shooter.toml has errors", cx);
    assert_eq!(w.sent(), []);
    // The error stays in the dialog, with only Close: no second try from the same confirm.
    assert!(w.labelled(
        "The slot wasn't set, so nothing was written: shooter.toml has errors",
        cx
    ));
    assert!(!w.shows("dialog-cancel", cx));
    w.click("dialog-confirm", cx);
    assert!(!w.shows("dialog-confirm", cx));
    assert_eq!(w.sent(), []);
}

/// What a save says besides "done" stays in the dialog, with only Close.
#[gpui_kit::test]
fn a_save_shows_its_warnings_or_error(cx: &mut TestAppContext) {
    let warned = Reply::Saved(SaveReply {
        sectors: vec![2],
        backups: Vec::new(),
        warnings: vec!["G9: macros don't fit".into()],
    });
    let refused = RequestError {
        message: "the mouse didn't answer".into(),
        code: Some(-32005),
    };
    for (result, shown) in [
        (Ok(warned), "G9: macros don't fit"),
        (Err(refused), "the mouse didn't answer"),
    ] {
        let mut w = open(View::Profiles, cx);
        w.ask_to_save(cx);
        w.enter_on_confirm(cx);
        let held = w.take();
        assert_eq!(held.len(), 1);
        w.reply(held[0].id, result, cx);
        assert!(w.labelled(shown, cx), "{shown}");
        assert!(!w.shows("dialog-cancel", cx));
        assert!(!w.find("dialog-confirm", cx).unwrap().1, "focus left it");
        w.press("enter", cx);
        w.click("dialog-confirm", cx);
        assert!(!w.shows("dialog-confirm", cx));
        assert_eq!(w.sent(), []);
        cx.update(|cx| cx.refresh_windows());
    }
}

/// A lost connection mid-write: not "couldn't save", and Save comes back.
#[gpui_kit::test]
fn an_unanswered_save_says_it_may_have_happened(cx: &mut TestAppContext) {
    let mut w = open(View::Profiles, cx);
    w.ask_to_save(cx);
    w.click("dialog-confirm", cx);
    let held = w.take();
    let lost = RequestError {
        message: "Lost".into(),
        code: None,
    };
    w.reply(held[0].id, Err(lost), cx);
    assert!(w.labelled(
        "Lost. The write may have happened: check the slot before saving again.",
        cx
    ));
    w.click("dialog-confirm", cx);
    assert_eq!(w.sent(), []);
    w.ask_to_save(cx);
    assert!(w.enabled("dialog-confirm", cx));
}

/// Cancel, Escape, a click outside, or the page being left: the late reply sends and reopens
/// nothing, whether it was the slot's or the save's.
#[gpui_kit::test]
fn a_pending_save_that_is_left_sends_nothing_again(cx: &mut TestAppContext) {
    for way in ["cancel", "escape", "outside", "left"] {
        for slot_pending in [true, false] {
            let mut w = match slot_pending {
                true => host_mode(cx),
                false => open(View::Profiles, cx),
            };
            w.ask_to_save(cx);
            w.click("dialog-confirm", cx);
            let mut held = w.take();
            assert_eq!(held.len(), 1);
            match way {
                "cancel" => w.click("dialog-cancel", cx),
                "escape" => w.press("escape", cx),
                // Under the title bar, left of the dialog.
                "outside" => {
                    cx.update_window(w.handle, |_, window, cx| {
                        window.render_frame(cx);
                        let position = gpui_kit::point(px(20.), px(300.));
                        window.pointer_move(position, None, cx);
                        let down = MouseDownEvent {
                            position,
                            click_count: 1,
                            ..Default::default()
                        };
                        window.dispatch_event(down.to_platform_input(), cx);
                        let up = MouseUpEvent {
                            position,
                            click_count: 1,
                            ..Default::default()
                        };
                        window.dispatch_event(up.to_platform_input(), cx);
                    })
                    .unwrap();
                    settle(cx);
                }
                _ => {
                    cx.update_window(w.handle, |_, window, cx| {
                        crate::widgets::close_dialogs(window, cx);
                    })
                    .unwrap();
                    settle(cx);
                }
            }
            let what = format!("{way}, slot pending: {slot_pending}");
            assert!(!w.shows("dialog-confirm", cx), "{what}");

            // The save is still out: a new dialog can't start another.
            if !slot_pending {
                w.ask_to_save(cx);
                assert!(!w.enabled("dialog-confirm", cx), "{what}");
                w.click("dialog-confirm", cx);
                w.enter_nothing(cx);
                assert_eq!(w.sent(), [], "{what}");
                w.press("escape", cx);
            }
            w.answer(held.remove(0), cx);
            assert_eq!(w.sent(), [], "{what}");
            assert!(!w.shows("dialog-confirm", cx), "{what}");
            // And the window can save again.
            w.ask_to_save(cx);
            assert!(w.enabled("dialog-confirm", cx), "{what}");
            cx.update(|cx| cx.refresh_windows());
        }
    }
}

/// G HUB, a sleeping mouse or a broken file may arrive while the dialog is up.
#[gpui_kit::test]
fn a_save_waits_while_the_mouse_cannot_take_it(cx: &mut TestAppContext) {
    let mut w = open(View::Profiles, cx);
    w.ask_to_save(cx);
    w.report(Update::Ghub(GhubState::Running), cx);
    assert!(!w.enabled("dialog-confirm", cx));
    w.click("dialog-confirm", cx);
    assert_eq!(w.sent(), []);
    w.report(Update::Ghub(GhubState::NotRunning), cx);
    assert!(w.enabled("dialog-confirm", cx));
    let mut config = w.daemon.config.clone();
    config.files.push(ConfigFileStatus {
        path: format!(r"{}\profiles\shooter.toml", config.config_dir),
        diagnostics: Vec::new(),
        edits_refused: true,
        unsaved_changes: false,
    });
    w.report(Update::Config(config), cx);
    assert!(!w.enabled("dialog-confirm", cx));
    w.click("dialog-confirm", cx);
    assert_eq!(w.sent(), []);

    // And between the slot and the save.
    cx.update(|cx| cx.refresh_windows());
    let mut w = host_mode(cx);
    w.ask_to_save(cx);
    w.click("dialog-confirm", cx);
    let mut held = w.take();
    w.report(Update::Ghub(GhubState::Running), cx);
    // The slot's reply, without the daemon's own refusals.
    w.reply(held.remove(0).id, Ok(Reply::Done), cx);
    assert_eq!(w.sent(), []);
    assert!(
        !w.shows("dialog-cancel", cx),
        "it says why, with only Close"
    );
}

/// A value still being typed goes out before the dialog can save.
#[gpui_kit::test]
fn a_typed_value_goes_before_the_save(cx: &mut TestAppContext) {
    let mut w = open(View::Dpi, cx);
    w.click(("dpi-input", 1usize), cx);
    type_over(w.handle, "900", cx);
    assert_eq!(w.sent(), []);
    w.click("save-to-mouse", cx);
    assert!(matches!(w.sent()[..], [Request::Edit(_)]));
}

#[gpui_kit::test]
fn already_linked_apps_cannot_be_added(cx: &mut TestAppContext) {
    // One app in focus (the seed's), one while running.
    let mut daemon = FakeDaemon::seeded();
    let shooter = daemon.profiles.get_mut(&id("shooter")).unwrap();
    shooter
        .running_apps
        .push(r"C:\Program Files\ExampleChat\EXAMPLECHAT.exe".into());
    let mut w = open_on(daemon, View::Profiles, cx);
    w.click("add-app", cx);
    let mut held = w.take();
    assert_eq!(held.len(), 1);
    assert_eq!(held[0].request, Request::RunningApps);
    w.answer(held.remove(0), cx);
    for (row, there) in [(0, false), (1, true), (2, true), (3, false)] {
        assert_eq!(w.shows(("app-there", row as usize), cx), there, "{row}");
    }
    for row in [1usize, 2] {
        w.click(("app", row), cx);
        assert!(!w.enabled("dialog-confirm", cx), "{row}");
        w.press("enter", cx);
        w.click("dialog-confirm", cx);
    }
    assert_eq!(w.sent(), []);
    // Picked in the file dialog it is no more addable.
    w.click("browse-app", cx);
    cx.simulate_path_prompt_response(|_| Some(vec![SHOOTER_EXE.into()]));
    settle(cx);
    assert!(!w.enabled("dialog-confirm", cx));
    assert!(w.shows(("app-there", 0usize), cx));

    w.click(("app", 1usize), cx);
    w.click("dialog-confirm", cx);
    let link = Request::Edit(Edit::LinkApp {
        profile: id("shooter"),
        app: BROWSER_EXE.into(),
        when: LinkWhen::Focus,
    });
    assert_eq!(w.sent(), [link]);

    // Settings' list holds file names.
    cx.update(|cx| cx.refresh_windows());
    let mut daemon = FakeDaemon::seeded();
    daemon.settings.daemon.never_switch_apps = vec!["examplechat.exe".into()];
    let mut w = open_on(daemon, View::Settings, cx);
    w.take();
    w.click("add-app", cx);
    let mut held = w.take();
    w.answer(held.remove(0), cx);
    assert!(!w.shows("browse-folder", cx));
    w.click(("app", 2usize), cx);
    assert!(!w.enabled("dialog-confirm", cx));
    w.click("dialog-confirm", cx);
    assert_eq!(w.sent(), []);
    w.click(("app", 0usize), cx);
    w.click("dialog-confirm", cx);
    let sent = w.sent();
    let [Request::Edit(Edit::SetSettings { settings, .. })] = &sent[..] else {
        panic!("{sent:?}");
    };
    assert_eq!(
        settings.daemon.never_switch_apps,
        ["examplechat.exe", "ExampleBrowser.exe"]
    );
}

#[gpui_kit::test]
fn a_browsed_pick_is_checked_then_added(cx: &mut TestAppContext) {
    let mut w = open(View::Profiles, cx);
    w.click("add-app", cx);
    w.take();
    w.click("browse-app", cx);
    assert!(cx.did_prompt_for_paths());
    cx.simulate_path_prompt_response(|options| {
        assert!(options.files && !options.directories);
        Some(vec![r"D:\Games\readme.txt".into()])
    });
    settle(cx);
    assert!(w.shows("app-refused", cx));
    assert!(!w.enabled("dialog-confirm", cx));

    w.click("browse-folder", cx);
    cx.simulate_path_prompt_response(|options| {
        assert!(options.directories && !options.files);
        Some(vec![env!("CARGO_MANIFEST_DIR").into()])
    });
    settle(cx);
    assert!(!w.shows("app-refused", cx));
    w.click("dialog-confirm", cx);
    let folder = picked(Path::new(env!("CARGO_MANIFEST_DIR")), true).unwrap();
    let link = Request::Edit(Edit::LinkApp {
        profile: id("shooter"),
        app: folder,
        when: LinkWhen::Focus,
    });
    assert_eq!(w.sent(), [link]);
}

#[gpui_kit::test]
fn delete_asks_and_leaves_a_broken_profile_alone(cx: &mut TestAppContext) {
    let mut w = open(View::Profiles, cx);
    w.click("profile-games", cx);
    w.click("profile-delete", cx);
    w.press("enter", cx);
    assert_eq!(w.sent(), [], "Enter needs the button");
    w.click("dialog-confirm", cx);
    let delete = Request::Edit(Edit::DeleteProfile {
        profile: id("games"),
    });
    assert_eq!(w.sent(), [delete]);

    // The file broke while the question was up.
    w.click("profile-delete", cx);
    let mut config = w.daemon.config.clone();
    config.files.push(ConfigFileStatus {
        path: format!(r"{}\profiles\games.toml", config.config_dir),
        diagnostics: Vec::new(),
        edits_refused: true,
        unsaved_changes: false,
    });
    w.report(Update::Config(config), cx);
    w.click("dialog-confirm", cx);
    assert_eq!(w.sent(), []);
    // And it can't be asked about at all.
    w.click("profile-delete", cx);
    w.click("save-to-mouse", cx);
    assert!(!w.shows("dialog-confirm", cx));
}

/// Each dialog, left by Cancel and by Escape, asks the daemon for nothing but its own lists.
#[gpui_kit::test]
fn cancel_sends_nothing(cx: &mut TestAppContext) {
    let query = |r: &Request| matches!(r, Request::RunningApps | Request::Backups);
    let cases: [(&str, View, ElementId); 7] = [
        ("new", View::Profiles, "new-profile".into()),
        ("add app", View::Profiles, "add-app".into()),
        ("never switch", View::Settings, "add-app".into()),
        ("delete", View::Profiles, "profile-delete".into()),
        ("save", View::Profiles, "save-to-mouse".into()),
        ("restore", View::Settings, ("restore", 1usize).into()),
        ("quit G HUB", View::Buttons, "quit-ghub".into()),
    ];
    for (name, view, opener) in cases {
        for cancel in ["button", "escape"] {
            let mut daemon = FakeDaemon::seeded();
            if name == "quit G HUB" {
                daemon.ghub = GhubState::Running;
            }
            let mut w = open_on(daemon, view, cx);
            // Settings asks for the backups as it opens.
            for envelope in w.take() {
                w.answer(envelope, cx);
            }
            w.click(opener.clone(), cx);
            assert!(w.shows("dialog-confirm", cx), "{name}");
            match cancel {
                "button" => w.click("dialog-cancel", cx),
                _ => w.press("escape", cx),
            }
            assert!(!w.shows("dialog-confirm", cx), "{name} by {cancel}");
            let changes: Vec<_> = w.sent().into_iter().filter(|r| !query(r)).collect();
            assert_eq!(changes, [], "{name} by {cancel}");
            cx.update(|cx| cx.refresh_windows());
        }
    }
}

const GAME_DIRS: [&str; 4] = [
    r"D:\Games\Steam\ExampleRacer\",
    r"D:\Games\Epic\StarFrontier\",
    r"D:\Games\GOG\ArenaTactics\",
    r"D:\Games\Xbox\KingdomBuilder\",
];

/// The scan dialog open on the Profiles page, its request still unanswered.
fn scanning(daemon: FakeDaemon, cx: &mut TestAppContext) -> (Window, Envelope) {
    let mut window = open_on(daemon, View::Profiles, cx);
    window.take();
    window.click("scan-games", cx);
    let mut asked = window.take();
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0].request, Request::ScanGames);
    (window, asked.remove(0))
}

fn scanned(daemon: FakeDaemon, cx: &mut TestAppContext) -> Window {
    let (mut window, asked) = scanning(daemon, cx);
    window.answer(asked, cx);
    window
}

/// The one change a confirm sends: the new profiles' ids, parents and apps.
fn created(window: &mut Window) -> Vec<(ProfileId, ProfileId, Vec<String>)> {
    let sent = window.sent();
    let [Request::Edit(Edit::CreateProfiles { profiles })] = &sent[..] else {
        panic!("one change: {sent:?}");
    };
    (profiles.iter())
        .map(|p| (p.id.clone(), p.parent.clone(), p.apps.clone()))
        .collect()
}

#[gpui_kit::test]
fn games_with_a_profile_are_ticked_and_disabled(cx: &mut TestAppContext) {
    let mut window = scanned(FakeDaemon::seeded(), cx);
    // ExampleShooter, the fourth, is Shooter's already.
    assert!(window.labelled("ExampleShooter, has a profile", cx));
    assert!(window.labelled("Create 4 profiles", cx));
    window.click(("game", 3usize), cx);
    assert!(window.labelled("Create 4 profiles", cx));
    window.click("dialog-confirm", cx);
    let apps: Vec<String> = created(&mut window).into_iter().flat_map(|p| p.2).collect();
    assert_eq!(apps, GAME_DIRS);
}

#[gpui_kit::test]
fn button_counts_the_new_ones(cx: &mut TestAppContext) {
    let mut window = scanned(FakeDaemon::seeded(), cx);
    window.click(("game", 2usize), cx);
    assert!(window.labelled("Create 3 profiles", cx));
    assert!(window.enabled("dialog-confirm", cx));
    for ix in [0usize, 1, 4] {
        window.click(("game", ix), cx);
    }
    assert!(window.labelled("Create 0 profiles", cx));
    assert!(!window.enabled("dialog-confirm", cx));
    window.enter_nothing(cx);
    assert_eq!(window.sent(), []);
}

#[gpui_kit::test]
fn creating_is_one_change(cx: &mut TestAppContext) {
    // The seed has Games.
    let mut window = scanned(FakeDaemon::seeded(), cx);
    window.click("dialog-confirm", cx);
    let made = created(&mut window);
    assert_eq!(made.len(), 4);
    assert!(made.iter().all(|p| p.1 == id("games")), "{made:?}");

    cx.update(|cx| cx.refresh_windows());
    let mut daemon = FakeDaemon::seeded();
    daemon.profiles.remove(&id("games"));
    for profile in daemon.profiles.values_mut() {
        profile.parent = None;
    }
    let mut window = scanned(daemon, cx);
    window.click("dialog-confirm", cx);
    let made = created(&mut window);
    assert_eq!(made[0], (id("games"), ProfileId::default_id(), Vec::new()));
    assert_eq!(made.len(), 5);
    assert!(made[1..].iter().all(|p| p.1 == id("games")), "{made:?}");
}

#[gpui_kit::test]
fn each_profile_links_its_install_folder(cx: &mut TestAppContext) {
    let mut window = scanned(FakeDaemon::seeded(), cx);
    window.click("dialog-confirm", cx);
    let apps: Vec<Vec<String>> = created(&mut window).into_iter().map(|p| p.2).collect();
    assert_eq!(apps, GAME_DIRS.map(|dir| vec![dir.to_owned()]));
}

#[gpui_kit::test]
fn cancel_ignores_a_late_reply(cx: &mut TestAppContext) {
    let (mut window, asked) = scanning(FakeDaemon::seeded(), cx);
    assert!(!window.shows("dialog-confirm", cx));
    window.click("dialog-cancel", cx);
    window.answer(asked, cx);
    assert!(!window.shows("dialog-confirm", cx));
    assert!(!window.shows("dialog-cancel", cx));
    assert_eq!(window.sent(), []);
}

#[gpui_kit::test]
fn a_save_that_fails_after_it_is_left_is_a_notice(cx: &mut TestAppContext) {
    let mut window = open(View::Profiles, cx);
    window.take();
    window.click("save-to-mouse", cx);
    window.click("dialog-confirm", cx);
    let asked = window.take().pop().expect("the save");
    window.click("dialog-cancel", cx);
    assert!(!window.shows("notice", cx));
    window.fail(&asked, "mouse didn't answer", cx);
    assert!(window.shows("notice", cx));
}

#[gpui_kit::test]
fn a_refused_request_nobody_waits_for_is_a_notice(cx: &mut TestAppContext) {
    let mut window = open(View::Profiles, cx);
    window.take();
    window.click("new-profile", cx);
    type_over(window.handle, "Arena", cx);
    window.click("dialog-confirm", cx);
    let asked = window.take().pop().expect("the create");
    window.fail(&asked, "no", cx);
    assert!(window.shows("notice", cx));
}
