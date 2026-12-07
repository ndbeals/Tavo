//! The changes a client can ask the daemon to make to profiles and settings.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{ButtonAction, MacroDef, ProfileId, Settings};

/// One change, and one undo step.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Edit {
    /// What a client changed in `settings.toml`: only the values that differ between `from`, the
    /// settings it started on, and `settings` are written, so a stale copy undoes nothing.
    SetSettings {
        from: Box<Settings>,
        settings: Box<Settings>,
    },
    /// `None` unpins.
    Pin {
        profile: Option<ProfileId>,
    },
    LinkApp {
        profile: ProfileId,
        app: String,
        #[serde(default)]
        when: LinkWhen,
    },
    /// Takes the link out of both lists.
    UnlinkApp {
        profile: ProfileId,
        app: String,
    },
    /// Moves a link to the other list.
    SetLinkWhen {
        profile: ProfileId,
        app: String,
        when: LinkWhen,
    },
    CreateProfile {
        id: ProfileId,
        name: Option<String>,
        parent: Option<ProfileId>,
    },
    CreateProfiles {
        profiles: Vec<NewProfile>,
    },
    /// Its children move up to its parent.
    DeleteProfile {
        profile: ProfileId,
    },
    RenameProfile {
        profile: ProfileId,
        name: String,
    },
    /// Under `parent`; a standalone profile stops being one.
    SetParent {
        profile: ProfileId,
        parent: ProfileId,
    },
    /// Inherits from nothing, not even `default`.
    MakeStandalone {
        profile: ProfileId,
    },
    SetAutoSwitch {
        profile: ProfileId,
        enabled: bool,
    },
    SetOnboardSlot {
        profile: ProfileId,
        slot: Option<u8>,
    },
    /// `None` unlocks.
    SetLightingLock {
        profile: Option<ProfileId>,
    },
    /// A `None` inside a setting inherits it again. The settings are one step together.
    SetMouse {
        profile: ProfileId,
        mouse: String,
        settings: Vec<MouseSetting>,
    },
    /// The whole definition; `None` removes the macro.
    SetMacro {
        profile: ProfileId,
        name: String,
        def: Option<MacroDef>,
    },
    /// The bindings that ran this definition run it by its new name.
    RenameMacro {
        profile: ProfileId,
        from: String,
        to: String,
    },
    MoveMacro {
        name: String,
        from: ProfileId,
        to: ProfileId,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct NewProfile {
    pub id: ProfileId,
    pub name: String,
    pub parent: ProfileId,
    pub apps: Vec<String>,
}

/// When an app link switches to its profile.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LinkWhen {
    /// While the app has focus.
    #[default]
    Focus,
    /// While the app runs.
    Running,
}

/// A zone's lighting as a client sets it: an effect uses only the fields it has.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ZoneLighting {
    pub effect: Effect,
    pub rgb: [u8; 3],
    pub period_ms: u16,
    pub brightness: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Effect {
    Off,
    Fixed,
    Cycle,
    Breathing,
}
