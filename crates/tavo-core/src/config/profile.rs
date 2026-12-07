//! A profile's content, the app-wide settings, and the keys that tie them to devices.

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{ButtonAction, MacroDef, ProfileId};
use crate::{Lighting, ZoneLocation};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Profile {
    pub name: String,
    #[serde(default)]
    pub parent: Option<ProfileId>,
    /// Inherits from nothing, not even `default`; `parent` is then ignored.
    #[serde(default)]
    pub standalone: bool,
    #[serde(default = "yes")]
    pub auto_switch: bool,
    /// The on-board profile slot (2 to 5) it's saved to; `None` is host mode only. Not inherited.
    #[serde(default)]
    pub onboard: Option<u8>,
    /// Executable names that switch to this profile when they have focus.
    #[serde(default)]
    pub apps: Vec<String>,
    /// Executable names that switch to this profile while they run.
    #[serde(default)]
    pub running_apps: Vec<String>,
    /// Settings per mouse, keyed by [`model_key`].
    #[serde(default)]
    pub mice: BTreeMap<String, MouseSettings>,
    /// Macros by name, for any mouse's buttons.
    #[serde(default)]
    pub macros: BTreeMap<String, MacroDef>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MouseSettings {
    #[serde(default)]
    pub dpi: Dpi,
    #[serde(default)]
    pub report_rate: Option<u16>,
    /// `true` turns every zone off and keeps the zones' settings.
    #[serde(default)]
    pub lighting_off: Option<bool>,
    /// Per zone, keyed by [`zone_key`].
    #[serde(default)]
    pub lighting: BTreeMap<String, Lighting>,
    /// Per button, keyed `g1` to `g16`.
    #[serde(default)]
    pub buttons: BTreeMap<String, ButtonAction>,
    /// Per button while a G-Shift button is held; buttons left out act as in `buttons`.
    #[serde(default)]
    pub gshift: BTreeMap<String, ButtonAction>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Dpi {
    /// Stage number (from 1) to DPI.
    #[serde(default)]
    pub stages: BTreeMap<u8, u16>,
    #[serde(default)]
    pub default_stage: Option<u8>,
    #[serde(default)]
    pub shift: Option<u16>,
}

impl Dpi {
    /// Puts the DPIs in ascending order over the same stage numbers (ties keep their number order),
    /// so stage 1 is the lowest, as the mouse's DPI buttons expect. `default_stage` follows its
    /// entry to the number it moves to.
    pub fn sort_stages(&mut self) {
        let numbers: Vec<u8> = self.stages.keys().copied().collect();
        let mut entries: Vec<(u8, u16)> = self.stages.iter().map(|(&n, &d)| (n, d)).collect();
        entries.sort_by_key(|&(n, dpi)| (dpi, n));
        let default = self.default_stage;
        if let Some(at) = default.and_then(|d| entries.iter().position(|&(n, _)| n == d)) {
            self.default_stage = Some(numbers[at]);
        }
        self.stages = numbers
            .into_iter()
            .zip(entries.iter().map(|e| e.1))
            .collect();
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AppSettings {
    #[serde(default = "yes")]
    pub auto_switch: bool,
    #[serde(default)]
    pub pinned: Option<ProfileId>,
    #[serde(default)]
    pub lighting_lock: Option<ProfileId>,
}

/// Everything in `settings.toml`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct Settings {
    /// What chooses the active profile.
    pub app: AppSettings,
    /// How the daemon behaves.
    pub daemon: DaemonSettings,
    /// How the window looks.
    pub gui: GuiSettings,
}

/// How the daemon behaves.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct DaemonSettings {
    /// How long an app must stay in front before its profile takes over, in milliseconds.
    pub switch_delay_ms: u32,
    /// Apps that never change the active profile when they're in front: links as in a profile's
    /// `apps`.
    pub never_switch_apps: Vec<String>,
    /// What a profile switch does to the DPI.
    pub dpi_on_switch: DpiOnSwitch,
    /// The battery percentage to warn at.
    pub battery_warn_percent: u8,
    /// How often the battery is read, in minutes.
    pub battery_poll_minutes: u16,
    /// Whether to quit G HUB when the daemon starts.
    pub quit_ghub_on_start: bool,
    /// Whether the mouse's DPI lights show the DPI stage.
    pub dpi_lights: bool,
    /// Whether the lights go out while the computer is locked or asleep.
    pub lights_off_on_lock: bool,
    /// A config file is backed up before a change at most this often, in minutes.
    pub backup_minutes: u16,
    /// How many of those backups are kept for each file.
    pub backup_keep: u16,
    /// What the daemon logs: `off`, `error`, `warn`, `info`, `debug` or `trace`.
    pub log_level: String,
}

impl Default for DaemonSettings {
    fn default() -> Self {
        DaemonSettings {
            switch_delay_ms: 200,
            never_switch_apps: Vec::new(),
            dpi_on_switch: DpiOnSwitch::JumpToDefault,
            battery_warn_percent: 15,
            battery_poll_minutes: 5,
            quit_ghub_on_start: false,
            dpi_lights: false,
            lights_off_on_lock: false,
            backup_minutes: 10,
            backup_keep: 10,
            log_level: "info".into(),
        }
    }
}

/// How the window looks.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct GuiSettings {
    /// How the window switches between devices.
    pub device_switcher: DeviceSwitcher,
    /// The window's theme, by name.
    pub theme: String,
    /// The window's icon set.
    pub icons: IconStyle,
    /// Whether the window says when the profile changes.
    pub notice_on_switch: bool,
}

impl Default for GuiSettings {
    fn default() -> Self {
        GuiSettings {
            device_switcher: DeviceSwitcher::Automatic,
            theme: "Tokyo Night".into(),
            icons: IconStyle::Material,
            notice_on_switch: true,
        }
    }
}

/// An icon set.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum IconStyle {
    /// Material Symbols.
    Material,
    /// Lucide.
    Lucide,
}

/// How the window switches between devices.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DeviceSwitcher {
    /// By how many devices there are.
    Automatic,
    /// A rail of devices.
    Rail,
    /// A dropdown.
    Dropdown,
}

/// What a profile switch does to the DPI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DpiOnSwitch {
    /// Go to the new profile's default stage.
    JumpToDefault,
    /// Stay at the same place in the stages, lowest number first, with the new profile's DPI there.
    KeepStage,
}

fn yes() -> bool {
    true
}

impl Default for AppSettings {
    fn default() -> Self {
        AppSettings {
            auto_switch: true,
            pinned: None,
            lighting_lock: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ActiveReason {
    Pinned,
    Manual,
    App,
    Default,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ActiveProfile {
    pub id: ProfileId,
    pub reason: ActiveReason,
}

pub fn default_profile() -> Profile {
    Profile {
        name: "Default".into(),
        parent: None,
        standalone: false,
        auto_switch: true,
        onboard: None,
        apps: vec![],
        running_apps: vec![],
        mice: BTreeMap::new(),
        macros: BTreeMap::new(),
    }
}

/// The device name in lowercase, each run of characters other than `a-z0-9` as one `-`, none at
/// the ends: `"G502 LIGHTSPEED"` gives `g502-lightspeed`.
pub fn model_key(device_name: &str) -> String {
    let mut key = String::new();
    for c in device_name.chars().map(|c| c.to_ascii_lowercase()) {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            key.push(c);
        } else if !key.is_empty() && !key.ends_with('-') {
            key.push('-');
        }
    }
    key.truncate(key.trim_end_matches('-').len());
    key
}

pub fn zone_key(location: &ZoneLocation) -> String {
    match location {
        ZoneLocation::Primary => "primary".into(),
        ZoneLocation::Logo => "logo".into(),
        ZoneLocation::Other(n) => format!("zone-{n}"),
    }
}
