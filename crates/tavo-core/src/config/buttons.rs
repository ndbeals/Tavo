//! What a mouse button can do, and the macros it can run.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::config::{ProfileId, combo_text, media_name, parse_combo, parse_media};

/// Keyboard modifiers plus one key, written as text like `ctrl+shift+esc`.
/// `mods`: 1 Ctrl, 2 Shift, 4 Alt, 8 Win. `key`: HID keyboard usage, 0 for modifiers only.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(try_from = "String", into = "String")]
#[schemars(with = "String")]
pub struct KeyCombo {
    pub mods: u8,
    pub key: u8,
}

impl TryFrom<String> for KeyCombo {
    type Error = String;
    fn try_from(s: String) -> Result<Self, String> {
        parse_combo(&s)
    }
}

impl From<KeyCombo> for String {
    fn from(c: KeyCombo) -> String {
        combo_text(&c)
    }
}

/// A media key by consumer usage, written as its name.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(try_from = "String", into = "String")]
#[schemars(with = "String")]
pub struct Media(pub u16);

impl TryFrom<String> for Media {
    type Error = String;
    fn try_from(s: String) -> Result<Self, String> {
        parse_media(&s)
    }
}

impl From<Media> for String {
    fn from(m: Media) -> String {
        media_name(m).map_or_else(|| format!("0x{:04x}", m.0), str::to_string)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MouseButton {
    Left,
    Right,
    Middle,
    Back,
    Forward,
}

impl MouseButton {
    /// 1 (left) to 5 (forward).
    pub fn number(self) -> u8 {
        self as u8 + 1
    }

    pub fn from_number(n: u8) -> Option<MouseButton> {
        use MouseButton::*;
        [Left, Right, Middle, Back, Forward]
            .get(usize::from(n).checked_sub(1)?)
            .copied()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DpiAction {
    Shift,
    Next,
    Previous,
    Cycle,
    Default,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Tilt {
    Left,
    Right,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ProfileAction {
    Cycle,
    Previous,
    Select(ProfileId),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ButtonAction {
    Off,
    Mouse(MouseButton),
    Key(KeyCombo),
    Media(Media),
    Dpi(DpiAction),
    Profile(ProfileAction),
    Macro(String),
    Stop(String),
    Tilt(Tilt),
    GShift,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Step {
    Tap(KeyCombo),
    Down(KeyCombo),
    Up(KeyCombo),
    Wait(u16),
    Text(String),
    Click(MouseButton),
    Media(Media),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MacroDef {
    Once {
        steps: Vec<Step>,
    },
    WhileHeld {
        steps: Vec<Step>,
    },
    Toggle {
        steps: Vec<Step>,
    },
    Sequence {
        press: Vec<Step>,
        hold: Vec<Step>,
        release: Vec<Step>,
    },
}

/// How a button's binding runs, as `profile show` reports it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Route {
    Native,
    Software,
    NotOnboard,
}

/// `"g1"` to `"g16"` (any case) as 1 to 16.
pub fn button_number(name: &str) -> Option<u8> {
    let digits = name.strip_prefix(['g', 'G'])?;
    if !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok().filter(|n| (1..=16).contains(n))
}

/// The action as written in a config file: `"off"`, `key = "ctrl+c"`, `profile = { select = "cs2" }`.
pub fn action_text(a: &ButtonAction) -> String {
    fn toml(v: &serde_json::Value) -> String {
        match v {
            serde_json::Value::Object(map) => {
                let fields: Vec<_> = map
                    .iter()
                    .map(|(k, v)| format!("{k} = {}", toml(v)))
                    .collect();
                format!("{{ {} }}", fields.join(", "))
            }
            other => other.to_string(),
        }
    }
    match serde_json::to_value(a) {
        Ok(serde_json::Value::Object(map)) => map
            .iter()
            .map(|(k, v)| format!("{k} = {}", toml(v)))
            .collect::<Vec<_>>()
            .join(", "),
        Ok(v) => toml(&v),
        Err(_) => String::new(),
    }
}
