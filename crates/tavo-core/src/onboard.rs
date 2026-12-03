use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OnboardProfile {
    pub sector: u16,
    pub name: String,
    pub report_rate_hz: u16,
    pub dpi_stages: Vec<u16>,
    pub default_stage: u8,
    pub shift_stage: u8,
    pub buttons: Vec<ButtonBinding>,
    pub crc_ok: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ButtonBinding {
    /// G number, 1-based.
    pub button: u8,
    pub binding: Binding,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Binding {
    MouseButton { n: u8 },
    Key { modifiers: u8, key: u8 },
    Consumer { usage: u16 },
    Special { action: SpecialAction },
    Macro { sector: u16, offset: u16 },
    StopMacro { sector: u16, offset: u16 },
    StopAllMacros,
    Disabled,
    Unknown { bytes: [u8; 4] },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SpecialAction {
    NoOp,
    TiltLeft,
    TiltRight,
    NextDpi,
    PreviousDpi,
    CycleDpi,
    DefaultDpi,
    DpiShift,
    NextProfile,
    PreviousProfile,
    CycleProfile,
    GShift,
    BatteryIndicator,
    EnableProfile,
    PerformanceSwitch,
    Host,
    ScrollDown,
    ScrollUp,
    Other(u8),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ProfileSlot {
    pub sector: u16,
    pub enabled: bool,
}
