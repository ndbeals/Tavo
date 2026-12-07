use std::ops::RangeInclusive;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::LightingEffect;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Lighting {
    Off,
    Fixed {
        rgb: [u8; 3],
        /// Left out, it's full. The mouse has no byte for it: the colour is dimmed when sent.
        #[serde(default = "full")]
        brightness: u8,
    },
    /// Through all the colours, once every `period_ms`.
    Cycle {
        period_ms: u16,
        brightness: u8,
    },
    /// One colour fading in and out. Stored, but not sent to a mouse: its bytes aren't known.
    Breathing {
        rgb: [u8; 3],
        period_ms: u16,
        brightness: u8,
    },
}

/// The periods an effect can have, in milliseconds.
pub const LIGHTING_PERIOD_MS: RangeInclusive<u16> = 500..=20_000;
/// The brightness an effect can have, in percent. `off` is how a light goes out.
pub const LIGHTING_BRIGHTNESS: RangeInclusive<u8> = 1..=100;
/// What a `fixed` light has when no brightness is given.
pub const LIGHTING_FULL: u8 = 100;

fn full() -> u8 {
    LIGHTING_FULL
}

impl Lighting {
    /// The effect a zone needs to have to show this.
    pub fn effect(&self) -> LightingEffect {
        match self {
            Lighting::Off => LightingEffect::Off,
            Lighting::Fixed { .. } => LightingEffect::Fixed,
            Lighting::Cycle { .. } => LightingEffect::Cycle,
            Lighting::Breathing { .. } => LightingEffect::Breathing,
        }
    }

    /// Refuses a period or brightness outside its range.
    pub fn check(&self) -> Result<(), String> {
        let (period_ms, brightness) = match *self {
            Lighting::Off => return Ok(()),
            Lighting::Fixed { brightness, .. } => {
                return match LIGHTING_BRIGHTNESS.contains(&brightness) {
                    true => Ok(()),
                    false => Err(format!("a brightness of {brightness} % isn't 1 to 100")),
                };
            }
            Lighting::Cycle {
                period_ms,
                brightness,
            }
            | Lighting::Breathing {
                period_ms,
                brightness,
                ..
            } => (period_ms, brightness),
        };
        if !LIGHTING_PERIOD_MS.contains(&period_ms) {
            return Err(format!("a period of {period_ms} ms isn't 500 to 20000"));
        }
        if !LIGHTING_BRIGHTNESS.contains(&brightness) {
            return Err(format!("a brightness of {brightness} % isn't 1 to 100"));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    Onboard,
    Host,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Battery {
    pub millivolts: u16,
    pub status: ChargeStatus,
    pub critical: bool,
    pub percent: Option<u8>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ChargeStatus {
    Discharging,
    Charging,
    Full,
    NotCharging,
    Unknown,
}
