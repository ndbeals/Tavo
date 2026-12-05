//! The connector's loop on a made-up daemon: no pipe, no process.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;

use tavo_core::config::{ActiveProfile, ActiveReason, Resolved, Settings};
use tavo_ipc::ProfileSummary;
use tokio::time::sleep;

use super::*;

/// What the made-up daemon does and what it was asked.
#[derive(Default)]
struct Fake {
    /// What the next attempts find; once empty, no daemon.
    outcomes: RefCell<VecDeque<Result<(), LinkStatus>>>,
    /// Every attempt's `start`.
    attempts: RefCell<Vec<bool>>,
    /// Dropped to lose the link.
    events: RefCell<Option<UnboundedSender<Event>>>,
    up: Cell<bool>,
    saves: Cell<u32>,
}

impl Fake {
    fn lose(&self) {
        self.up.set(false);
        self.events.borrow_mut().take();
    }

    fn starts(&self) -> usize {
        self.attempts.borrow().iter().filter(|s| **s).count()
    }

    fn attempts(&self) -> usize {
        self.attempts.borrow().len()
    }
}

struct FakeConnector(Rc<Fake>);

struct FakeLink(Rc<Fake>, UnboundedReceiver<Event>);

impl Connector for FakeConnector {
    type Daemon = FakeLink;

    async fn connect(&mut self, start: bool) -> Result<FakeLink, LinkStatus> {
        self.0.attempts.borrow_mut().push(start);
        let none = Err(LinkStatus::Stopped {
            reason: "none".into(),
        });
        self.0.outcomes.borrow_mut().pop_front().unwrap_or(none)?;
        let (events, receiver) = unbounded_channel();
        *self.0.events.borrow_mut() = Some(events);
        self.0.up.set(true);
        Ok(FakeLink(self.0.clone(), receiver))
    }
}

fn id(s: &str) -> ProfileId {
    ProfileId::new(s).unwrap()
}

fn profile_reply(profile: ProfileId) -> ProfileReply {
    ProfileReply {
        resolved: Resolved {
            chain: vec![profile.clone()],
            profile,
            mice: BTreeMap::new(),
            macros: BTreeMap::new(),
            onboard: None,
            problems: Vec::new(),
        },
        routes: BTreeMap::new(),
        onboard: None,
    }
}

impl Daemon for FakeLink {
    async fn event(&mut self) -> Option<Event> {
        self.1.recv().await
    }

    async fn resubscribe(&mut self) -> bool {
        self.0.up.get()
    }

    fn connected(&self) -> bool {
        self.0.up.get()
    }

    async fn devices(&self) -> Result<DevicesReply, RequestError> {
        Ok(DevicesReply {
            ghub_running: false,
            devices: Vec::new(),
        })
    }

    async fn dpi(&self, _: DeviceId) -> Result<u16, RequestError> {
        Ok(800)
    }

    async fn profiles(&self) -> Result<ProfilesReply, RequestError> {
        Ok(ProfilesReply {
            profiles: vec![ProfileSummary {
                id: id("default"),
                name: "Default".into(),
                parent: None,
                apps: Vec::new(),
                running_apps: Vec::new(),
                auto_switch: true,
                onboard: None,
            }],
            active: ActiveProfile {
                id: id("default"),
                reason: ActiveReason::Default,
            },
            settings: Settings::default(),
            history: HistoryStatus::default(),
        })
    }

    async fn profile(&self, profile: ProfileId) -> Result<ProfileReply, RequestError> {
        Ok(profile_reply(profile))
    }

    async fn problems(&self) -> Result<ConfigStatus, RequestError> {
        Ok(ConfigStatus {
            config_dir: "nowhere".into(),
            problems: Vec::new(),
            files: Vec::new(),
        })
    }

    async fn use_profile(&self, _: ProfileId) -> Result<(), RequestError> {
        Ok(())
    }

    async fn edit(&self, _: Edit) -> Result<(), RequestError> {
        Ok(())
    }

    async fn undo(&self) -> Result<Option<String>, RequestError> {
        Ok(None)
    }

    async fn redo(&self) -> Result<Option<String>, RequestError> {
        Ok(None)
    }

    /// The link goes while the write is under way.
    async fn save(&self, _: ProfileId) -> Result<SaveReply, RequestError> {
        self.0.saves.set(self.0.saves.get() + 1);
        self.0.lose();
        Err(RequestError {
            message: LOST.into(),
            code: None,
        })
    }

    async fn shutdown(&self) -> Result<(), RequestError> {
        Ok(())
    }

    async fn backups(&self) -> Result<Vec<Backup>, RequestError> {
        Ok(Vec::new())
    }

    async fn restore(&self, _: String) -> Result<(), RequestError> {
        Ok(())
    }

    async fn reset_battery_history(&self, _: DeviceId) -> Result<(), RequestError> {
        Ok(())
    }

    async fn diagnostics(&self) -> Result<String, RequestError> {
        Ok(String::new())
    }
}

struct Window {
    fake: Rc<Fake>,
    requests: UnboundedSender<Envelope>,
    inbound: UnboundedReceiver<Inbound>,
    next: u64,
}

impl Window {
    fn ask(&mut self, request: Request) {
        self.next += 1;
        let id = self.next;
        self.requests.send(Envelope { id, request }).unwrap();
    }

    /// Everything said since the last time.
    fn heard(&mut self) -> Vec<Inbound> {
        std::iter::from_fn(|| self.inbound.try_recv().ok()).collect()
    }

    fn links(&mut self) -> Vec<LinkStatus> {
        let links = self.heard().into_iter().filter_map(|m| match m {
            Inbound::Link(link) => Some(link),
            _ => None,
        });
        links.collect()
    }
}

async fn tick(ms: u64) {
    sleep(Duration::from_millis(ms)).await;
}

/// Nothing registered, and nothing here may change that.
const NO_AUTOSTART: Autostart = Autostart {
    set: |_| panic!("changed autostart"),
    exists: || false,
};

/// Runs the loop beside `script`, whose attempts find `outcomes` in order.
async fn drive(outcomes: Vec<Result<(), LinkStatus>>, script: impl AsyncFnOnce(Window)) {
    drive_with(Some(NO_AUTOSTART), outcomes, script).await;
}

async fn drive_with(
    autostart: Option<Autostart>,
    outcomes: Vec<Result<(), LinkStatus>>,
    script: impl AsyncFnOnce(Window),
) {
    let fake = Rc::new(Fake {
        outcomes: RefCell::new(outcomes.into()),
        ..Fake::default()
    });
    let (requests, received) = unbounded_channel();
    let (out, inbound) = unbounded_channel();
    let window = Window {
        fake: fake.clone(),
        requests,
        inbound,
        next: 0,
    };
    let running = run(FakeConnector(fake), autostart, received, out, None);
    tokio::join!(running, script(window));
}

fn failed() -> LinkStatus {
    LinkStatus::Failed {
        error: "why".into(),
        log_dir: "logs".into(),
    }
}

#[tokio::test(start_paused = true)]
async fn never_starts_the_daemon_after_the_first_attempt() {
    drive(vec![Ok(())], async |window| {
        tick(100).await;
        window.fake.lose();
        tick(10_000).await;
        assert!(window.fake.attempts() > 5);
        assert_eq!(window.fake.starts(), 1);
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn start_button_starts_it_again() {
    drive(vec![Ok(())], async |mut window| {
        tick(100).await;
        window.fake.lose();
        tick(100).await;
        window.ask(Request::StartDaemon);
        tick(5_000).await;
        assert_eq!(window.fake.starts(), 2);
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn failure_reason_is_kept_across_retries() {
    drive(vec![Err(failed())], async |mut window| {
        tick(10_000).await;
        assert!(window.fake.attempts() > 5);
        assert_eq!(window.links(), [failed()]);
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn frequent_requests_do_not_postpone_reconnect() {
    drive(vec![Err(failed())], async |mut window| {
        for _ in 0..50 {
            tick(100).await;
            window.ask(Request::Undo);
        }
        assert!(window.fake.attempts() >= 4, "{}", window.fake.attempts());
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn incompatible_daemon_is_reported_not_retried_blindly() {
    let old = LinkStatus::Incompatible {
        daemon: "0.1.0".into(),
    };
    drive(vec![Err(old.clone()), Ok(())], async |mut window| {
        tick(10_000).await;
        assert_eq!(window.fake.attempts(), 1);
        assert_eq!(window.links(), [old]);
        // "Check again".
        window.ask(Request::Rescan);
        tick(100).await;
        assert_eq!(*window.fake.attempts.borrow(), [true, false]);
        assert_eq!(window.links(), [LinkStatus::Connected]);
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn unmapped_request_says_not_available() {
    drive(vec![Ok(())], async |mut window| {
        tick(100).await;
        window.heard();
        window.ask(Request::QuitGhub);
        tick(100).await;
        let error = RequestError {
            message: "Not available yet".into(),
            code: Some(ErrorCode::NotAvailable.code()),
        };
        let result = Err(error);
        assert_eq!(window.heard(), [Inbound::Reply { id: 1, result }]);
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn state_goes_before_the_reply() {
    drive(vec![Ok(())], async |mut window| {
        tick(100).await;
        window.heard();
        window.ask(Request::UseProfile(id("default")));
        tick(100).await;
        let heard = window.heard();
        assert!(matches!(
            heard[..],
            [
                Inbound::Update(Update::Profiles(_)),
                Inbound::Update(Update::History(_)),
                Inbound::Update(Update::Config(_)),
                Inbound::Reply { id: 1, .. }
            ]
        ));
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_save_lost_with_the_link_is_not_sent_again() {
    drive(vec![Ok(()), Ok(())], async |mut window| {
        tick(100).await;
        window.heard();
        window.ask(Request::SaveToMouse(id("default")));
        window.ask(Request::SaveToMouse(id("default")));
        tick(10_000).await;
        let heard = window.heard();
        let stopped = LinkStatus::Stopped {
            reason: STOPPED.into(),
        };
        assert_eq!(heard[0], Inbound::Link(stopped));
        // The first may have been written; the second never left.
        let codes = heard.iter().filter_map(|m| match m {
            Inbound::Reply { result, .. } => Some(result.clone().unwrap_err().code),
            _ => None,
        });
        let never = Some(ErrorCode::NotAvailable.code());
        assert_eq!(codes.collect::<Vec<_>>(), [None, never]);
        assert!(heard.contains(&Inbound::Link(LinkStatus::Connected)));
        assert_eq!(window.fake.saves.get(), 1);
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn declined_uac_leaves_the_switch_off() {
    let declined = Autostart {
        set: |_| Err(io::Error::other("canceled by the user")),
        exists: || false,
    };
    drive_with(Some(declined), vec![Ok(())], async |mut window| {
        tick(100).await;
        window.heard();
        window.ask(Request::SetAutostart(true));
        // What the system holds, then why it didn't change.
        let first = window.inbound.recv().await;
        assert_eq!(first, Some(Inbound::Update(Update::Autostart(Some(false)))));
        let error = RequestError {
            message: "canceled by the user".into(),
            code: Some(ErrorCode::Internal.code()),
        };
        let result = Err(error);
        let reply = window.inbound.recv().await;
        assert_eq!(reply, Some(Inbound::Reply { id: 1, result }));
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_dev_window_cannot_change_autostart() {
    let loud = Autostart {
        set: |_| panic!("changed autostart"),
        exists: || panic!("read another instance's autostart"),
    };
    let dev = autostart_for(&Instance::new("dev").unwrap(), loud);
    drive_with(dev, vec![Ok(())], async |mut window| {
        tick(100).await;
        let heard = window.heard();
        assert!(heard.contains(&Inbound::Update(Update::Autostart(None))));
        window.ask(Request::SetAutostart(false));
        let result = Err(not_default());
        let reply = window.inbound.recv().await;
        assert_eq!(reply, Some(Inbound::Reply { id: 1, result }));
    })
    .await;
}

#[test]
fn lighting_is_read_only_under_a_lock_until_d5() {
    let holder = id("desktop");
    let held = detail(profile_reply(id("shooter")), Some(&holder), None);
    assert_eq!(held.lighting_locked_by, Some(holder.clone()));
    let own = detail(profile_reply(holder.clone()), Some(&holder), None);
    assert_eq!(own.lighting_locked_by, None);
    let free = detail(profile_reply(id("shooter")), None, None);
    assert_eq!(free.lighting_locked_by, None);
}
