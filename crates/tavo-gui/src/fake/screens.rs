//! The dev screens (`--screen <id>`): each sets the fake daemon up to match one approved design.
//! The task that builds a screen adds its entry.

use tavo_core::PRODUCT_NAME;
use std::time::SystemTime;

use gpui_kit::{App, Entity, Window};
use jiff::tz::TimeZone;
use tavo_ipc::{ConfigDiagnostic, ConfigFileStatus, ConfigSeverity};

use super::{FakeDaemon, seed};
use crate::dialogs::add_app::{self, AddTo};
use crate::dialogs::{confirm, delete_profile, new_profile, save_to_mouse, scan_games};
use crate::model::{HistoryStatus, Opening, Overlay, ProfileId, Route, View};
use crate::pages::profiles::ProfilesPage;
use crate::pages::settings_vm::stamp;
use crate::protocol::{DeviceKind, DeviceSwitcher, GhubState, LinkStatus, Presence};
use crate::session::Session;
use crate::session::notices::Notice;
use crate::shell::show_notice;

pub struct Screen {
    pub id: &'static str,
    /// The window's size.
    #[cfg_attr(not(feature = "fake"), allow(dead_code))] // read by `main` in fake builds
    pub size: (f32, f32),
    /// Changes the seeded daemon, and says what the window opens on.
    pub setup: fn(&mut FakeDaemon) -> Opening,
}

const WINDOW: (f32, f32) = (1280., 760.);

const SCREENS: &[Screen] = &[
    Screen {
        id: "12-buttons",
        size: WINDOW,
        setup: one_mouse,
    },
    Screen {
        id: "13-dpi",
        size: WINDOW,
        setup: |daemon| Opening {
            view: View::Dpi,
            ..one_mouse(daemon)
        },
    },
    Screen {
        id: "14-lighting",
        size: WINDOW,
        setup: |daemon| Opening {
            view: View::Lighting,
            ..one_mouse(daemon)
        },
    },
    Screen {
        id: "15-macros",
        size: WINDOW,
        // 15 draws G9 as running on the mouse; the fake alone would say software, as 17 does.
        setup: |daemon| {
            daemon.routes.insert("g9".into(), Route::Native);
            Opening {
                view: View::Macros,
                ..one_mouse(daemon)
            }
        },
    },
    Screen {
        id: "16-profiles",
        size: WINDOW,
        setup: |daemon| Opening {
            view: View::Profiles,
            ..one_mouse(daemon)
        },
    },
    Screen {
        id: "29-inherit-grouped",
        // Tall enough to show the view under the switching section whole.
        size: (1280., 1400.),
        setup: |daemon| {
            let profiles = Opening {
                view: View::Profiles,
                ..one_mouse(daemon)
            };
            dialog("29-inherit-grouped", profiles)
        },
    },
    Screen {
        id: "29-inherit-matrix",
        size: (1280., 1200.),
        setup: |daemon| {
            let profiles = Opening {
                view: View::Profiles,
                ..one_mouse(daemon)
            };
            dialog("29-inherit-matrix", profiles)
        },
    },
    Screen {
        id: "18-settings",
        // 18b's height, which shows every section.
        size: (1280., 1500.),
        setup: |daemon| {
            // The times 18b draws, in local time.
            for (backup, (hour, minute)) in
                daemon
                    .backups
                    .iter_mut()
                    .zip([(14, 30), (14, 20), (13, 50)])
            {
                backup.taken = local(hour, minute);
            }
            Opening {
                view: View::Settings,
                ..rail(daemon)
            }
        },
    },
    Screen {
        id: "19-tester",
        size: WINDOW,
        // G4, then G6, let go and pressed again, at the times 19 draws.
        setup: |daemon| {
            let steps: [(&[u8], i8, i32); 4] = [
                (&[4], 9, 930),
                (&[4, 6], 10, 517),
                (&[4], 10, 861),
                (&[4, 6], 11, 204),
            ];
            daemon.presses = steps
                .map(|(held, second, ms)| (held.to_vec(), at(14, 2, second, ms)))
                .into();
            Opening {
                view: View::Tester,
                ..rail(daemon)
            }
        },
    },
    Screen {
        id: "elevated",
        size: WINDOW,
        // `main` takes the elevated path for this id; nothing runs elevated.
        setup: |_| Opening::default(),
    },
    Screen {
        id: "connecting",
        size: WINDOW,
        setup: |daemon| linked(daemon, LinkStatus::Connecting),
    },
    Screen {
        id: "stopped",
        size: WINDOW,
        setup: |daemon| {
            let reason = format!("The {PRODUCT_NAME} daemon was stopped");
            linked(daemon, LinkStatus::Stopped { reason })
        },
    },
    Screen {
        id: "incompatible",
        size: WINDOW,
        setup: |daemon| linked(daemon, LinkStatus::Incompatible { daemon: "0".into() }),
    },
    Screen {
        id: "20-ghub",
        size: WINDOW,
        setup: |daemon| ghub(daemon, GhubState::Running),
    },
    Screen {
        id: "24-daemon",
        size: WINDOW,
        setup: |daemon| {
            let failed = LinkStatus::Failed {
                error: r"tavod exited: the pipe \\.\pipe\tavo is already in use".into(),
                log_dir: r"%LOCALAPPDATA%\tavo\logs".into(),
            };
            linked(daemon, failed)
        },
    },
    Screen {
        id: "24-nodevice",
        size: WINDOW,
        setup: |daemon| {
            daemon.devices.clear();
            rail(daemon)
        },
    },
    Screen {
        id: "24-nopages",
        size: WINDOW,
        // The keyboard, picked in the rail.
        setup: |daemon| {
            let keyboard = daemon
                .devices
                .iter()
                .find(|d| d.kind == DeviceKind::Keyboard);
            Opening {
                device: keyboard.map(|d| d.info.id.clone()),
                ..rail(daemon)
            }
        },
    },
    Screen {
        id: "24-quitfail",
        size: WINDOW,
        setup: |daemon| {
            let why = "lghub_agent.exe didn't exit within 5 s".into();
            ghub(daemon, GhubState::QuitFailed(why))
        },
    },
    Screen {
        id: "24-restarted",
        size: WINDOW,
        setup: |daemon| ghub(daemon, GhubState::Restarted),
    },
    Screen {
        id: "21-problems",
        size: WINDOW,
        // 21 lists Shooter's file and still draws its page open for edits.
        setup: |daemon| {
            daemon.break_shooter(false);
            daemon.break_settings(false);
            Opening {
                overlay: Overlay::Problems,
                ..rail(daemon)
            }
        },
    },
    Screen {
        id: "23b-asleep",
        size: WINDOW,
        setup: |daemon| {
            let opening = one_mouse(daemon);
            for mouse in &mut daemon.devices {
                mouse.presence = Presence::Asleep;
            }
            opening
        },
    },
    Screen {
        id: "23d-problems-tag",
        size: WINDOW,
        setup: |daemon| {
            daemon.break_shooter(false);
            daemon.break_settings(false);
            one_mouse(daemon)
        },
    },
    Screen {
        id: "25c-readonly",
        size: WINDOW,
        setup: |daemon| {
            daemon.break_shooter(true);
            profiles_with_rail()
        },
    },
    Screen {
        id: "25a-outofdate",
        size: WINDOW,
        // Shooter inherits Default's macros: one fewer, and the slot is behind with no row of
        // Shooter's changed.
        setup: |daemon| {
            if let Some(default) = daemon.profiles.get_mut(&ProfileId::default_id()) {
                default.macros.remove("Ping spam");
            }
            profiles_with_rail()
        },
    },
    Screen {
        id: "25b-notonmouse",
        size: WINDOW,
        setup: |daemon| {
            if let Some(shooter) = daemon.profiles.get_mut(&seed::id("shooter")) {
                shooter.onboard = None;
            }
            profiles_with_rail()
        },
    },
    Screen {
        id: "25e-diff",
        size: WINDOW,
        // Shooter's slot is behind in what it stores: the report rate, a DPI stage and G6.
        setup: |daemon| {
            let g502 = "g502-lightspeed";
            let shooter = daemon.profiles.get_mut(&seed::id("shooter"));
            if let Some(mouse) = shooter.and_then(|p| p.mice.get_mut(g502)) {
                let paste = tavo_core::config::parse_combo("ctrl+v").expect("a combo");
                mouse.report_rate = Some(500);
                mouse.dpi.stages.insert(2, 1800);
                mouse
                    .buttons
                    .insert("g6".into(), tavo_core::config::ButtonAction::Key(paste));
            }
            profiles_with_rail()
        },
    },
    Screen {
        id: "buttons-hostonly",
        size: WINDOW,
        setup: |daemon| {
            daemon.routes.insert("g8".into(), Route::NotOnboard);
            rail(daemon)
        },
    },
    Screen {
        id: "buttons-small",
        // The window's smallest size.
        size: (960., 640.),
        setup: rail,
    },
    Screen {
        id: "17-rail",
        size: WINDOW,
        setup: rail,
    },
    Screen {
        id: "sidebar-pinned",
        size: WINDOW,
        setup: pinned,
    },
    Screen {
        id: "23a-dropdown",
        size: WINDOW,
        setup: |daemon| dropdown(daemon, Overlay::DeviceDropdown),
    },
    Screen {
        id: "23c-tooltip",
        size: WINDOW,
        setup: |daemon| dropdown(daemon, Overlay::BatteryTooltip),
    },
    // 26 is one sheet of dialogs: each has a screen of its own, over the page it opens from.
    Screen {
        id: "26-new",
        size: WINDOW,
        setup: |_| dialog("26-new", profiles_with_rail()),
    },
    Screen {
        id: "26-addapp",
        size: WINDOW,
        setup: |_| dialog("26-addapp", profiles_with_rail()),
    },
    Screen {
        id: "26-delete",
        size: WINDOW,
        setup: |_| dialog("26-delete", profiles_with_rail()),
    },
    Screen {
        id: "26-save",
        size: WINDOW,
        setup: |_| dialog("26-save", profiles_with_rail()),
    },
    Screen {
        id: "26-restore",
        size: WINDOW,
        setup: |_| {
            let settings = Opening {
                view: View::Settings,
                ..Opening::default()
            };
            dialog("26-restore", settings)
        },
    },
    Screen {
        id: "26-quitghub",
        size: WINDOW,
        // Over 20, with undo and redo dim as the sheet draws them.
        setup: |daemon| {
            let opening = ghub(daemon, GhubState::Running);
            daemon.history = HistoryStatus::default();
            dialog("26-quitghub", opening)
        },
    },
    // 22, and the two other states of its dialog that 27 draws.
    Screen {
        id: "22-scan",
        size: WINDOW,
        setup: |_| dialog("22-scan", profiles_with_rail()),
    },
    Screen {
        id: "27-scanning",
        size: WINDOW,
        // A scan that is never answered.
        setup: |daemon| {
            daemon.games = None;
            dialog("27-scanning", profiles_with_rail())
        },
    },
    Screen {
        id: "27-nogames",
        size: WINDOW,
        setup: |daemon| {
            daemon.games = Some(Vec::new());
            dialog("27-nogames", profiles_with_rail())
        },
    },
    Screen {
        id: "25d-notice",
        size: WINDOW,
        // Racing, picked by hand, with a slot that is behind.
        setup: |daemon| {
            daemon.manual = Some(seed::id("racing"));
            notices("25d-notice", profiles_with_rail())
        },
    },
    Screen {
        id: "27-switched",
        size: WINDOW,
        setup: |daemon| notices("27-switched", rail(daemon)),
    },
    Screen {
        id: "27-kinds",
        size: WINDOW,
        setup: |daemon| notices("27-kinds", rail(daemon)),
    },
    Screen {
        id: "widgets",
        // Tall enough for the whole page.
        size: (1280., 1280.),
        setup: |daemon| Opening {
            view: View::Widgets,
            ..rail(daemon)
        },
    },
];

fn dialog(id: &'static str, opening: Opening) -> Opening {
    Opening {
        overlay: Overlay::Dialog(id),
        ..opening
    }
}

fn notices(id: &'static str, opening: Opening) -> Opening {
    Opening {
        overlay: Overlay::Notices(id),
        ..opening
    }
}

/// The notices 27 draws, in its order.
fn kinds() -> [Notice; 4] {
    let device = || seed::MOUSE.to_owned();
    [
        Notice::Switched {
            profile: "Shooter".into(),
            app: Some(seed::APP.into()),
        },
        Notice::BatteryLow {
            device: device(),
            percent: 15,
        },
        Notice::BatteryCritical {
            device: device(),
            percent: Some(4),
        },
        Notice::WriteFailed("Couldn't apply DPI: mouse didn't answer".into()),
    ]
}

/// Opens a dialog screen's dialog, or shows a notice screen's notices. Nothing is confirmed, so nothing is changed, and nothing
/// here may open the system's file dialog.
pub fn open_dialog(
    id: &str,
    session: &Entity<Session>,
    profiles: &Entity<ProfilesPage>,
    window: &mut Window,
    cx: &mut App,
) {
    let shooter = || seed::id("shooter");
    match id {
        "26-new" => new_profile::open(session, shooter(), "Arena", window, cx),
        // Dropping the task only drops the answer; the dialog stays.
        "26-addapp" => drop(add_app::open(
            session,
            shooter_apps(session, cx),
            window,
            cx,
        )),
        "26-delete" => {
            let games = seed::id("games");
            profiles.update(cx, |page, cx| page.show_profile(games.clone(), window, cx));
            delete_profile::open(session, games, window, cx);
        }
        // The grouped list with Games' card clicked, and the matrix.
        "29-inherit-grouped" => profiles.update(cx, |page, cx| {
            page.show_inheritance(false, Some(seed::id("games")), cx)
        }),
        "29-inherit-matrix" => {
            profiles.update(cx, |page, cx| page.show_inheritance(true, None, cx))
        }
        "26-save" => save_to_mouse::open(session, shooter(), window, cx),
        "26-restore" => confirm::restore(&stamp(local(14, 20)), window, cx).detach(),
        "26-quitghub" => confirm::quit_ghub(window, cx).detach(),
        // 22 draws Arena Tactics, the third, unticked.
        "22-scan" => scan_games::open(session, [2].into(), window, cx),
        "27-scanning" | "27-nogames" => scan_games::open(session, Default::default(), window, cx),
        "25d-notice" => {
            let profile = "Racing".into();
            let base = false;
            show_notice(&Notice::OutOfDate { profile, base }, window, cx);
        }
        "27-switched" => show_notice(&kinds()[0], window, cx),
        "27-kinds" => kinds().iter().for_each(|n| show_notice(n, window, cx)),
        _ => {}
    }
}

/// 26 draws a running browser picked.
fn shooter_apps(session: &Entity<Session>, cx: &App) -> AddTo {
    let profiles = session.read(cx).state().profiles.as_ref();
    let taken = profiles.map(|p| {
        let summary = p.list.iter().find(|s| s.id == seed::id("shooter"));
        summary.map(|s| s.apps.clone()).unwrap_or_default()
    });
    let browser = seed::running_apps().into_iter().next();
    AddTo {
        title: "Add app or folder to Shooter".into(),
        taken: taken.unwrap_or_default(),
        there: "already linked",
        folders: true,
        selected: browser.map(|app| app.path.display().to_string()),
    }
}

/// The two problems screen 21 lists, as test and screen setups put them in. `refused`: the file
/// takes no edits, as 25c draws Shooter's.
impl FakeDaemon {
    pub fn break_shooter(&mut self, refused: bool) {
        let message = r#"unknown key "dpi_stage""#;
        self.break_file(r"profiles\shooter.toml", 14, message, refused);
    }

    pub fn break_settings(&mut self, refused: bool) {
        let message = r#"pinned profile "racer" doesn't exist"#;
        self.break_file("settings.toml", 3, message, refused);
    }

    fn break_file(&mut self, file: &str, line: u32, message: &str, refused: bool) {
        self.config.files.push(ConfigFileStatus {
            path: format!(r"{}\{file}", self.config.config_dir),
            diagnostics: vec![ConfigDiagnostic {
                severity: ConfigSeverity::Error,
                line,
                column: 1,
                path: String::new(),
                message: message.into(),
            }],
            edits_refused: refused,
            unsaved_changes: false,
        });
    }
}

pub fn find(id: &str) -> Option<&'static Screen> {
    SCREENS.iter().find(|screen| screen.id == id)
}

/// A time on the designs' day.
fn local(hour: i8, minute: i8) -> SystemTime {
    at(hour, minute, 0, 0)
}

fn at(hour: i8, minute: i8, second: i8, ms: i32) -> SystemTime {
    let at = jiff::civil::date(2026, 12, 4).at(hour, minute, second, ms * 1_000_000);
    let at = TimeZone::system().to_timestamp(at);
    let at = at.expect("a time that exists");
    at.try_into().expect("a time Windows can hold")
}

/// Three devices, so the rail. Undo and redo are lit, as the design draws them.
fn rail(daemon: &mut FakeDaemon) -> Opening {
    daemon.history = HistoryStatus {
        can_undo: true,
        can_redo: true,
    };
    Opening::default()
}

/// One mouse and no daemon to talk to.
fn linked(daemon: &mut FakeDaemon, link: LinkStatus) -> Opening {
    daemon.link = link;
    one_mouse(daemon)
}

/// 20 and 24: G HUB holds the one mouse. Undo and redo are lit, as the sheets draw them.
fn ghub(daemon: &mut FakeDaemon, ghub: GhubState) -> Opening {
    daemon.ghub = ghub;
    daemon.devices.retain(|d| d.kind == DeviceKind::Mouse);
    rail(daemon)
}

/// 25: three devices, and undo and redo dim, as the sheet draws them.
fn profiles_with_rail() -> Opening {
    Opening {
        view: View::Profiles,
        ..Opening::default()
    }
}

/// The mouse alone, so no rail. 12 predates undo and redo: they stay as a fresh daemon has them.
fn one_mouse(daemon: &mut FakeDaemon) -> Opening {
    daemon.devices.retain(|d| d.kind == DeviceKind::Mouse);
    Opening::default()
}

fn pinned(daemon: &mut FakeDaemon) -> Opening {
    daemon.settings.app.pinned = Some(seed::id("shooter"));
    rail(daemon)
}

/// 23 shows the dropdown with two more devices in its list.
fn dropdown(daemon: &mut FakeDaemon, overlay: Overlay) -> Opening {
    daemon.settings.gui.device_switcher = DeviceSwitcher::Dropdown;
    Opening {
        overlay,
        ..rail(daemon)
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{AppContext as _, TestAppContext, px, size};

    use super::{FakeDaemon, SCREENS, find, seed};
    use crate::model::OnboardState;
    use crate::pages::testing;
    use crate::protocol::{Inbound, Request, Update};
    use crate::shell::open_root;
    use crate::widgets::{has_both_styles, record_icons};

    #[test]
    fn profile_screens_show_their_slot_states() {
        let slot = |id: &str| {
            let mut daemon = FakeDaemon::seeded();
            (find(id).expect(id).setup)(&mut daemon);
            let found = daemon.snapshot().into_iter().find_map(|m| match m {
                Inbound::Update(Update::Profiles(all)) => Some(all),
                _ => None,
            });
            let detail = found.expect("profiles").details[&seed::id("shooter")].clone();
            let rows = crate::pages::profiles_vm::changes(&detail).len();
            (detail.reply.onboard.map(|o| o.state), rows)
        };
        assert_eq!(slot("16-profiles"), (Some(OnboardState::Saved), 6));
        assert_eq!(slot("25a-outofdate"), (Some(OnboardState::OutOfDate), 6));
        assert_eq!(slot("25b-notonmouse"), (None, 6));
    }

    #[test]
    fn the_diff_screen_has_rows_to_draw() {
        let mut daemon = FakeDaemon::seeded();
        (find("25e-diff").expect("25e-diff").setup)(&mut daemon);
        let found = daemon.snapshot().into_iter().find_map(|m| match m {
            Inbound::Update(Update::Profiles(all)) => Some(all),
            _ => None,
        });
        let detail = found.expect("profiles").details[&seed::id("shooter")].clone();
        let diff = detail.reply.onboard_diff.expect("shooter has a slot");
        let settings: Vec<_> = diff.rows.iter().map(|r| r.setting.as_str()).collect();
        // G6 has no G-Shift setting of its own, so it follows into that layer.
        let want = [
            "Report rate",
            "DPI stage 2",
            "G6 button",
            "G-Shift G6 button",
        ];
        assert_eq!(settings, want);
    }

    #[gpui_kit::test]
    fn dialog_screens_open_their_dialog_and_change_nothing(cx: &mut TestAppContext) {
        let ids = SCREENS.iter().filter(|s| s.id.starts_with("26-"));
        for screen in ids {
            let mut daemon = FakeDaemon::seeded();
            let opening = (screen.setup)(&mut daemon);
            let (window, mut requests, _replies) = testing::open_on(&daemon, opening, None, cx);
            let shown = cx
                .update_window(window, |_, window, cx| {
                    window.render_frame(cx);
                    window.try_find("dialog-confirm").is_some()
                })
                .unwrap();
            assert!(shown, "{}", screen.id);
            let mut changes = std::iter::from_fn(|| requests.try_recv().ok())
                .map(|e| e.request)
                .filter(|r| !matches!(r, Request::RunningApps | Request::Backups));
            assert_eq!(changes.next(), None, "{}", screen.id);
            assert!(!cx.did_prompt_for_paths(), "{}", screen.id);
            cx.update(|cx| cx.refresh_windows());
        }
    }

    #[gpui_kit::test]
    fn every_icon_drawn_has_both_styles(cx: &mut TestAppContext) {
        let mut missing = std::collections::BTreeSet::new();
        for screen in SCREENS {
            let mut daemon = FakeDaemon::seeded();
            let opening = (screen.setup)(&mut daemon);
            let size = size(px(screen.size.0), px(screen.size.1));
            let (window, _requests, _replies) = testing::open_on(&daemon, opening, Some(size), cx);
            // After the shell has applied its icon set, which would replace the recorder.
            let mut windows = vec![window];
            let seen = cx.update(record_icons);
            if screen.id == "elevated" {
                let options = Default::default();
                let open = |cx: &mut _| open_root(options, true, |_| unreachable!(), cx);
                windows.push(
                    cx.foreground_executor()
                        .block_test(cx.update(open))
                        .expect("open window"),
                );
            }
            for window in windows {
                cx.update_window(window, |_, window, cx| window.render_frame(cx))
                    .unwrap();
            }
            let seen = seen.lock().unwrap();
            assert!(!seen.is_empty(), "{}", screen.id);
            let found = seen.iter().filter(|path| !has_both_styles(path));
            missing.extend(found.map(|path| format!("{path} on {}", screen.id)));
        }
        assert!(missing.is_empty(), "{missing:#?}");
    }

    #[test]
    fn screen_ids_are_in_the_sign_off_table() {
        let table = include_str!("../../../../docs/gui-screens.md");
        for screen in SCREENS {
            assert!(table.contains(&format!("`{}`", screen.id)), "{}", screen.id);
        }
    }
}
