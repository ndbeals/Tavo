//! The GPUI-side mirror of daemon state. It changes only when the connection says so: requests
//! are sent, never applied ahead of the daemon.

mod client;
#[cfg(any(test, not(feature = "fake")))]
#[cfg_attr(test, allow(dead_code))] // tests never open a real pipe, so nothing calls that part
pub mod ipc;
pub mod notices;

use tavo_core::PRODUCT_NAME;
use std::time::SystemTime;

use gpui_kit::{Context, EventEmitter, Task};

use client::Client;
pub use client::Connection;
use notices::{Notice, notices};
use tokio::sync::oneshot;

use crate::protocol::{
    DeviceState, GhubState, Inbound, LinkStatus, Profiles, Reply, Request, RequestError, Update,
};
use tavo_core::DeviceId;
use tavo_ipc::{ConfigStatus, HistoryStatus};

/// The daemon's state as last reported.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct State {
    pub devices: Vec<DeviceState>,
    pub ghub: GhubState,
    /// `None` until the first report.
    pub profiles: Option<Profiles>,
    /// `None` until the first report.
    pub config: Option<ConfigStatus>,
    pub history: HistoryStatus,
    /// Whether the daemon starts with Windows; `None` on an instance that can't change that.
    pub autostart: Option<bool>,
}

/// The buttons held down on a device changed. Not state: only the button tester wants them, and
/// each change with its time.
pub struct Pressed {
    pub id: DeviceId,
    pub pressed: Vec<u8>,
    pub at: SystemTime,
}

pub struct Session {
    link: LinkStatus,
    state: State,
    selected: Option<DeviceId>,
    /// A save to the mouse is under way. It outlives its dialog.
    saving: bool,
    client: Client,
    _pump: Task<()>,
}

impl EventEmitter<Notice> for Session {}
impl EventEmitter<Pressed> for Session {}

impl Session {
    pub fn new(connection: Connection, cx: &mut Context<Self>) -> Session {
        let Connection {
            outbound,
            mut inbound,
        } = connection;
        let pump = cx.spawn(async move |this, cx| {
            while let Some(message) = inbound.recv().await {
                if this
                    .update(cx, |session, cx| session.apply(message, cx))
                    .is_err()
                {
                    return;
                }
            }
            let _ = this.update(cx, |session, cx| session.closed(cx));
        });
        Session {
            link: LinkStatus::Connecting,
            state: State::default(),
            selected: None,
            saving: false,
            client: Client::new(outbound),
            _pump: pump,
        }
    }

    pub fn link(&self) -> &LinkStatus {
        &self.link
    }

    pub fn state(&self) -> &State {
        &self.state
    }

    /// The chosen device, or the first one while none is chosen or the chosen one is gone.
    pub fn selected_device(&self) -> Option<&DeviceState> {
        let devices = &self.state.devices;
        devices
            .iter()
            .find(|d| Some(&d.info.id) == self.selected.as_ref())
            .or_else(|| devices.first())
    }

    pub fn select_device(&mut self, id: DeviceId, cx: &mut Context<Self>) {
        self.selected = Some(id);
        cx.notify();
    }

    pub fn saving(&self) -> bool {
        self.saving
    }

    /// Takes the one flash write the window may have under way; `false` while another has it.
    /// Whoever got `true` gives it back with [`Session::release_save`], once its last reply is in.
    #[must_use]
    pub fn claim_save(&mut self, cx: &mut Context<Self>) -> bool {
        if self.saving {
            return false;
        }
        self.saving = true;
        cx.notify();
        true
    }

    pub fn release_save(&mut self, cx: &mut Context<Self>) {
        self.saving = false;
        cx.notify();
    }

    /// Sends `request` at once, even if the task is dropped, and resolves with the reply. A
    /// refused one is also a notice, whether or not anyone still waits for it. Losing the
    /// connection is one notice, however many were waiting.
    pub fn request(
        &mut self,
        request: Request,
        cx: &mut Context<Self>,
    ) -> Task<Result<Reply, RequestError>> {
        let what = match request {
            Request::SetAutostart(_) => "Couldn't change Start with Windows: ",
            _ => "",
        };
        let reply = self.client.call(request, true);
        let (sender, receiver) = oneshot::channel();
        cx.spawn(async move |this, cx| {
            let result = reply.await;
            if let Err(error) = &result {
                let text = format!("{what}{}", error.message);
                // Fails only once the window is gone.
                let _ = this.update(cx, |this, cx| {
                    // A lost link was told as it was lost.
                    if this.link == LinkStatus::Connected {
                        cx.emit(Notice::WriteFailed(text));
                    }
                });
            }
            let _ = sender.send(result);
        })
        .detach();
        cx.spawn(async move |_, _| {
            // Unanswered only if the app is shutting down, with the task above gone.
            receiver.await.unwrap_or_else(|_| {
                Err(RequestError {
                    message: "The window is closing".into(),
                    code: None,
                })
            })
        })
    }

    /// [`Session::request`] for a caller that shows the failure itself.
    pub fn request_quiet(
        &mut self,
        request: Request,
        cx: &mut Context<Self>,
    ) -> Task<Result<Reply, RequestError>> {
        let reply = self.client.call(request, false);
        cx.spawn(async move |_, _| reply.await)
    }

    fn apply(&mut self, message: Inbound, cx: &mut Context<Self>) {
        match message {
            Inbound::Link(link) => self.relink(link, cx),
            Inbound::Reply { id, result } => return self.client.resolve(id, result),
            Inbound::Update(update) => match update {
                Update::Buttons { id, pressed, at } => {
                    return cx.emit(Pressed { id, pressed, at });
                }
                Update::WriteFailed(message) => return cx.emit(Notice::WriteFailed(message)),
                update => {
                    let before = self.state.clone();
                    self.mirror(update);
                    for notice in notices(&before, &self.state) {
                        cx.emit(notice);
                    }
                }
            },
        }
        cx.notify();
    }

    fn relink(&mut self, link: LinkStatus, cx: &mut Context<Self>) {
        let was = std::mem::replace(&mut self.link, link);
        if was == LinkStatus::Connected && self.link != was && self.client.waiting() {
            let text = format!("Lost connection to the {PRODUCT_NAME} daemon");
            cx.emit(Notice::WriteFailed(text));
        }
    }

    fn mirror(&mut self, update: Update) {
        match update {
            Update::Devices(devices) => self.state.devices = devices,
            Update::Ghub(ghub) => self.state.ghub = ghub,
            Update::Profiles(profiles) => self.state.profiles = Some(*profiles),
            Update::Config(config) => self.state.config = Some(config),
            Update::History(history) => self.state.history = history,
            Update::Autostart(on) => self.state.autostart = on,
            // Events, not state.
            Update::Buttons { .. } | Update::WriteFailed(_) => {}
        }
    }

    /// The connection's other end is gone.
    fn closed(&mut self, cx: &mut Context<Self>) {
        let reason = format!("The connection to the {PRODUCT_NAME} daemon closed");
        // Before the close, which forgets who waited.
        self.relink(LinkStatus::Stopped { reason }, cx);
        self.client.close();
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::{AppContext as _, TestAppContext};
    use tokio::sync::mpsc::unbounded_channel;

    use super::*;
    use crate::model::{ActiveReason, ProfileId};

    fn id(s: &str) -> ProfileId {
        ProfileId::new(s).unwrap()
    }

    #[gpui_kit::test]
    fn session_mirrors_updates(cx: &mut TestAppContext) {
        let session = cx.update(|cx| {
            let (connection, _) = crate::fake::connect(None, cx);
            cx.new(|cx| Session::new(connection, cx))
        });
        cx.run_until_parked();
        session.read_with(cx, |session, _| {
            assert_eq!(session.link(), &LinkStatus::Connected);
            assert_eq!(session.state().devices.len(), 3);
            assert_eq!(
                session.selected_device().unwrap().info.name,
                "G502 LIGHTSPEED"
            );
        });

        let keyboard = session.read_with(cx, |s, _| s.state().devices[1].info.id.clone());
        session.update(cx, |s, cx| s.select_device(keyboard, cx));
        session.read_with(cx, |s, _| {
            assert_eq!(s.selected_device().unwrap().info.name, "G915 TKL");
        });

        // Nothing is written until the daemon says so.
        let reply = session.update(cx, |s, cx| s.request(Request::UseProfile(id("racing")), cx));
        let active = |cx: &mut TestAppContext| {
            session.read_with(cx, |s, _| {
                s.state().profiles.as_ref().unwrap().active.clone()
            })
        };
        assert_eq!(active(cx).id, id("shooter"));
        cx.run_until_parked();
        assert_eq!(active(cx).id, id("racing"));
        assert_eq!(active(cx).reason, ActiveReason::Manual);
        drop(reply);
    }

    #[gpui_kit::test]
    async fn reply_reaches_its_request(cx: &mut TestAppContext) {
        let (outbound, mut requests) = unbounded_channel();
        let (replies, inbound) = unbounded_channel();
        let session = cx.new(|cx| Session::new(Connection { outbound, inbound }, cx));
        let ask =
            |cx: &mut TestAppContext, request| session.update(cx, |s, cx| s.request(request, cx));
        let undo = ask(cx, Request::Undo);
        let redo = ask(cx, Request::Redo);
        let unanswered = ask(cx, Request::Rescan);

        let first = requests.try_recv().unwrap();
        let second = requests.try_recv().unwrap();
        assert_eq!(
            (first.request, second.request),
            (Request::Undo, Request::Redo)
        );
        // Out of order.
        for (id, step) in [(second.id, "redone"), (first.id, "undone")] {
            let result = Ok(Reply::Stepped(Some(step.into())));
            replies.send(Inbound::Reply { id, result }).unwrap();
        }
        assert_eq!(undo.await, Ok(Reply::Stepped(Some("undone".into()))));
        assert_eq!(redo.await, Ok(Reply::Stepped(Some("redone".into()))));

        // A closed connection fails what's waiting, and whatever is asked afterwards.
        drop(replies);
        assert!(unanswered.await.is_err());
        let late = ask(cx, Request::Rescan);
        assert!(late.await.is_err());
        session.read_with(cx, |s, _| {
            assert!(matches!(s.link(), LinkStatus::Stopped { .. }));
        });
    }

    #[gpui_kit::test]
    async fn no_connection_stays_connecting(cx: &mut TestAppContext) {
        let session = cx.new(|cx| Session::new(Connection::none(), cx));
        let reply = session.update(cx, |s, cx| s.request(Request::Rescan, cx));
        assert!(reply.await.is_err());
        cx.run_until_parked();
        session.read_with(cx, |s, _| assert_eq!(s.link(), &LinkStatus::Connecting));
    }
}
