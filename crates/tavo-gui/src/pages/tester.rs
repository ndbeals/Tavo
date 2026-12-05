//! The button tester: the drawing lights what is held, beside a log of the presses.

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use tavo_ipc::ErrorCode;

use super::buttons::STACK_BELOW;
use super::buttons_vm::callouts;
use super::header::page_header;
use super::profiles::section_label;
use super::tester_vm::{PressLog, clock};
use crate::assets::MONO_FONT;
use crate::diagram::Diagram;
use crate::model::{DeviceId, model_key, name_of};
use crate::protocol::{DeviceKind, LinkStatus, Presence, Request, RequestError};
use crate::session::{Pressed, Session};
use crate::theme::ActivePalette as _;
use crate::widgets::{Button, Icon, IconName};

/// "Done" was clicked, or the tested device is no longer the one shown.
pub struct Done;

pub struct TesterPage {
    session: Entity<Session>,
    /// The page is the one shown.
    open: bool,
    /// The device testing was asked for.
    testing: Option<DeviceId>,
    log: PressLog,
    /// Why the daemon wouldn't start testing.
    refused: Option<SharedString>,
    _subscriptions: [Subscription; 2],
}

impl EventEmitter<Done> for TesterPage {}

fn refusal(error: RequestError) -> SharedString {
    match error.code == Some(ErrorCode::NotAvailable as i32) {
        true => "This needs a newer tavod.".into(),
        false => error.message.into(),
    }
}

/// "G4".
fn key(button: u8) -> String {
    format!("G{button}")
}

impl TesterPage {
    pub fn new(session: Entity<Session>, cx: &mut Context<Self>) -> Self {
        let subscriptions = [
            cx.observe(&session, |this, _, cx| {
                this.sync(cx);
                cx.notify();
            }),
            cx.subscribe(&session, |this, _, event: &Pressed, cx| {
                if this.testing.as_ref() == Some(&event.id) {
                    this.log.observe(&event.pressed, event.at);
                    cx.notify();
                }
            }),
        ];
        TesterPage {
            session,
            open: false,
            testing: None,
            log: PressLog::default(),
            refused: None,
            _subscriptions: subscriptions,
        }
    }

    /// The shell calls this as the page is shown.
    pub fn enter(&mut self, cx: &mut Context<Self>) {
        if !self.open {
            self.open = true;
            self.log = PressLog::default();
            self.refused = None;
            self.sync(cx);
        }
    }

    /// Turns testing off. The shell calls this as the page is left and as the window closes.
    pub fn leave(&mut self, cx: &mut Context<Self>) {
        self.open = false;
        if let Some(id) = self.testing.take() {
            // Off even after a refusal: a lost reply could still have turned it on.
            let request = Request::ButtonTest { id, on: false };
            // Quiet: leaving the page asked for it, not the user.
            self.session
                .update(cx, |session, cx| session.request_quiet(request, cx))
                .detach();
        }
    }

    /// Asks for testing once the mouse can be reached; leaves if another device is picked.
    fn sync(&mut self, cx: &mut Context<Self>) {
        if !self.open {
            return;
        }
        let session = self.session.read(cx);
        let connected = *session.link() == LinkStatus::Connected;
        let Some(device) = session.selected_device() else {
            return;
        };
        let (id, mouse) = (device.info.id.clone(), device.kind == DeviceKind::Mouse);
        // The daemon ends a test when it stops or the mouse's link drops: asked again once back.
        if !connected || device.presence != Presence::Connected {
            self.testing = None;
            return;
        }
        match &self.testing {
            Some(tested) if *tested != id => cx.emit(Done),
            None if mouse => {
                self.refused = None;
                self.start(id, cx)
            }
            _ => {}
        }
    }

    fn start(&mut self, id: DeviceId, cx: &mut Context<Self>) {
        // Set before the request, so no press can arrive ahead of it.
        self.testing = Some(id.clone());
        let request = Request::ButtonTest { id, on: true };
        // The page says why if it is refused.
        let reply = self
            .session
            .update(cx, |session, cx| session.request_quiet(request, cx));
        cx.spawn(async move |this, cx| {
            if let Err(error) = reply.await {
                // The window is closing if the page is gone.
                let _ = this.update(cx, |this, cx| {
                    this.refused = Some(refusal(error));
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// LAST PRESSES, "Held now" and the hint: beside the drawing, or under it in two columns.
    fn panel(&self, stacked: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette().clone();
        let clear =
            Button::new("clear", "Clear")
                .ghost()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.log.clear();
                    cx.notify();
                }));
        let heading = div()
            .flex()
            .flex_none()
            .items_center()
            .justify_between()
            .child(section_label("LAST PRESSES", cx))
            .child(clear);

        let entries = self.log.entries();
        let rows = entries.iter().enumerate().map(|(ix, press)| {
            let state = if press.down { "down" } else { "up" };
            let (button, at) = (key(press.button), clock(press.at));
            let color = if self.log.holds(ix) { p.accent } else { p.text };
            div()
                .id(("press", ix))
                .test_support()
                .aria_label(format!("{button} {state} {at}"))
                .flex()
                .flex_none()
                .items_center()
                .gap(px(8.))
                .h(px(28.))
                .px(px(8.))
                .when(ix == 0, |row| row.bg(p.selected).rounded_t(px(5.)))
                .when(ix > 0, |row| row.border_t_1().border_color(p.border))
                .child(div().w(px(28.)).text_color(color).child(button))
                .child(div().flex_1().child(state))
                .child(div().text_color(p.muted_text).child(at))
        });
        // As high as its rows, scrolling once they don't fit.
        let list = (!entries.is_empty()).then(|| {
            div()
                .id("presses")
                .flex()
                .flex_col()
                .min_h_0()
                .overflow_y_scroll()
                .border_1()
                .border_color(p.border)
                .rounded(px(6.))
                .font_family(MONO_FONT)
                .text_size(px(12.))
                .line_height(px(16.))
                .children(rows)
        });

        let held: Vec<String> = self.log.held().iter().map(|&b| key(b)).collect();
        let words = match held.is_empty() {
            true => "none".into(),
            false => held.join(", "),
        };
        // Only the names are in mono and accent; the commas are plain.
        let names = held.iter().enumerate().map(|(ix, name)| {
            let comma = (ix + 1 < held.len()).then_some(",");
            let name = div()
                .font_family(MONO_FONT)
                .text_color(p.accent)
                .child(name.clone());
            div().flex().child(name).children(comma)
        });
        let held_now = div()
            .id("held")
            .test_support()
            .aria_label(format!("Held now: {words}"))
            .flex()
            .flex_none()
            .flex_wrap()
            .gap(px(4.))
            .text_size(px(12.))
            .line_height(px(18.))
            .text_color(p.muted_text)
            .child("Held now:")
            .children(held.is_empty().then_some("none"))
            .children(names);

        let (id, icon, color, text) = match &self.refused {
            Some(why) => (
                "tester-refused",
                IconName::TriangleAlert,
                p.yellow,
                why.clone(),
            ),
            None => (
                "tester-hint",
                IconName::Info,
                p.cyan,
                "Press any button. Only left click reaches apps while testing.".into(),
            ),
        };
        let hint = div()
            .id(id)
            .test_support()
            .aria_label(text.clone())
            .mt_auto()
            .flex()
            .flex_none()
            .items_start()
            .gap(px(6.))
            .text_size(px(12.))
            .line_height(px(16.))
            .text_color(color)
            .child(Icon::new(icon).size(px(15.)).color(color))
            .child(div().flex_1().min_w_0().child(text));

        let log = div()
            .flex()
            .flex_col()
            .min_h_0()
            .gap(px(8.))
            .child(heading)
            .children(list);
        let panel = div().flex().flex_none().p(px(16.)).border_color(p.border);
        match stacked {
            false => panel
                .flex_col()
                .gap(px(8.))
                .w(px(320.))
                .border_l_1()
                .child(log)
                .child(held_now)
                .child(hint),
            // Room for the heading and four presses; the log scrolls past that.
            true => panel
                .h(px(180.))
                .gap(px(24.))
                .border_t_1()
                .child(log.flex_none().w(px(288.)))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .gap(px(8.))
                        .child(held_now)
                        .child(hint),
                ),
        }
    }
}

impl Render for TesterPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let session = self.session.read(cx);
        let profiles = session.state().profiles.as_ref();
        let line = profiles
            .map(|profiles| format!("Buttons, {}", name_of(&profiles.list, &profiles.active.id)));
        let drawing = session.selected_device().zip(profiles);
        let drawing = drawing.and_then(|(device, profiles)| {
            let detail = profiles.details.get(&profiles.active.id)?;
            Some(Diagram {
                callouts: callouts(detail, &model_key(&device.info.name), false),
                pressed: self.log.held().to_vec(),
                ..Default::default()
            })
        });
        // A callout does nothing here: the buttons themselves are what is tried.
        let drawing = drawing.map(|drawing| {
            let element = drawing.element(|_, _, _| {});
            div().flex_1().min_w_0().min_h_0().p(px(8.)).child(element)
        });
        let done = Button::new("done", "Done")
            .primary()
            .on_click(cx.listener(|_, _, _, cx| cx.emit(Done)));
        let header = page_header("Test buttons", line, vec![done.into_any_element()], cx);
        let stacked = window.viewport_size().width < px(STACK_BELOW);
        let panel = self.panel(stacked, cx);
        div().size_full().flex().flex_col().child(header).child(
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .when(stacked, |body| body.flex_col())
                .children(drawing)
                .child(panel),
        )
    }
}

#[cfg(test)]
mod tests {
    use std::time::SystemTime;

    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        AnyWindowHandle, AppContext as _, ElementId, TestAppContext, VisualTestContext,
    };
    use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};

    // Not `super::*`: the module's `gpui_kit::*` would shadow `#[test]`.
    use crate::fake::{FakeDaemon, screens};
    use crate::model::{DeviceId, Opening};
    use crate::pages::testing::{self, press};
    use crate::protocol::{Envelope, Inbound, Presence, Request, RequestError, Update};
    use tavo_ipc::ErrorCode;

    type Requests = UnboundedReceiver<Envelope>;

    fn device(ix: usize) -> DeviceId {
        FakeDaemon::seeded().devices[ix].info.id.clone()
    }

    fn testing_is(on: bool) -> Request {
        Request::ButtonTest { id: device(0), on }
    }

    /// What was asked about testing; Settings asks other things too.
    fn asked(requests: &mut Requests) -> Vec<Request> {
        let all = testing::sent(requests).into_iter();
        all.filter(|r| matches!(r, Request::ButtonTest { .. }))
            .collect()
    }

    fn click(window: AnyWindowHandle, id: impl Into<ElementId>, cx: &mut TestAppContext) {
        let id = id.into();
        cx.update_window(window, |_, window, cx| window.click(id, cx))
            .unwrap();
        cx.run_until_parked();
    }

    /// The accessible name of an element, if shown.
    fn label(
        window: AnyWindowHandle,
        id: impl Into<ElementId>,
        cx: &mut TestAppContext,
    ) -> Option<String> {
        let id = id.into();
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            let found = window.try_find(id)?;
            Some(found.label().unwrap_or_default().to_owned())
        })
        .unwrap()
    }

    fn report(
        replies: &UnboundedSender<Inbound>,
        ix: usize,
        pressed: &[u8],
        cx: &mut TestAppContext,
    ) {
        let update = Update::Buttons {
            id: device(ix),
            pressed: pressed.to_vec(),
            at: SystemTime::now(),
        };
        replies.send(Inbound::Update(update)).unwrap();
        cx.run_until_parked();
    }

    #[gpui_kit::test]
    fn leaving_the_page_turns_testing_off(cx: &mut TestAppContext) {
        let (window, mut requests, _daemon) = testing::open(Opening::default(), cx);
        cx.update(crate::shell::bind_keys);
        for exit in [
            "done",
            "nav-Buttons",
            "nav-Lighting",
            "nav-Profiles",
            "settings",
            "ctrl-,",
            "another device",
        ] {
            click(window, "nav-Buttons", cx);
            click(window, "test-buttons", cx);
            assert_eq!(asked(&mut requests), [testing_is(true)], "{exit}");
            match exit {
                "ctrl-," => press(window, exit, cx),
                "another device" => click(window, ("rail", 1usize), cx),
                _ => click(window, exit, cx),
            }
            assert_eq!(asked(&mut requests), [testing_is(false)], "{exit}");
            assert!(label(window, "page-Tester", cx).is_none(), "{exit}");
        }
        // A keyboard has no pages, so nothing to test from.
        assert!(label(window, "test-buttons", cx).is_none());

        click(window, ("rail", 0usize), cx);
        click(window, "test-buttons", cx);
        assert_eq!(asked(&mut requests), [testing_is(true)]);
        let mut closing = VisualTestContext::from_window(window, cx);
        assert!(closing.simulate_close(), "the window still closes");
        cx.run_until_parked();
        assert_eq!(asked(&mut requests), [testing_is(false)], "window close");
    }

    #[gpui_kit::test]
    fn refusal_is_shown(cx: &mut TestAppContext) {
        let (window, mut requests, replies) = testing::open(Opening::default(), cx);
        for (code, message, shown) in [
            (
                ErrorCode::NotAvailable,
                "not available yet",
                "This needs a newer tavod.",
            ),
            (
                ErrorCode::GhubRunning,
                "G HUB is running",
                "G HUB is running",
            ),
        ] {
            click(window, "test-buttons", cx);
            let envelope = requests.try_recv().expect("testing asked for");
            let result = Err(RequestError {
                message: message.into(),
                code: Some(code as i32),
            });
            let id = envelope.id;
            replies.send(Inbound::Reply { id, result }).unwrap();
            cx.run_until_parked();
            assert_eq!(label(window, "tester-refused", cx).as_deref(), Some(shown));
            assert!(label(window, "tester-hint", cx).is_none());
            // Off all the same: a lost reply could still have turned it on.
            click(window, "done", cx);
            assert_eq!(asked(&mut requests), [testing_is(false)]);
        }
        click(window, "test-buttons", cx);
        assert!(label(window, "tester-refused", cx).is_none(), "asked again");
    }

    /// The daemon ends the test when the mouse's link drops.
    #[gpui_kit::test]
    fn a_woken_mouse_is_tested_again(cx: &mut TestAppContext) {
        let (window, mut requests, replies) = testing::open(Opening::default(), cx);
        click(window, "test-buttons", cx);
        assert_eq!(asked(&mut requests), [testing_is(true)]);
        let mut devices = FakeDaemon::seeded().devices;
        for presence in [Presence::Asleep, Presence::Connected] {
            devices[0].presence = presence;
            let update = Update::Devices(devices.clone());
            replies.send(Inbound::Update(update)).unwrap();
            cx.run_until_parked();
        }
        assert_eq!(asked(&mut requests), [testing_is(true)]);
    }

    /// The screen opens on the tester before the window has heard of any device.
    #[gpui_kit::test]
    fn the_tester_screen_holds_g4_and_g6(cx: &mut TestAppContext) {
        let screen = screens::find("19-tester").expect("screen");
        let mut daemon = FakeDaemon::seeded();
        let opening = (screen.setup)(&mut daemon);
        let (window, mut requests, replies) = testing::open_on(&daemon, opening, None, cx);
        let envelope = requests.try_recv().expect("testing asked for");
        assert_eq!(envelope.request, testing_is(true));
        for mut message in daemon.handle(envelope.request) {
            if let Inbound::Reply { id, .. } = &mut message {
                *id = envelope.id;
            }
            replies.send(message).unwrap();
        }
        cx.run_until_parked();
        let row = |ix: usize, cx: &mut TestAppContext| label(window, ("press", ix), cx);
        let held = |cx: &mut TestAppContext| label(window, "held", cx);
        let rows: Vec<_> = (0..4).filter_map(|ix| row(ix, cx)).collect();
        assert_eq!(
            rows,
            [
                "G6 down 14:02:11.204",
                "G6 up 14:02:10.861",
                "G6 down 14:02:10.517",
                "G4 down 14:02:09.930",
            ]
        );
        assert!(row(4, cx).is_none());
        assert_eq!(held(cx).as_deref(), Some("Held now: G4, G6"));

        // Another device's buttons are not this mouse's.
        report(&replies, 1, &[1], cx);
        assert!(row(4, cx).is_none());

        click(window, "clear", cx);
        assert!(row(0, cx).is_none());
        assert_eq!(held(cx).as_deref(), Some("Held now: G4, G6"));
        report(&replies, 0, &[], cx);
        assert_eq!(held(cx).as_deref(), Some("Held now: none"));
        assert!(row(1, cx).is_some());

        // Nothing is kept from one visit to the next.
        click(window, "done", cx);
        report(&replies, 0, &[5], cx);
        click(window, "test-buttons", cx);
        assert!(row(0, cx).is_none());
        assert_eq!(held(cx).as_deref(), Some("Held now: none"));
    }
}
