use std::time::SystemTime;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct DeviceId(pub String);

impl DeviceId {
    /// Formats as `vid:pid/index`, e.g. `046d:c539/1`.
    pub fn new(vid: u16, pid: u16, index: u8) -> DeviceId {
        DeviceId(format!("{vid:04x}:{pid:04x}/{index}"))
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct DeviceInfo {
    pub id: DeviceId,
    pub name: String,
    pub link: Link,
    pub protocol: (u8, u8),
    pub capabilities: Capabilities,
}

/// What a device is, as far as it says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DeviceKind {
    /// A mouse, trackpad or trackball: the only kind the daemon writes to.
    Mouse,
    Keyboard,
    Headset,
    Other,
}

/// Whether a device can be reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Presence {
    Connected,
    /// Its radio link is down: asleep or switched off.
    Asleep,
    /// Its receiver or cable is gone, or G HUB took it; listed until the daemon restarts.
    Offline {
        last_seen: SystemTime,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Link {
    Receiver { pid: u16, index: u8 },
    Wired,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, Default)]
pub struct Capabilities {
    pub dpi: Option<DpiCaps>,
    pub report_rates_hz: Vec<u16>,
    pub lighting: Vec<LightingZone>,
    pub onboard_profiles: bool,
    pub buttons: Option<u8>,
    pub battery: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct DpiCaps {
    /// Expanded list, ascending.
    pub values: Vec<u16>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct LightingZone {
    pub index: u8,
    pub location: ZoneLocation,
    pub effects: Vec<LightingEffect>,
}

// Externally tagged: an internal tag can't carry a bare `Other(u16)`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ZoneLocation {
    Primary,
    Logo,
    Other(u16),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LightingEffect {
    Off,
    Fixed,
    Cycle,
    Breathing,
    Other(u16),
}
