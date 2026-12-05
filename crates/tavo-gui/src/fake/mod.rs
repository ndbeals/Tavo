//! An in-process stand-in for the daemon: a channel pair, no server. It opens no device, writes
//! no file and starts no process.

mod changes;
mod daemon;
mod gallery;
pub mod screens;
mod seed;

use gpui_kit::App;
use tokio::sync::mpsc::unbounded_channel;

pub use daemon::FakeDaemon;
pub use gallery::Gallery;

use crate::model::Opening;
use crate::protocol::{Envelope, Inbound};
use crate::session::Connection;

/// Starts a seeded fake daemon, set up for `screen` if that is a known screen id, and returns the
/// window's end of the connection and what the window opens on.
pub fn connect(screen: Option<&str>, cx: &App) -> (Connection, Opening) {
    let mut daemon = FakeDaemon::seeded();
    let opening = screen
        .and_then(screens::find)
        .map_or_else(Opening::default, |screen| (screen.setup)(&mut daemon));
    (serve(daemon, cx), opening)
}

/// Runs `daemon` behind the channel pair it returns the window's end of.
pub fn serve(mut daemon: FakeDaemon, cx: &App) -> Connection {
    let (outbound, mut requests) = unbounded_channel();
    let (replies, inbound) = unbounded_channel();
    // A send fails only once the window's end is gone, and then nobody needs it.
    for message in daemon.snapshot() {
        let _ = replies.send(message);
    }
    cx.background_executor()
        .spawn(async move {
            while let Some(Envelope { id, request }) = requests.recv().await {
                for mut message in daemon.handle(request) {
                    if let Inbound::Reply { id: reply_to, .. } = &mut message {
                        *reply_to = id;
                    }
                    let _ = replies.send(message);
                }
            }
        })
        .detach();
    Connection { outbound, inbound }
}
