//! What the pages' window tests share.

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    AnyWindowHandle, AppContext as _, Bounds, Pixels, Size, TestAppContext, WindowBounds,
    WindowOptions,
};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

use crate::fake::FakeDaemon;
use crate::model::Opening;
use crate::protocol::{Envelope, Inbound, Request};
use crate::session::{Connection, Session};
use crate::shell::Shell;

/// The window on the seeded daemon's state, with nothing answering: what it asks for, and
/// where a test may report more.
pub fn open(
    opening: Opening,
    cx: &mut TestAppContext,
) -> (
    AnyWindowHandle,
    UnboundedReceiver<Envelope>,
    UnboundedSender<Inbound>,
) {
    open_on(&FakeDaemon::seeded(), opening, None, cx)
}

/// [`open`] on `daemon`'s state, in a window of `size` if given.
pub fn open_on(
    daemon: &FakeDaemon,
    opening: Opening,
    size: Option<Size<Pixels>>,
    cx: &mut TestAppContext,
) -> (
    AnyWindowHandle,
    UnboundedReceiver<Envelope>,
    UnboundedSender<Inbound>,
) {
    let (outbound, requests) = unbounded_channel();
    let (replies, inbound) = unbounded_channel();
    for message in daemon.snapshot() {
        replies.send(message).unwrap();
    }
    let window = cx.update(|cx| {
        gpui_kit::init(cx);
        crate::assets::load_fonts(cx);
        crate::theme::init(cx);
        crate::widgets::init(cx);
        crate::shell::bind_keys(cx);
        let session = cx.new(|cx| Session::new(Connection { outbound, inbound }, cx));
        let options = WindowOptions {
            window_bounds: size.map(|size| {
                WindowBounds::Windowed(Bounds {
                    origin: Default::default(),
                    size,
                })
            }),
            ..Default::default()
        };
        gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| Shell::open(opening, session, window, cx))
        })
    });
    let window = cx
        .foreground_executor()
        .block_test(window)
        .expect("open window")
        .0;
    // Focus listeners only run in the active window.
    cx.update_window(window, |_, window, _| window.activate_window())
        .unwrap();
    cx.run_until_parked();
    // A dropped sender would read as a stopped daemon, so the caller keeps it.
    (window, requests, replies)
}

pub fn click(window: AnyWindowHandle, id: &'static str, cx: &mut TestAppContext) {
    cx.update_window(window, |_, window, cx| window.click(id, cx))
        .unwrap();
    cx.run_until_parked();
}

pub fn press(window: AnyWindowHandle, key: &str, cx: &mut TestAppContext) {
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.press(key, cx);
    })
    .unwrap();
    cx.run_until_parked();
}

/// Tabs out, and draws: focus listeners run with the next frame.
pub fn leave_field(window: AnyWindowHandle, cx: &mut TestAppContext) {
    press(window, "tab", cx);
    cx.update_window(window, |_, window, cx| window.render_frame(cx))
        .unwrap();
    cx.run_until_parked();
}

pub fn type_over(window: AnyWindowHandle, text: &str, cx: &mut TestAppContext) {
    press(window, "ctrl-a", cx);
    cx.update_window(window, |_, window, cx| window.input(text, cx))
        .unwrap();
    cx.run_until_parked();
}

/// Says the first `n` requests are done: until then a page keeps what it sent.
pub fn answer_all(daemon: &UnboundedSender<Inbound>, n: u64, cx: &mut TestAppContext) {
    for id in 1..=n {
        let result = Ok(crate::protocol::Reply::Done);
        daemon.send(Inbound::Reply { id, result }).unwrap();
    }
    cx.run_until_parked();
}

pub fn sent(requests: &mut UnboundedReceiver<Envelope>) -> Vec<Request> {
    std::iter::from_fn(|| requests.try_recv().ok())
        .map(|envelope| envelope.request)
        .collect()
}
