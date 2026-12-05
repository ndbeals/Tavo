//! The states with no pages to draw: why the window is blocked or empty, and what it shows then.

use std::path::{Path, PathBuf};

use gpui_kit::*;

use super::Shell;
use crate::assets::MONO_FONT;
use crate::pages::settings::{LogDir, open_folder};
use crate::protocol::{DeviceKind, DeviceState, GhubState, LinkStatus, Request};
use crate::theme::ActivePalette as _;
use crate::widgets::{Button, ConfirmSpec, EmptyState, IconName, TitleBar, Tone, confirm};

/// Why the pages aren't drawn.
#[derive(Debug, Clone, PartialEq)]
pub enum Blocked {
    Elevated,
    Connecting,
    DaemonFailed { error: String, log_dir: PathBuf },
    DaemonStopped { reason: String },
    Incompatible { daemon: String },
    GhubRunning,
    QuitFailed(String),
    GhubRestarted,
    NoDevice,
    NoPages(DeviceKind),
}

/// The first reason that holds, from the one that hides the most. A sleeping or offline device is
/// not one: its pages still edit the config.
pub fn blocked(
    elevated: bool,
    link: &LinkStatus,
    ghub: &GhubState,
    device: Option<&DeviceState>,
) -> Option<Blocked> {
    if elevated {
        return Some(Blocked::Elevated);
    }
    Some(match link {
        LinkStatus::Connecting => Blocked::Connecting,
        LinkStatus::Failed { error, log_dir } => Blocked::DaemonFailed {
            error: error.clone(),
            log_dir: log_dir.clone(),
        },
        LinkStatus::Stopped { reason } => Blocked::DaemonStopped {
            reason: reason.clone(),
        },
        LinkStatus::Incompatible { daemon } => Blocked::Incompatible {
            daemon: daemon.clone(),
        },
        LinkStatus::Connected => match (ghub, device) {
            (GhubState::Running, _) => Blocked::GhubRunning,
            (GhubState::QuitFailed(why), _) => Blocked::QuitFailed(why.clone()),
            (GhubState::Restarted, _) => Blocked::GhubRestarted,
            (GhubState::NotRunning, None) => Blocked::NoDevice,
            (GhubState::NotRunning, Some(device)) if device.kind != DeviceKind::Mouse => {
                Blocked::NoPages(device.kind)
            }
            (GhubState::NotRunning, Some(_)) => return None,
        },
    })
}

impl Blocked {
    /// Settings needs a daemon to send to.
    pub fn settings_reachable(&self) -> bool {
        !self.daemon_absent()
    }

    /// There is no daemon to hear from or send to.
    pub fn daemon_absent(&self) -> bool {
        matches!(
            self,
            Blocked::Connecting
                | Blocked::DaemonFailed { .. }
                | Blocked::DaemonStopped { .. }
                | Blocked::Incompatible { .. }
        )
    }

    pub fn by_ghub(&self) -> bool {
        matches!(
            self,
            Blocked::GhubRunning | Blocked::QuitFailed(_) | Blocked::GhubRestarted
        )
    }
}

/// What the page area says for `blocked`, without its buttons.
fn words(blocked: &Blocked, cx: &App) -> EmptyState {
    let p = cx.palette();
    let mono = |text: SharedString| {
        div()
            .min_w_0()
            .font_family(MONO_FONT)
            .text_size(px(12.))
            .child(text)
    };
    // A line with a part in another font.
    let run = || div().flex().justify_center().gap(px(4.));
    match blocked {
        Blocked::Elevated => EmptyState::new(
            IconName::Shield,
            Tone::Warn,
            "tavo's window doesn't run as administrator.",
        )
        .line("Close it and open tavo normally."),
        Blocked::Connecting => EmptyState::busy("Connecting to tavo…"),
        Blocked::DaemonFailed { error, log_dir } => EmptyState::new(
            IconName::CircleAlert,
            Tone::Bad,
            "tavo couldn't start its background service.",
        )
        .error(error.clone())
        // The daemon's log files are dated, so the folder is what can be named.
        .line(
            run()
                .child("Log:")
                .child(mono(log_dir.display().to_string().into())),
        ),
        Blocked::DaemonStopped { reason } => EmptyState::new(
            IconName::CircleAlert,
            Tone::Bad,
            "tavo's background service stopped.",
        )
        .line(SharedString::from(reason.clone())),
        Blocked::Incompatible { daemon } => EmptyState::new(
            IconName::TriangleAlert,
            Tone::Warn,
            "tavo's background service is out of date.",
        )
        .line(SharedString::from(format!("It speaks protocol {daemon}.")))
        .line(
            run().child("Run").child(
                div()
                    .flex()
                    .child(mono("tavo daemon restart".into()))
                    .child("."),
            ),
        ),
        Blocked::GhubRunning => EmptyState::new(
            IconName::Ban,
            Tone::Warn,
            "G HUB is running and controls the mouse.",
        )
        .narrow()
        .line(
            "Only one program can talk to the mouse at a time. tavo takes over when G HUB's \
             agent and tray app are closed.",
        ),
        Blocked::QuitFailed(why) => {
            EmptyState::new(IconName::CircleAlert, Tone::Bad, "Couldn't quit G HUB.")
                .error(why.clone())
                .line("G HUB is still running and controls the mouse.")
        }
        Blocked::GhubRestarted => {
            let line = "To stop that, set the LGHUB Updater service to Manual in Windows Services.";
            // The service's real name is still to be checked (D7).
            let service = "LGHUB Updater";
            let at = line.find(service).expect("the line names it");
            let lit = HighlightStyle {
                color: Some(p.text),
                ..Default::default()
            };
            EmptyState::new(
                IconName::RotateCcw,
                Tone::Warn,
                "G HUB was started again by its updater.",
            )
            .line(StyledText::new(line).with_highlights([(at..at + service.len(), lit)]))
        }
        Blocked::NoDevice => EmptyState::new(IconName::Usb, Tone::Neutral, "No device found.")
            .line("Plug in the receiver."),
        Blocked::NoPages(kind) => EmptyState::new(
            super::switcher::kind_icon(*kind),
            Tone::Neutral,
            "tavo can't configure this device yet.",
        ),
    }
}

/// `words` in the middle of whatever room there is.
fn centred(id: &'static str, state: EmptyState) -> impl IntoElement {
    div()
        .id(id)
        .test_support()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .child(state)
}

impl Shell {
    /// Why the pages aren't drawn now, if they aren't.
    pub(super) fn blocked(&self, cx: &App) -> Option<Blocked> {
        let session = self.session.read(cx);
        let ghub = &session.state().ghub;
        // An elevated window never gets a shell.
        blocked(false, session.link(), ghub, session.selected_device())
    }

    /// The page area while blocked.
    pub(super) fn blocked_page(&self, blocked: &Blocked, cx: &mut Context<Self>) -> AnyElement {
        let send = |id: &'static str, label: &'static str, request: Request| {
            Button::new(id, label).on_click(
                cx.listener(move |this, _, window, cx| this.send(request.clone(), window, cx)),
            )
        };
        let check = || send("check-again", "Check again", Request::Rescan);
        let quit = |label: &'static str| {
            Button::new("quit-ghub", label)
                .primary()
                .on_click(cx.listener(|this, _, window, cx| this.quit_ghub(window, cx)))
        };
        let log_folder = |dir: Option<&Path>| {
            let dir = dir.map(Path::to_owned);
            Button::new("open-log-folder", "Open log folder")
                .ghost()
                .disabled(dir.is_none())
                .on_click(move |_, _, cx| {
                    if let Some(dir) = dir.clone() {
                        open_folder(dir, cx);
                    }
                })
        };
        let start = |label| send("start-daemon", label, Request::StartDaemon).primary();
        let actions = match blocked {
            Blocked::GhubRunning | Blocked::GhubRestarted => {
                vec![quit("Quit G HUB"), check().ghost()]
            }
            Blocked::QuitFailed(_) => vec![quit("Try again"), check().ghost()],
            Blocked::DaemonFailed { log_dir, .. } => {
                vec![start("Retry"), log_folder(Some(log_dir))]
            }
            Blocked::DaemonStopped { .. } => {
                let dir = cx.try_global::<LogDir>().map(|dir| dir.0.as_path());
                vec![start("Start"), log_folder(dir)]
            }
            Blocked::Incompatible { .. } => vec![check().primary()],
            Blocked::Elevated | Blocked::Connecting | Blocked::NoDevice | Blocked::NoPages(_) => {
                Vec::new()
            }
        };
        centred("page-blocked", words(blocked, cx).actions(actions)).into_any_element()
    }

    /// Asks before closing G HUB.
    // shortcut: screen 26's words in the plain confirm; Task 20 owns the dialog's final look.
    fn quit_ghub(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let spec = ConfirmSpec {
            title: "Quit G HUB?".into(),
            body: "tavo closes these, then takes over the mouse. You can start G HUB again later."
                .into(),
            items: vec!["lghub_agent.exe".into(), "G HUB's tray app".into()],
            confirm_label: "Quit G HUB".into(),
            destructive: true,
            enter_needs_focus: true,
        };
        let answer = confirm(window, cx, spec);
        cx.spawn_in(window, async move |this, cx| {
            if answer.await {
                // The window is closing if the shell is gone.
                let _ = this.update_in(cx, |this, window, cx| {
                    this.send(Request::QuitGhub, window, cx)
                });
            }
        })
        .detach();
    }
}

/// All an elevated window shows.
pub(super) struct Elevated;

impl Render for Elevated {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(p.background)
            .text_color(p.text)
            .child(TitleBar::new())
            .child(centred("elevated", words(&Blocked::Elevated, cx)))
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: the module's `gpui_kit::*` would shadow `#[test]`.
    use super::{Blocked, blocked};
    use crate::fake::FakeDaemon;
    use crate::protocol::{DeviceKind, DeviceState, GhubState, LinkStatus, Presence};

    fn devices() -> (DeviceState, DeviceState) {
        let daemon = FakeDaemon::seeded();
        (daemon.devices[0].clone(), daemon.devices[1].clone())
    }

    const UP: LinkStatus = LinkStatus::Connected;
    const NO_GHUB: GhubState = GhubState::NotRunning;

    #[test]
    fn asleep_is_not_blocked() {
        let (mut mouse, _) = devices();
        assert_eq!(blocked(false, &UP, &NO_GHUB, Some(&mouse)), None);
        mouse.presence = Presence::Asleep;
        assert_eq!(blocked(false, &UP, &NO_GHUB, Some(&mouse)), None);
        mouse.presence = Presence::Offline {
            last_seen: std::time::SystemTime::UNIX_EPOCH,
        };
        assert_eq!(blocked(false, &UP, &NO_GHUB, Some(&mouse)), None);
    }

    #[test]
    fn ghub_beats_no_device() {
        let (_, keyboard) = devices();
        let states = [
            (GhubState::Running, Blocked::GhubRunning),
            (
                GhubState::QuitFailed("why".into()),
                Blocked::QuitFailed("why".into()),
            ),
            (GhubState::Restarted, Blocked::GhubRestarted),
        ];
        for (ghub, wanted) in states {
            assert_eq!(blocked(false, &UP, &ghub, None), Some(wanted.clone()));
            assert_eq!(blocked(false, &UP, &ghub, Some(&keyboard)), Some(wanted));
        }
        assert_eq!(blocked(false, &UP, &NO_GHUB, None), Some(Blocked::NoDevice));
    }

    #[test]
    fn elevated_beats_everything() {
        let link = LinkStatus::Stopped {
            reason: "gone".into(),
        };
        assert_eq!(
            blocked(true, &link, &GhubState::Running, None),
            Some(Blocked::Elevated)
        );
        let (mouse, _) = devices();
        assert_eq!(
            blocked(true, &UP, &NO_GHUB, Some(&mouse)),
            Some(Blocked::Elevated)
        );
    }

    #[test]
    fn daemon_state_beats_everything() {
        let (error, reason) = ("boom".to_string(), "gone".to_string());
        let log_dir = std::path::PathBuf::from("logs");
        let links = [
            (LinkStatus::Connecting, Blocked::Connecting),
            (
                LinkStatus::Failed {
                    error: error.clone(),
                    log_dir: log_dir.clone(),
                },
                Blocked::DaemonFailed { error, log_dir },
            ),
            (
                LinkStatus::Stopped {
                    reason: reason.clone(),
                },
                Blocked::DaemonStopped { reason },
            ),
            (
                LinkStatus::Incompatible { daemon: "0".into() },
                Blocked::Incompatible { daemon: "0".into() },
            ),
        ];
        for (link, wanted) in links {
            assert!(!wanted.settings_reachable(), "{wanted:?}");
            assert_eq!(
                blocked(false, &link, &GhubState::Running, None),
                Some(wanted)
            );
        }
        assert!(Blocked::GhubRunning.settings_reachable());
        assert!(Blocked::NoDevice.settings_reachable());
    }

    #[test]
    fn keyboard_selected_shows_no_pages() {
        let (_, keyboard) = devices();
        assert_eq!(
            blocked(false, &UP, &NO_GHUB, Some(&keyboard)),
            Some(Blocked::NoPages(DeviceKind::Keyboard))
        );
    }
}

/// The window around the states, with nothing answering: each test says what the daemon reports
/// and reads what the window asks for.
#[cfg(test)]
mod window_tests {
    use std::path::PathBuf;

    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{AnyWindowHandle, AppContext as _, Background, TestAppContext, px};
    use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};

    use crate::fake::FakeDaemon;
    use crate::model::{HistoryStatus, Opening, View};
    use crate::pages::settings::{LogDir, Opened};
    use crate::pages::testing::{self, click, press, sent};
    use crate::protocol::{Envelope, GhubState, Inbound, LinkStatus, Request, Update};
    use crate::theme::ActivePalette as _;

    struct Open {
        window: AnyWindowHandle,
        requests: UnboundedReceiver<Envelope>,
        daemon: UnboundedSender<Inbound>,
    }

    impl Open {
        fn on(daemon: &FakeDaemon, opening: Opening, cx: &mut TestAppContext) -> Open {
            let (window, requests, daemon) = testing::open_on(daemon, opening, None, cx);
            cx.update(crate::shell::bind_keys);
            Open {
                window,
                requests,
                daemon,
            }
        }

        fn ghub(ghub: GhubState, cx: &mut TestAppContext) -> Open {
            let mut daemon = FakeDaemon::seeded();
            daemon.ghub = ghub;
            Open::on(&daemon, Opening::default(), cx)
        }

        fn hear(&self, message: Inbound, cx: &mut TestAppContext) {
            self.daemon.send(message).unwrap();
            cx.run_until_parked();
        }

        fn link(&self, link: LinkStatus, cx: &mut TestAppContext) {
            self.hear(Inbound::Link(link), cx);
        }

        fn shown(&self, id: &'static str, cx: &mut TestAppContext) -> bool {
            cx.update_window(self.window, |_, window, cx| {
                window.render_frame(cx);
                window.try_find(id).is_some()
            })
            .unwrap()
        }

        fn sent(&mut self) -> Vec<Request> {
            sent(&mut self.requests)
        }

        /// The strongest alpha the picker's fill is painted with in the newest frame.
        fn picker_alpha(&self, cx: &mut TestAppContext) -> f32 {
            cx.update_window(self.window, |_, window, cx| {
                window.render_frame(cx);
                let scale = window.scale_factor();
                let picker = window.find("profile-picker").bounds().scale(scale);
                let fill = cx.palette().background;
                let quads = window.painted_quads();
                // Every frame's quads are listed, oldest first.
                let newest = quads.iter().rev().find_map(|quad| {
                    let inside = picker.contains(&quad.bounds.center())
                        && quad.bounds.size.height == px(28.).scale(scale);
                    let alpha = (0..=100)
                        .map(|a| a as f32 / 100.)
                        .find(|&a| quad.background == Background::from(fill.opacity(a)));
                    alpha.filter(|_| inside)
                });
                newest.expect("the picker has a fill")
            })
            .unwrap()
        }
    }

    const STOPPED: &str = "The tavo daemon was stopped";

    fn stopped() -> LinkStatus {
        LinkStatus::Stopped {
            reason: STOPPED.into(),
        }
    }

    #[gpui_kit::test]
    fn blocked_dims_and_disables_picker_and_pages(cx: &mut TestAppContext) {
        let mut open = Open::ghub(GhubState::Running, cx);
        assert!(open.shown("page-blocked", cx));
        assert!(!open.shown("page-Buttons", cx));
        assert_eq!(open.picker_alpha(cx), 0.4);

        click(open.window, "profile-picker", cx);
        press(open.window, "down", cx);
        press(open.window, "enter", cx);
        click(open.window, "pin", cx);
        click(open.window, "nav-Lighting", cx);
        assert_eq!(open.sent(), []);

        open.hear(Inbound::Update(Update::Ghub(GhubState::NotRunning)), cx);
        // The click on "Lighting" didn't change the page underneath.
        assert!(open.shown("page-Buttons", cx));
        assert!(!open.shown("page-blocked", cx));
        assert_eq!(open.picker_alpha(cx), 1.);
    }

    #[gpui_kit::test]
    fn settings_stays_reachable_while_blocked_and_leads_back(cx: &mut TestAppContext) {
        let open = Open::ghub(GhubState::Running, cx);
        click(open.window, "settings", cx);
        assert!(open.shown("page-Settings", cx));
        // The page list is off, so the gear is the way back.
        click(open.window, "settings", cx);
        assert!(open.shown("page-blocked", cx));
    }

    #[gpui_kit::test]
    fn settings_needs_a_daemon(cx: &mut TestAppContext) {
        let mut daemon = FakeDaemon::seeded();
        daemon.history = HistoryStatus {
            can_undo: true,
            can_redo: true,
        };
        let settings = Opening {
            view: View::Settings,
            ..Opening::default()
        };
        let mut open = Open::on(&daemon, settings, cx);
        assert!(open.shown("page-Settings", cx));
        open.sent();

        open.link(stopped(), cx);
        assert!(!open.shown("page-Settings", cx));
        assert!(open.shown("page-blocked", cx));
        click(open.window, "settings", cx);
        press(open.window, "ctrl-,", cx);
        assert!(!open.shown("page-Settings", cx));
        // The history is the lost daemon's.
        press(open.window, "ctrl-z", cx);
        click(open.window, "undo", cx);
        assert_eq!(open.sent(), []);
    }

    #[gpui_kit::test]
    fn each_state_asks_for_what_its_buttons_say(cx: &mut TestAppContext) {
        let mut open = Open::ghub(GhubState::Running, cx);
        cx.update(|cx| cx.set_global(LogDir("own-logs".into())));
        click(open.window, "check-again", cx);
        assert_eq!(open.sent(), [Request::Rescan]);

        open.link(stopped(), cx);
        click(open.window, "start-daemon", cx);
        click(open.window, "open-log-folder", cx);
        assert_eq!(open.sent(), [Request::StartDaemon]);

        let failed = LinkStatus::Failed {
            error: "boom".into(),
            log_dir: "their-logs".into(),
        };
        open.link(failed, cx);
        click(open.window, "start-daemon", cx);
        click(open.window, "open-log-folder", cx);
        assert_eq!(open.sent(), [Request::StartDaemon]);
        let opened = cx.update(|cx| cx.global::<Opened>().0.clone());
        let wanted = ["own-logs", "their-logs"].map(PathBuf::from);
        assert_eq!(opened, wanted);

        open.link(LinkStatus::Incompatible { daemon: "0".into() }, cx);
        click(open.window, "check-again", cx);
        assert_eq!(open.sent(), [Request::Rescan]);

        open.link(LinkStatus::Connecting, cx);
        assert!(open.shown("page-blocked", cx));
        assert!(!open.shown("check-again", cx));
    }

    #[gpui_kit::test]
    fn quitting_ghub_always_asks_first(cx: &mut TestAppContext) {
        let states = [
            GhubState::Running,
            GhubState::QuitFailed("lghub_agent.exe didn't exit within 5 s".into()),
            GhubState::Restarted,
        ];
        let mut open = Open::ghub(GhubState::Running, cx);
        for ghub in states {
            open.hear(Inbound::Update(Update::Ghub(ghub.clone())), cx);
            click(open.window, "quit-ghub", cx);
            assert!(open.shown("dialog-confirm", cx), "{ghub:?}");
            // Destructive: a stray Enter does nothing.
            press(open.window, "enter", cx);
            assert_eq!(open.sent(), [], "{ghub:?}");
            click(open.window, "dialog-cancel", cx);
            settle(cx);
            assert_eq!(open.sent(), [], "{ghub:?}");

            click(open.window, "quit-ghub", cx);
            click(open.window, "dialog-confirm", cx);
            settle(cx);
            assert_eq!(open.sent(), [Request::QuitGhub], "{ghub:?}");
        }
    }

    /// Lets a closing dialog finish.
    fn settle(cx: &mut TestAppContext) {
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(1));
        cx.run_until_parked();
    }

    #[gpui_kit::test]
    fn being_blocked_leaves_the_tester(cx: &mut TestAppContext) {
        let tester = Opening {
            view: View::Tester,
            ..Opening::default()
        };
        let mut open = Open::on(&FakeDaemon::seeded(), tester, cx);
        let id = FakeDaemon::seeded().devices[0].info.id.clone();
        // The first reports arrive one by one, and none of that closes the tester.
        assert!(open.shown("page-Tester", cx));
        open.sent();
        open.hear(Inbound::Update(Update::Ghub(GhubState::Running)), cx);
        assert_eq!(open.sent(), [Request::ButtonTest { id, on: false }]);
        open.hear(Inbound::Update(Update::Ghub(GhubState::NotRunning)), cx);
        assert!(open.shown("page-Buttons", cx));
    }

    #[gpui_kit::test]
    fn a_keyboard_has_the_picker_but_no_pages(cx: &mut TestAppContext) {
        let daemon = FakeDaemon::seeded();
        let keyboard = Opening {
            device: Some(daemon.devices[1].info.id.clone()),
            ..Opening::default()
        };
        let open = Open::on(&daemon, keyboard, cx);
        assert!(open.shown("page-blocked", cx));
        assert!(!open.shown("nav-Buttons", cx));
        assert!(open.shown("no-pages", cx));
        assert_eq!(open.picker_alpha(cx), 1.);
        click(open.window, "settings", cx);
        assert!(open.shown("page-Settings", cx));
    }
}
