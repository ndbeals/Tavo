//! Wire types for the daemon IPC.

use jsonrpsee::types::ErrorObjectOwned;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::SystemTime;

use tavo_core::config::{
    ActiveProfile, ButtonAction, ProfileId, Resolved, Route, Settings, Sourced,
};
use tavo_core::{
    Battery, DeviceId, DeviceInfo, DeviceKind, Lighting, OnboardDiff, OnboardProfile, Presence,
    ProfileSlot,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Protocol version spoken by this build, `major.minor.patch`.
pub const PROTOCOL_VERSION: &str = "0.3.0";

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
    /// Whether the running G HUB was started again by its updater after `ghub.quit`.
    pub ghub_restarted: bool,
    /// Devices seen since the daemon started: the mice it has open, then the rest.
    pub devices: Vec<DeviceEntry>,
}

/// One device, as `devices.list` shows it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct DeviceEntry {
    /// What it is and can do; a device that isn't a mouse has no capabilities listed.
    #[serde(flatten)]
    pub info: DeviceInfo,
    /// What kind of device it is.
    pub kind: DeviceKind,
    /// Whether it can be reached.
    pub presence: Presence,
}

/// The reply to `device.onboard_profile`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OnboardReply {
    /// The device's profile directory.
    pub directory: Vec<ProfileSlot>,
    /// The profile that was read.
    pub profile: OnboardProfile,
}

/// One profile, as `profiles.list` shows it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ProfileSummary {
    /// The profile's id, which is also its file name.
    pub id: ProfileId,
    /// The name it's shown with.
    pub name: String,
    /// The profile it inherits from; `default` when none is set.
    pub parent: Option<ProfileId>,
    /// It inherits from nothing, not even `default`.
    #[serde(default)]
    pub standalone: bool,
    /// The apps that switch to it when they have focus.
    pub apps: Vec<String>,
    /// The apps that switch to it while they run.
    pub running_apps: Vec<String>,
    /// Whether its apps switch to it.
    pub auto_switch: bool,
    /// Its on-board slot (`default` is slot 1) and whether the mouse holds what it would save;
    /// `None` for a host-mode profile.
    pub onboard: Option<OnboardStatus>,
}

/// A profile's on-board slot and how what the mouse holds there compares with the profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct OnboardStatus {
    /// The slot, 1 to 5.
    pub slot: u8,
    /// Whether the slot holds what `profile.save` would write now.
    pub state: OnboardState,
    /// When the slot was last saved, in unix seconds; absent when no backup says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub saved_at: Option<u64>,
}

/// How a slot on the mouse compares with the profile saved to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum OnboardState {
    /// The slot holds what saving the profile would write.
    Saved,
    /// The slot holds something else: save the profile to update it.
    OutOfDate,
    /// No connected mouse with on-board profiles could be read, or the profile can't be compiled.
    Unknown,
}

/// The reply to `profile.get`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ProfileReply {
    /// The profile's settings merged over its parents, each with the profile it came from.
    pub resolved: Resolved,
    /// How each set button runs, by mouse model key, then button name (`g4`; G-Shift ones `gshift.g4`).
    pub routes: BTreeMap<String, BTreeMap<String, Route>>,
    /// Its on-board slot and state; `None` for a host-mode profile.
    pub onboard: Option<OnboardStatus>,
    /// What each button does when no profile sets it: the mouse's own slot 1, by mouse model key,
    /// then button name (`g7`). A button holding a firmware macro, or with slot 1 unread, is absent.
    #[serde(default)]
    pub mouse_defaults: BTreeMap<String, BTreeMap<String, ButtonAction>>,
    /// What each button did as the mouse left the factory, from the mouse's ROM profile, in the
    /// shape of `mouse_defaults`. A button with no action we can run is absent, and so is every
    /// button when the ROM can't be read.
    #[serde(default)]
    pub factory_defaults: BTreeMap<String, BTreeMap<String, ButtonAction>>,
    /// Its own and inherited lighting by mouse model key, without the app-wide lighting lock that
    /// `resolved` applies.
    pub unlocked_lighting: BTreeMap<String, MouseLighting>,
    /// What its on-board slot holds against what saving would write; `None` without a slot or a mouse.
    #[serde(default)]
    pub onboard_diff: Option<OnboardDiff>,
}

/// One mouse model's resolved lighting.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MouseLighting {
    /// By zone key.
    pub zones: BTreeMap<String, Sourced<Lighting>>,
    /// Whether every zone is to be off.
    pub off: Option<Sourced<bool>>,
}

/// The reply to `profile.save`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SaveReply {
    /// The flash sectors written, in order (0 is the profile directory).
    pub sectors: Vec<u16>,
    /// A backup file of each sector's old contents, in the same order.
    pub backups: Vec<String>,
    /// What didn't go to the mouse as set, in plain words.
    pub warnings: Vec<String>,
}

/// One config backup: the copy of one file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Backup {
    /// What `config.restore` takes.
    pub name: String,
    /// When it was made.
    pub taken: SystemTime,
    /// Whether it holds the settings.
    pub settings: bool,
    /// How many profiles it holds.
    pub profiles: u32,
}

/// A running app, as `apps.running` lists it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RunningApp {
    /// Its file name.
    pub name: String,
    /// Its executable.
    pub path: PathBuf,
}

/// An installed game, as `games.scan` finds it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Game {
    /// What the store calls it.
    pub name: String,
    /// Its install folder.
    pub dir: PathBuf,
    /// The store that lists it.
    pub store: Store,
    /// The profile that already links it.
    pub profile: Option<ProfileId>,
}

/// A game store.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Store {
    /// Steam.
    Steam,
    /// The Epic Games Launcher.
    Epic,
    /// GOG Galaxy.
    Gog,
    /// The Xbox app.
    Xbox,
}

/// The reply to `profiles.list`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ProfilesReply {
    /// Every profile, by id.
    pub profiles: Vec<ProfileSummary>,
    /// The profile active now, and why.
    pub active: ActiveProfile,
    /// The app-wide settings.
    pub settings: Settings,
    /// Whether there is something to undo or redo.
    pub history: HistoryStatus,
}

/// A subscribable group of events.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Topic {
    /// Devices appearing and disappearing, and whether G HUB runs.
    Devices,
    /// Battery readings.
    Battery,
    /// Button presses (reported whenever the daemon has the mouse), and macros starting and
    /// stopping.
    Buttons,
    /// The active profile, the config's problems and changes, and the undo history.
    Profiles,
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
        /// Whether its updater started it again within a minute of `ghub.quit`.
        restarted: bool,
    },
    /// A new battery reading.
    Battery {
        /// The device it is about.
        id: DeviceId,
        /// The reading.
        battery: Battery,
        /// When it was read.
        read_at: SystemTime,
    },
    /// A device fell asleep, woke or went offline; also sent when a device that isn't a mouse
    /// appears (a mouse that appears has `device_added`).
    Presence {
        /// The device it is about.
        id: DeviceId,
        /// What holds now.
        presence: Presence,
    },
    /// The daemon changed a mouse's DPI.
    Dpi {
        /// The device it is about.
        id: DeviceId,
        /// The DPI now in effect.
        dpi: u16,
    },
    /// A setting couldn't be written to a mouse and won't be tried again, or has failed three
    /// retries.
    WriteFailed {
        /// The device it is about.
        id: DeviceId,
        /// What was being set, in plain words.
        what: String,
    },
    /// The set of pressed buttons changed.
    Buttons {
        /// The device the buttons are on.
        id: DeviceId,
        /// G numbers (1-based) of the buttons held down now.
        pressed: Vec<u8>,
    },
    /// A macro started or stopped.
    Macro {
        /// The device whose button started it.
        id: DeviceId,
        /// The macro's name.
        name: String,
        /// Whether it runs now.
        running: bool,
    },
    /// Another profile became active, or the same one for another reason.
    ActiveProfile {
        /// The profile active now, and why.
        active: ActiveProfile,
        /// The file name of the app behind it, when `active`'s reason is that app.
        app: Option<String>,
    },
    /// The config's problems changed (also sent as the `profiles` snapshot).
    ConfigProblems {
        /// What `config.problems` returns now.
        status: ConfigStatus,
    },
    /// A profile or a setting changed, by an edit or by hand, or the daemon read a mouse's flash
    /// (which fills in what unset buttons do): read the profiles again (also sent as the `profiles`
    /// snapshot).
    ConfigChanged,
    /// Whether there is something to undo or redo changed (also sent as the `profiles` snapshot).
    History {
        /// What holds now.
        status: HistoryStatus,
    },
}

impl Event {
    /// The topic a subscriber must have selected to receive this event.
    pub fn topic(&self) -> Topic {
        match self {
            Event::DeviceAdded { .. }
            | Event::DeviceRemoved { .. }
            | Event::GhubRunning { .. }
            | Event::Presence { .. }
            | Event::Dpi { .. }
            | Event::WriteFailed { .. } => Topic::Devices,
            Event::Battery { .. } => Topic::Battery,
            Event::Buttons { .. } | Event::Macro { .. } => Topic::Buttons,
            Event::ActiveProfile { .. }
            | Event::ConfigProblems { .. }
            | Event::ConfigChanged
            | Event::History { .. } => Topic::Profiles,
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
    /// Whether the daemon runs as administrator (only then can its typing reach admin apps).
    pub elevated: bool,
}

/// What the config files look like right now.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ConfigStatus {
    /// The config folder: `settings.toml` and the profiles' files in `profiles`.
    pub config_dir: String,
    /// Problems that aren't about one file's contents: a missing folder, a file in `profiles` that
    /// isn't a profile's, a profile file that couldn't be created.
    pub problems: Vec<String>,
    /// Each config file, in the order: settings, then the profiles' by id.
    pub files: Vec<ConfigFileStatus>,
}

/// The state of one config file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ConfigFileStatus {
    /// The file's full path.
    pub path: String,
    /// Everything wrong with it, by position. Empty if it's fine.
    pub diagnostics: Vec<ConfigDiagnostic>,
    /// Whether changes to this file are refused for now: it has an error, can't be read, or the
    /// folder it's in isn't there.
    pub edits_refused: bool,
    /// Whether a change made in the app hasn't been saved to the file yet.
    pub unsaved_changes: bool,
}

/// One problem in a config file. A message never includes anything from the file's contents.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ConfigDiagnostic {
    /// Whether the file can still be used.
    pub severity: ConfigSeverity,
    /// The line, starting at 1.
    pub line: u32,
    /// The column in characters, starting at 1.
    pub column: u32,
    /// The setting it's about, such as `lighting.logo`. Empty for the whole file or for text that
    /// isn't valid TOML.
    pub path: String,
    /// What's wrong, in plain words.
    pub message: String,
}

/// How serious a [`ConfigDiagnostic`] is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ConfigSeverity {
    /// The file can't be used.
    Error,
    /// The file is used, but something is probably not as intended.
    Warning,
}

/// Whether there is something to undo or redo.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct HistoryStatus {
    /// There is a change to undo.
    pub can_undo: bool,
    /// There is an undone change to redo.
    pub can_redo: bool,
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
        let entry = DeviceEntry {
            info: DeviceInfo {
                id: DeviceId::new(0x046d, 0xc539, 2),
                name: "Keyboard".into(),
                link: tavo_core::Link::Wired,
                protocol: (4, 2),
                capabilities: Default::default(),
            },
            kind: DeviceKind::Keyboard,
            presence: Presence::Connected,
        };
        let json = serde_json::to_value(&entry).unwrap();
        assert_eq!(
            (&json["name"], &json["kind"]),
            (&json!("Keyboard"), &json!("keyboard"))
        );
        assert_eq!(serde_json::from_value::<DeviceEntry>(json).unwrap(), entry);
        assert_eq!(
            serde_json::to_value(Event::GhubRunning {
                running: true,
                restarted: false
            })
            .unwrap(),
            json!({"type":"ghub_running","running":true,"restarted":false})
        );
        assert_eq!(
            serde_json::to_value(Topic::Devices).unwrap(),
            json!("devices")
        );
    }

    #[test]
    fn reply_json_shapes() {
        let status = OnboardStatus {
            slot: 3,
            state: OnboardState::OutOfDate,
            saved_at: None,
        };
        assert_eq!(
            serde_json::to_value(status).unwrap(),
            json!({"slot": 3, "state": "out_of_date"})
        );
        let save = SaveReply {
            sectors: vec![7, 3, 0],
            backups: vec!["b".into()],
            warnings: vec![],
        };
        assert_eq!(
            serde_json::to_value(save).unwrap(),
            json!({"sectors": [7, 3, 0], "backups": ["b"], "warnings": []})
        );
    }

    #[test]
    fn protocol_compatibility() {
        assert!(protocol_compatible("0.3.0"));
        assert!(protocol_compatible("0.3.3"));
        assert!(!protocol_compatible("0.2.0"));
        assert!(!protocol_compatible("1.1.0"));
        assert!(!protocol_compatible("garbage"));
    }

    #[test]
    fn event_topics() {
        assert_eq!(
            Event::GhubRunning {
                running: false,
                restarted: false
            }
            .topic(),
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
        assert_eq!(
            Event::Macro {
                id: DeviceId::new(1, 2, 3),
                name: "spray".into(),
                running: true
            }
            .topic(),
            Topic::Buttons
        );
    }
}
