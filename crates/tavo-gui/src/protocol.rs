//! What the session and its connection (the fake daemon, later IPC) say to each other, and the
//! types IPC lacks: they live here until their daemon task moves them.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::SystemTime;

use tavo_core::config::{
    ActiveProfile, AppSettings, ButtonAction, Edit, MacroDef, ProfileId, Sourced,
};
use tavo_core::{Battery, DeviceId, DeviceInfo};
use tavo_ipc::{ConfigStatus, HistoryStatus, ProfileReply, ProfileSummary, SaveReply};

/// A request on its way out; its reply carries the same id.
#[derive(Debug, Clone, PartialEq)]
pub struct Envelope {
    pub id: u64,
    pub request: Request,
}

/// What the connection tells the session.
#[derive(Debug, Clone, PartialEq)]
pub enum Inbound {
    Link(LinkStatus),
    Update(Update),
    Reply {
        id: u64,
        result: Result<Reply, RequestError>,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub enum LinkStatus {
    Connecting,
    Connected,
    Stopped { reason: String },
    Failed { error: String, log_dir: PathBuf },
    Incompatible { daemon: String },
}

/// A new value for part of the mirrored state.
#[derive(Debug, Clone, PartialEq)]
pub enum Update {
    Devices(Vec<DeviceState>),
    Ghub(GhubState),
    Profiles(Box<Profiles>),
    Config(ConfigStatus),
    History(HistoryStatus),
    /// `None`: Start with Windows isn't this instance's to change.
    Autostart(Option<bool>),
    /// G numbers of the buttons held down now. The daemon's event carries no time, so the
    /// connection says when it heard it.
    Buttons {
        id: DeviceId,
        pressed: Vec<u8>,
        at: SystemTime,
    },
    WriteFailed(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Request {
    UseProfile(ProfileId),
    Edit(Edit),
    Undo,
    Redo,
    Rescan,
    StartDaemon,
    Change(Change),
    /// Writes the profile to its on-board slot: flash, so only after a confirm.
    SaveToMouse(ProfileId),
    SetAutostart(bool),
    ShutdownDaemon,
    /// Answered with [`Reply::Backups`].
    Backups,
    /// Puts a backup's files back, as one undo step.
    RestoreBackup(String),
    /// Forgets a device's learned battery curve.
    ResetBatteryHistory(DeviceId),
    /// Answered with [`Reply::Report`].
    Diagnostics,
    /// Closes G HUB's agent and tray app: only after a confirm.
    QuitGhub,
    /// The apps with a window now. Answered with [`Reply::Apps`].
    RunningApps,
    /// The games in the launchers' libraries. Answered with [`Reply::Games`].
    ScanGames,
    /// The button tester: while on, only left click reaches apps and presses keep coming.
    ButtonTest {
        id: DeviceId,
        on: bool,
    },
}

/// A change to the config, each one undo step. These become core `Edit` variants in D1.
#[derive(Debug, Clone, PartialEq)]
pub enum Change {
    /// A `None` inside a setting inherits it again.
    SetMouse {
        profile: ProfileId,
        mouse: String,
        settings: Vec<MouseSetting>,
    },
    SetMacro {
        profile: ProfileId,
        name: String,
        def: Option<MacroDef>,
    },
    RenameMacro {
        profile: ProfileId,
        from: String,
        to: String,
    },
    RenameProfile {
        profile: ProfileId,
        name: String,
    },
    SetParent {
        profile: ProfileId,
        parent: ProfileId,
    },
    DeleteProfile {
        profile: ProfileId,
    },
    SetAutoSwitch {
        profile: ProfileId,
        enabled: bool,
    },
    /// Like `Edit::Pin`; `None` unlocks.
    SetLightingLock {
        profile: Option<ProfileId>,
    },
    SetOnboardSlot {
        profile: ProfileId,
        slot: Option<u8>,
    },
    LinkApp {
        profile: ProfileId,
        app: String,
        when: LinkWhen,
    },
    SetLinkWhen {
        profile: ProfileId,
        app: String,
        when: LinkWhen,
    },
    MoveMacro {
        name: String,
        from: ProfileId,
        to: ProfileId,
    },
    CreateProfiles {
        profiles: Vec<NewProfile>,
    },
    SetSettings(Box<Settings>),
}

#[derive(Debug, Clone, PartialEq)]
pub enum MouseSetting {
    LightingOff(Option<bool>),
    DpiStage {
        stage: u8,
        dpi: Option<u16>,
    },
    DefaultStage(Option<u8>),
    Shift(Option<u16>),
    ReportRate(Option<u16>),
    Lighting {
        zone: String,
        lighting: Option<ZoneLighting>,
    },
    Button {
        button: u8,
        gshift: bool,
        action: Option<ButtonAction>,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct NewProfile {
    pub id: ProfileId,
    pub name: String,
    pub parent: ProfileId,
    pub apps: Vec<String>,
}

/// When an app link switches to its profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkWhen {
    Focus,
    Running,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ZoneLighting {
    pub effect: Effect,
    pub rgb: [u8; 3],
    pub period_ms: u16,
    pub brightness: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effect {
    Off,
    Fixed,
    Cycle,
    Breathing,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Reply {
    Done,
    /// The description of the step undone or redone; `None` when there was none.
    Stepped(Option<String>),
    Saved(SaveReply),
    /// Newest first.
    Backups(Vec<Backup>),
    Report(String),
    Apps(Vec<RunningApp>),
    Games(Vec<Game>),
}

/// An installed game, as a scan finds it.
#[derive(Debug, Clone, PartialEq)]
pub struct Game {
    pub name: String,
    /// Its install folder.
    pub dir: PathBuf,
    pub store: Store,
    /// The profile that already links it.
    pub profile: Option<ProfileId>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Store {
    Steam,
    Epic,
    Gog,
    Xbox,
}

/// A running app, as the add-app dialog lists it.
#[derive(Debug, Clone, PartialEq)]
pub struct RunningApp {
    /// Its file name.
    pub name: String,
    pub path: PathBuf,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RequestError {
    pub message: String,
    /// The daemon's JSON-RPC error code, or the connection's own for a request it never sent.
    /// `None`: sent and never answered, so it may have been done.
    pub code: Option<i32>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DeviceState {
    pub info: DeviceInfo,
    pub kind: DeviceKind,
    pub presence: Presence,
    pub battery: Option<BatteryReading>,
    /// The DPI in effect now.
    pub dpi: Option<u16>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceKind {
    Mouse,
    Keyboard,
    Headset,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Presence {
    Connected,
    Asleep,
    Offline { last_seen: SystemTime },
}

#[derive(Debug, Clone, PartialEq)]
pub struct BatteryReading {
    pub battery: Battery,
    pub read_at: SystemTime,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub enum GhubState {
    #[default]
    NotRunning,
    Running,
    QuitFailed(String),
    Restarted,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Profiles {
    /// Every profile, by id.
    pub list: Vec<ProfileSummary>,
    pub active: ActiveProfile,
    /// The app behind the active profile.
    pub active_app: Option<String>,
    pub settings: Settings,
    /// Every profile's settings, by id.
    pub details: BTreeMap<ProfileId, ProfileDetail>,
}

/// One profile in full.
#[derive(Debug, Clone, PartialEq)]
pub struct ProfileDetail {
    /// As `profile.get` gives it: resolved, routes, on-board state.
    pub reply: ProfileReply,
    /// By zone key. Resolved without the app-wide lock: pages edit the profile's own.
    pub lighting: BTreeMap<String, Sourced<ZoneLighting>>,
    /// Another profile's app-wide lock that `lighting` and `lighting_off` are resolved under: they
    /// are that profile's, not this one's to edit. `None` once the daemon gives unlocked values (D5).
    pub lighting_locked_by: Option<ProfileId>,
    /// "Disable lighting in this profile".
    pub lighting_off: Option<Sourced<bool>>,
    /// The "while running" links; the "in focus" ones are the summary's `apps`.
    pub running_apps: Vec<String>,
    /// When its on-board slot was last saved.
    pub saved_at: Option<SystemTime>,
}

/// One config backup.
#[derive(Debug, Clone, PartialEq)]
pub struct Backup {
    pub name: String,
    pub taken: SystemTime,
    pub settings: bool,
    pub profiles: u32,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Settings {
    pub app: AppSettings,
    pub daemon: DaemonSettings,
    pub gui: GuiSettings,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GuiSettings {
    pub device_switcher: DeviceSwitcher,
    pub theme: String,
    pub icons: IconStyle,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IconStyle {
    Material,
    Lucide,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceSwitcher {
    Automatic,
    Rail,
    Dropdown,
}

/// What a profile switch does to the DPI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DpiOnSwitch {
    JumpToDefault,
    KeepStage,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DaemonSettings {
    pub switch_delay_ms: u32,
    pub never_switch_apps: Vec<String>,
    pub dpi_on_switch: DpiOnSwitch,
    pub battery_warn_percent: u8,
    pub battery_poll_minutes: u16,
    pub quit_ghub_on_start: bool,
    pub dpi_lights: bool,
    pub lights_off_on_lock: bool,
    pub backup_minutes: u16,
    pub backup_keep: u16,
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
