//! The dev screens (`--screen <id>`): each sets the fake daemon up to match one approved design.
//! The task that builds a screen adds its entry.

use super::{FakeDaemon, seed};
use crate::model::{HistoryStatus, Opening, Overlay, Route, View};
use crate::protocol::{DeviceKind, DeviceSwitcher};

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

pub fn find(id: &str) -> Option<&'static Screen> {
    SCREENS.iter().find(|screen| screen.id == id)
}

/// Three devices, so the rail. Undo and redo are lit, as the design draws them.
fn rail(daemon: &mut FakeDaemon) -> Opening {
    daemon.history = HistoryStatus {
        can_undo: true,
        can_redo: true,
    };
    Opening::default()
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

    #[test]
    fn screen_ids_are_in_the_sign_off_table() {
        let table = include_str!("../../../../docs/gui-screens.md");
        for screen in SCREENS {
            assert!(table.contains(&format!("`{}`", screen.id)), "{}", screen.id);
        }
    }
}
