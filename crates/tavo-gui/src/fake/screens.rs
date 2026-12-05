//! The dev screens (`--screen <id>`): each sets the fake daemon up to match one approved design.
//! The task that builds a screen adds its entry.

use std::time::SystemTime;

use jiff::tz::TimeZone;
use tavo_ipc::{ConfigDiagnostic, ConfigFileStatus, ConfigSeverity};

use super::{FakeDaemon, seed};
use crate::model::{HistoryStatus, Opening, Overlay, ProfileId, Route, View};
use crate::protocol::{DeviceKind, DeviceSwitcher, GhubState, LinkStatus, Presence};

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
            let reason = "The tavo daemon was stopped".into();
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
    use super::*;
    use crate::model::OnboardState;
    use crate::protocol::{Inbound, Update};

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
    fn screen_ids_are_in_the_sign_off_table() {
        let table = include_str!("../../../../docs/gui-screens.md");
        for screen in SCREENS {
            assert!(table.contains(&format!("`{}`", screen.id)), "{}", screen.id);
        }
    }
}
