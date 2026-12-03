//! Wire types for the daemon IPC.

use jsonrpsee::types::ErrorObjectOwned;
use tavo_core::{Battery, DeviceId, DeviceInfo, OnboardProfile, ProfileSlot};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Protocol version spoken by this build, `major.minor.patch`.
pub const PROTOCOL_VERSION: &str = "0.1.0";

/// Whether a daemon speaking protocol `daemon` is compatible with this build: same major, and
/// when the major is 0 also the same minor (semver 0.x convention). Unparseable versions are
/// incompatible.
pub fn protocol_compatible(daemon: &str) -> bool {
    fn parse(v: &str) -> Option<(u64, u64)> {
        let mut parts = v.split('.');
        let major = parts.next()?.parse().ok()?;
        let minor = parts.next()?.parse().ok()?;
        parts.next()?.parse::<u64>().ok()?;
        parts.next().is_none().then_some((major, minor))
    }
    let (Some((dmaj, dmin)), Some((maj, min))) = (parse(daemon), parse(PROTOCOL_VERSION)) else {
        return false;
    };
    dmaj == maj && (maj != 0 || dmin == min)
}

/// The reply to `devices.list`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct DevicesReply {
    /// Whether Logitech G HUB is running (it fights over the device, so the daemon refuses writes).
    pub ghub_running: bool,
    /// Devices known right now.
    pub devices: Vec<DeviceInfo>,
}

/// The reply to `device.onboard_profile`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OnboardReply {
    /// The device's profile directory.
    pub directory: Vec<ProfileSlot>,
    /// The profile that was read.
    pub profile: OnboardProfile,
}

/// A subscribable group of events.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Topic {
    /// Devices appearing and disappearing, and whether G HUB runs.
    Devices,
    /// Battery readings.
    Battery,
    /// Button presses (needs `device.spy` on).
    Buttons,
}

/// An event pushed to subscribers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Event {
    /// A device appeared (also sent for each known device as the `devices` snapshot).
    DeviceAdded {
        /// The device.
        device: DeviceInfo,
    },
    /// A device went away.
    DeviceRemoved {
        /// The device that went away.
        id: DeviceId,
    },
    /// G HUB started or stopped.
    GhubRunning {
        /// Whether G HUB is running now.
        running: bool,
    },
    /// A new battery reading.
    Battery {
        /// The device it is about.
        id: DeviceId,
        /// The reading.
        battery: Battery,
    },
    /// The set of pressed buttons changed.
    Buttons {
        /// The device the buttons are on.
        id: DeviceId,
        /// G numbers (1-based) of the buttons held down now.
        pressed: Vec<u8>,
    },
}

impl Event {
    /// The topic a subscriber must have selected to receive this event.
    pub fn topic(&self) -> Topic {
        match self {
            Event::DeviceAdded { .. } | Event::DeviceRemoved { .. } | Event::GhubRunning { .. } => {
                Topic::Devices
            }
            Event::Battery { .. } => Topic::Battery,
            Event::Buttons { .. } => Topic::Buttons,
        }
    }
}

/// Facts about the running daemon.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct DaemonInfo {
    /// Daemon build version.
    pub version: String,
    /// Protocol version the daemon speaks.
    pub protocol_version: String,
    /// Operating-system process id.
    pub pid: u32,
    /// Seconds since the daemon started.
    pub uptime_secs: u64,
}

/// Identifies a subscription: a JSON integer from 0 to 2^53 - 1 (so it is exact in JavaScript),
/// chosen at random by the daemon. `subscribe` returns it, every `event` notification carries it
/// in `params.subscription`, and `unsubscribe` takes it back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct SubscriptionId(#[schemars(range(max = 9_007_199_254_740_991u64))] pub u64);

impl SubscriptionId {
    /// The largest id the daemon hands out (2^53 - 1, JavaScript's `Number.MAX_SAFE_INTEGER`).
    pub const MAX: u64 = (1 << 53) - 1;
}

/// Application-defined JSON-RPC error codes.
#[repr(i32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorCode {
    /// The daemon is shutting down.
    ShuttingDown = -32001,
    /// A subscriber fell behind and events were dropped.
    Lagged = -32002,
    /// Unexpected daemon-side failure.
    Internal = -32003,
    /// Not available yet.
    NotAvailable = -32004,
    /// The daemon refused the request; the message says why.
    Refused = -32005,
    /// No device has that id.
    DeviceNotFound = -32006,
    /// The device is known but not reachable now (asleep, out of range).
    DeviceOffline = -32007,
    /// G HUB is running, so the daemon won't write to the device.
    GhubRunning = -32008,
    /// The device answered with a HID++ error.
    Hidpp = -32009,
}

impl ErrorCode {
    /// Every code, in numeric order (feeds the OpenRPC document).
    pub const ALL: [ErrorCode; 9] = [
        ErrorCode::ShuttingDown,
        ErrorCode::Lagged,
        ErrorCode::Internal,
        ErrorCode::NotAvailable,
        ErrorCode::Refused,
        ErrorCode::DeviceNotFound,
        ErrorCode::DeviceOffline,
        ErrorCode::GhubRunning,
        ErrorCode::Hidpp,
    ];

    /// The numeric JSON-RPC error code.
    pub fn code(self) -> i32 {
        self as i32
    }

    /// Stable name: the key under `components.errors` in the OpenRPC document.
    pub fn name(self) -> &'static str {
        match self {
            ErrorCode::ShuttingDown => "ShuttingDown",
            ErrorCode::Lagged => "Lagged",
            ErrorCode::Internal => "Internal",
            ErrorCode::NotAvailable => "NotAvailable",
            ErrorCode::Refused => "Refused",
            ErrorCode::DeviceNotFound => "DeviceNotFound",
            ErrorCode::DeviceOffline => "DeviceOffline",
            ErrorCode::GhubRunning => "GhubRunning",
            ErrorCode::Hidpp => "Hidpp",
        }
    }

    /// What the code means, for the OpenRPC document.
    pub fn description(self) -> &'static str {
        match self {
            ErrorCode::ShuttingDown => {
                "The daemon is shutting down. Ends open subscriptions; the connection closes next."
            }
            ErrorCode::Lagged => {
                "The subscriber fell behind and events were dropped. Ends the subscription; \
                 resubscribe for a fresh snapshot."
            }
            ErrorCode::Internal => "Unexpected daemon-side failure. Any method may return it.",
            ErrorCode::NotAvailable => "The method isn't available yet in this daemon.",
            ErrorCode::Refused => "The daemon refused the request; the message says why.",
            ErrorCode::DeviceNotFound => "No device has that id.",
            ErrorCode::DeviceOffline => "The device is known but not reachable now.",
            ErrorCode::GhubRunning => {
                "G HUB is running, so the daemon will not write to the device."
            }
            ErrorCode::Hidpp => "The device answered with a HID++ error.",
        }
    }

    /// Builds a JSON-RPC error object with this code.
    pub fn error(self, message: impl Into<String>) -> ErrorObjectOwned {
        ErrorObjectOwned::owned(self.code(), message.into(), None::<()>)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn event_json_shapes() {
        assert_eq!(
            serde_json::to_value(Event::Buttons {
                id: DeviceId::new(0x046d, 0xc539, 1),
                pressed: vec![4, 5]
            })
            .unwrap(),
            json!({"type":"buttons","id":"046d:c539/1","pressed":[4,5]})
        );
        assert_eq!(
            serde_json::to_value(Event::GhubRunning { running: true }).unwrap(),
            json!({"type":"ghub_running","running":true})
        );
        assert_eq!(
            serde_json::to_value(Topic::Devices).unwrap(),
            json!("devices")
        );
    }

    #[test]
    fn protocol_compatibility() {
        assert!(protocol_compatible("0.1.0"));
        assert!(protocol_compatible("0.1.3"));
        assert!(!protocol_compatible("0.2.0"));
        assert!(!protocol_compatible("1.1.0"));
        assert!(!protocol_compatible("garbage"));
    }

    #[test]
    fn event_topics() {
        assert_eq!(
            Event::GhubRunning { running: false }.topic(),
            Topic::Devices
        );
        assert_eq!(
            Event::Buttons {
                id: DeviceId::new(1, 2, 3),
                pressed: vec![]
            }
            .topic(),
            Topic::Buttons
        );
    }
}
