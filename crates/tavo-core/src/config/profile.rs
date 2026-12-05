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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AppSettings {
    #[serde(default = "yes")]
    pub auto_switch: bool,
    #[serde(default)]
    pub pinned: Option<ProfileId>,
    #[serde(default)]
    pub lighting_lock: Option<ProfileId>,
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
