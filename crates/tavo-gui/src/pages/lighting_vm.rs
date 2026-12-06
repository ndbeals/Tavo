//! The Lighting page's pure parts: colours and typed values, a zone's name and effects, and which
//! fields an effect has.

use gpui_kit::{Hsla, Rgba, rgb};

use crate::model::{LightingEffect, LightingZone};
use crate::protocol::{Effect, ZoneLighting};

/// The preset swatches, in screen 14's order. Data, not theme colours.
pub const PRESETS: [[u8; 3]; 8] = [
    [0xFF, 0x6B, 0x6B],
    [0x7A, 0xA2, 0xF7],
    [0x2A, 0xC3, 0xDE],
    [0x9E, 0xCE, 0x6A],
    [0xE0, 0xAF, 0x68],
    [0xBB, 0x9A, 0xF7],
    [0xF7, 0x76, 0x8E],
    [0xC0, 0xCA, 0xF5],
];

/// "#FF6B6B" or "ff6b6b"; anything else is `None`.
pub fn parse_rgb(text: &str) -> Option<[u8; 3]> {
    let text = text.trim();
    let digits = text.strip_prefix('#').unwrap_or(text);
    // `from_str_radix` alone would take a sign.
    if digits.len() != 6 || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let [_, r, g, b] = u32::from_str_radix(digits, 16).ok()?.to_be_bytes();
    Some([r, g, b])
}

pub fn hex_text([r, g, b]: [u8; 3]) -> String {
    format!("#{r:02X}{g:02X}{b:02X}")
}

/// A colour as the kit's picker holds it.
pub fn hsla_of([r, g, b]: [u8; 3]) -> Hsla {
    rgb(u32::from_be_bytes([0, r, g, b])).into()
}

/// The picker's colour as stored: its alpha is dropped, the mouse has none.
pub fn rgb_of(colour: Hsla) -> [u8; 3] {
    let Rgba { r, g, b, .. } = colour.into();
    [r, g, b].map(|c| (c.clamp(0., 1.) * 255.).round() as u8)
}

/// A typed period in ms, held to 500–20000 (screen 14's bounds); `None` if it isn't a number.
pub fn accept_period(text: &str) -> Option<u16> {
    let ms: u32 = text.trim().parse().ok()?;
    u16::try_from(ms.clamp(500, 20_000)).ok()
}

/// A zone's card title, from its key.
pub fn zone_title(key: &str) -> &str {
    match key {
        "logo" => "Logo",
        "primary" => "DPI indicator",
        other => other,
    }
}

/// The effects the zone lists, in the lighting's own order.
pub fn zone_effects(zone: &LightingZone) -> Vec<Effect> {
    [
        (LightingEffect::Off, Effect::Off),
        (LightingEffect::Fixed, Effect::Fixed),
        (LightingEffect::Cycle, Effect::Cycle),
        (LightingEffect::Breathing, Effect::Breathing),
    ]
    .into_iter()
    .filter(|(listed, _)| zone.effects.contains(listed))
    .map(|(_, effect)| effect)
    .collect()
}

pub fn effect_label(effect: Effect) -> &'static str {
    match effect {
        Effect::Off => "Off",
        Effect::Fixed => "Fixed",
        Effect::Cycle => "Cycle",
        Effect::Breathing => "Breathing",
    }
}

/// The fields an effect has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fields {
    pub colour: bool,
    pub period: bool,
    pub brightness: bool,
}

pub fn fields_for(effect: Effect) -> Fields {
    let (colour, period, brightness) = match effect {
        Effect::Off => (false, false, false),
        Effect::Fixed => (true, false, false),
        Effect::Cycle => (false, true, true),
        Effect::Breathing => (true, true, true),
    };
    Fields {
        colour,
        period,
        brightness,
    }
}

/// `current` turned to `effect`. What the new effect needs and the old one left empty is filled,
/// so a switch never sends a black colour or no period.
pub fn with_effect(current: Option<ZoneLighting>, effect: Effect) -> ZoneLighting {
    let mut lighting = current.unwrap_or(ZoneLighting {
        effect,
        rgb: [0; 3],
        period_ms: 0,
        brightness: 100,
    });
    lighting.effect = effect;
    let fields = fields_for(effect);
    if fields.colour && lighting.rgb == [0; 3] {
        lighting.rgb = PRESETS[0];
    }
    if fields.period && lighting.period_ms == 0 {
        lighting.period_ms = match effect {
            Effect::Cycle => 10_000,
            _ => 4_000,
        };
    }
    lighting
}

/// The colour the drawing lights a zone in; `None` is unlit. A cycle has no one colour, so it
/// draws in the third preset.
pub fn drawn_colour(lighting: &ZoneLighting) -> Option<[u8; 3]> {
    match lighting.effect {
        Effect::Off => None,
        Effect::Cycle => Some(PRESETS[2]),
        Effect::Fixed | Effect::Breathing => Some(lighting.rgb),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ZoneLocation;

    #[test]
    fn hex_field_parses() {
        assert_eq!(parse_rgb("#FF6B6B"), Some([255, 107, 107]));
        assert_eq!(parse_rgb("ff6b6b"), Some([255, 107, 107]));
        for bad in ["#GG0000", "#FFF", "", "#+FFFFF", "#FF6B6B00"] {
            assert_eq!(parse_rgb(bad), None, "{bad}");
        }
        assert_eq!(hex_text([255, 107, 7]), "#FF6B07");
    }

    #[test]
    fn fields_per_effect() {
        let has = |effect| {
            let f = fields_for(effect);
            (f.colour, f.period, f.brightness)
        };
        assert_eq!(has(Effect::Off), (false, false, false));
        assert_eq!(has(Effect::Fixed), (true, false, false));
        assert_eq!(has(Effect::Cycle), (false, true, true));
        assert_eq!(has(Effect::Breathing), (true, true, true));
    }

    #[test]
    fn typed_period_is_held_to_its_bounds() {
        assert_eq!(accept_period("4000"), Some(4000));
        assert_eq!(accept_period("1"), Some(500));
        assert_eq!(accept_period("999999"), Some(20_000));
        assert_eq!(accept_period("fast"), None);
        assert_eq!(accept_period(""), None);
    }

    #[test]
    fn switching_effect_fills_what_is_missing() {
        // As `desktop`'s logo is: off, black, no period.
        let off = with_effect(None, Effect::Off);
        let breathing = with_effect(Some(off), Effect::Breathing);
        assert_eq!(
            (breathing.rgb, breathing.period_ms, breathing.brightness),
            (PRESETS[0], 4000, 100)
        );
        assert_eq!(with_effect(Some(off), Effect::Cycle).period_ms, 10_000);
        // What is set stays.
        let kept = with_effect(Some(breathing), Effect::Cycle);
        assert_eq!((kept.rgb, kept.period_ms), (PRESETS[0], 4000));
    }

    #[test]
    fn colours_survive_the_picker() {
        let steps = || (0..=255u8).step_by(17);
        let grid = steps().flat_map(|r| steps().flat_map(move |g| steps().map(move |b| [r, g, b])));
        for rgb in PRESETS.into_iter().chain(grid) {
            assert_eq!(rgb_of(hsla_of(rgb)), rgb, "{}", hex_text(rgb));
        }
    }

    #[test]
    fn zones_offer_only_their_effects() {
        let zone = LightingZone {
            index: 0,
            location: ZoneLocation::Primary,
            effects: vec![
                LightingEffect::Cycle,
                LightingEffect::Other(9),
                LightingEffect::Off,
            ],
        };
        assert_eq!(zone_effects(&zone), [Effect::Off, Effect::Cycle]);
        assert_eq!(zone_title("logo"), "Logo");
        assert_eq!(zone_title("primary"), "DPI indicator");
        assert_eq!(zone_title("zone-3"), "zone-3");
        assert_eq!(
            drawn_colour(&with_effect(None, Effect::Cycle)),
            Some(PRESETS[2])
        );
        assert_eq!(drawn_colour(&with_effect(None, Effect::Off)), None);
    }
}
