//! Builds a [`Palette`] from the `colors` object of a theme file. No files, no windows.
//!
//! Priority per field: `tavo.<field>`, then its gpui-kit slot, then a derivation from another
//! field, then the base palette.

use gpui_kit::Hsla;
use gpui_kit::component::try_parse_color;
use serde_json::{Map, Value};

use super::palette::{FIELDS, Palette};

/// A key in a theme's `colors` that was skipped.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeyProblem {
    /// An `tavo.` key that names no palette field.
    Unknown(String),
    /// Not a colour the kit can read.
    BadColor { key: String, value: String },
}

const PREFIX: &str = "tavo.";

/// The gpui-kit key that sets each field that has one.
const KIT_SLOTS: &[(&str, &str)] = &[
    ("background", "background"),
    ("frame", "title_bar.background"),
    ("border", "border"),
    ("panel", "secondary.background"),
    ("panel_hover", "secondary.hover.background"),
    ("selected", "accent.background"),
    ("strong_border", "window.border"),
    ("scroll_thumb", "scrollbar.thumb.background"),
    ("text", "foreground"),
    ("muted_text", "muted.foreground"),
    ("list_text", "sidebar.foreground"),
    ("accent", "primary.background"),
    ("on_accent", "primary.foreground"),
    ("accent_tint", "list.active.background"),
    ("green", "base.green"),
    ("yellow", "base.yellow"),
    ("red", "base.red"),
    ("cyan", "base.cyan"),
    ("accent_hover", "primary.hover.background"),
    ("accent_pressed", "primary.active.background"),
    ("red_hover", "danger.hover.background"),
    ("red_pressed", "danger.active.background"),
    ("overlay", "overlay"),
];

/// (field, the field it follows when unset, the alpha it takes; `None` keeps the source's).
const DERIVED: &[(&str, &str, Option<u8>)] = &[
    ("accent_tint", "accent", Some(0x22)),
    ("accent_hover", "accent", Some(0xe6)),
    ("accent_pressed", "accent", Some(0xcc)),
    ("red_hover", "red", Some(0xe6)),
    ("red_pressed", "red", Some(0xcc)),
    ("success_tint", "green", Some(0x22)),
    ("warning_tint", "yellow", Some(0x22)),
    ("danger_tint", "red", Some(0x22)),
    ("banner_background", "red", Some(0x14)),
    ("banner_border", "red", Some(0x55)),
    ("pressed_fill", "accent", Some(0x8c)),
    ("diagram_line", "muted_text", None),
];

fn parse_color(text: &str) -> Option<Hsla> {
    // The kit's parser drops a scale or opacity that isn't a number ("blue-ish" is blue-500).
    let junk = !text.starts_with('#')
        && text
            .split(['-', '/'])
            .skip(1)
            .any(|part| part.parse::<u32>().is_err());
    (!junk).then(|| try_parse_color(text).ok()).flatten()
}

/// `colors[key]`: `None` when absent or bad (a bad one is added to `problems`).
fn read(colors: &Map<String, Value>, key: &str, problems: &mut Vec<KeyProblem>) -> Option<Hsla> {
    let value = colors.get(key)?;
    let colour = value.as_str().and_then(parse_color);
    if colour.is_none() {
        problems.push(KeyProblem::BadColor {
            key: key.to_string(),
            value: value.as_str().map_or_else(|| value.to_string(), Into::into),
        });
    }
    colour
}

fn field(palette: &mut Palette, name: &str) -> Hsla {
    let (_, get) = FIELDS
        .iter()
        .find(|(n, _)| *n == name)
        .expect("a palette field");
    *get(palette)
}

/// Applies a theme's `colors` over `base`; skipped keys come back as problems.
pub fn resolve(base: &Palette, colors: &Map<String, Value>) -> (Palette, Vec<KeyProblem>) {
    let mut palette = base.clone();
    let mut problems: Vec<KeyProblem> = colors
        .keys()
        .filter(|key| {
            key.strip_prefix(PREFIX)
                .is_some_and(|name| !FIELDS.iter().any(|(n, _)| *n == name))
        })
        .map(|key| KeyProblem::Unknown(key.clone()))
        .collect();
    let mut set = Vec::new();
    for (name, get) in FIELDS {
        let own = read(colors, &format!("{PREFIX}{name}"), &mut problems);
        let colour = own.or_else(|| {
            let (_, slot) = KIT_SLOTS.iter().find(|(field, _)| field == name)?;
            read(colors, slot, &mut problems)
        });
        if let Some(colour) = colour {
            *get(&mut palette) = colour;
            set.push(*name);
        }
    }
    // After the loop: every source is final, and no source is itself derived.
    for (name, get) in FIELDS {
        if set.contains(name) {
            continue;
        }
        if let Some((_, source, alpha)) = DERIVED.iter().find(|(field, ..)| field == name) {
            let mut colour = field(&mut palette, source);
            if let Some(alpha) = alpha {
                colour.a = f32::from(*alpha) / 255.;
            }
            *get(&mut palette) = colour;
        }
    }
    (palette, problems)
}

#[cfg(test)]
mod tests {
    use gpui_kit::component::{ThemeMode, try_parse_color};
    use gpui_kit::{Hsla, Rgba};
    use serde_json::{Map, Value, json};

    use super::{FIELDS, KeyProblem, resolve};
    use crate::theme::{Palette, builtin};

    /// The Colours table's built-in value for every field.
    const DESIGN: &[(&str, &str)] = &[
        ("background", "#1a1b26"),
        ("frame", "#161720"),
        ("border", "#292e42"),
        ("panel", "#292e42"),
        ("panel_hover", "#2d3349"),
        ("selected", "#2c3045"),
        ("strong_border", "#3d4462"),
        ("scroll_thumb", "#414868"),
        ("text", "#c0caf5"),
        ("muted_text", "#565f89"),
        ("list_text", "#a9b1d6"),
        ("accent", "#7aa2f7"),
        ("on_accent", "#1a1b26"),
        ("accent_tint", "#7aa2f722"),
        ("green", "#9ece6a"),
        ("yellow", "#e0af68"),
        ("red", "#f7768e"),
        ("cyan", "#7dcfff"),
        ("accent_hover", "#7aa2f7e6"),
        ("accent_pressed", "#7aa2f7cc"),
        ("red_hover", "#f7768ee6"),
        ("red_pressed", "#f7768ecc"),
        ("success_tint", "#9ece6a22"),
        ("warning_tint", "#e0af6822"),
        ("danger_tint", "#f7768e22"),
        ("banner_background", "#f7768e14"),
        ("banner_border", "#f7768e55"),
        ("pressed_fill", "#7aa2f78c"),
        ("diagram_line", "#565f89"),
        ("overlay", "#00000080"),
        ("shadow", "#00000073"),
        ("chain_1", "#bb9af7"),
        ("chain_2", "#ff9e64"),
        ("chain_3", "#7dcfff"),
        ("chain_4", "#1ba79f"),
        ("chain_5", "#af8f15"),
        ("chain_6", "#dd628e"),
        ("chain_7", "#3c95f0"),
        ("chain_8", "#feb8e6"),
        ("chain_9", "#fdca3a"),
        ("chain_10", "#0af2cd"),
    ];

    fn bytes(colour: Hsla) -> [u8; 4] {
        let c: Rgba = colour.into();
        [c.r, c.g, c.b, c.a].map(|v| (v * 255.).round() as u8)
    }

    fn hex(text: &str) -> [u8; 4] {
        bytes(try_parse_color(text).unwrap())
    }

    fn get(palette: &Palette, field: &str) -> [u8; 4] {
        let (_, get) = FIELDS.iter().find(|(name, _)| *name == field).unwrap();
        bytes(*get(&mut palette.clone()))
    }

    fn over_builtin(colors: Value) -> (Palette, Vec<KeyProblem>) {
        let colors: Map<String, Value> = serde_json::from_value(colors).unwrap();
        resolve(&builtin(), &colors)
    }

    #[test]
    fn builtin_matches_design() {
        let palette = builtin();
        assert_eq!(palette.mode, ThemeMode::Dark);
        assert_eq!(FIELDS.len(), DESIGN.len());
        for (field, colour) in DESIGN {
            assert_eq!(get(&palette, field), hex(colour), "{field}");
        }
        assert_eq!(over_builtin(json!({})), (palette, vec![]));
    }

    #[test]
    fn tavo_key_beats_kit_slot() {
        let (p, problems) =
            over_builtin(json!({"primary.background": "#000001", "tavo.accent": "#000002"}));
        assert_eq!(get(&p, "accent"), hex("#000002"));
        assert!(problems.is_empty());
    }

    #[test]
    fn kit_slot_beats_derivation() {
        let (p, _) = over_builtin(
            json!({"list.active.background": "#11111122", "primary.background": "#000001"}),
        );
        assert_eq!(get(&p, "accent_tint"), hex("#11111122"));
        assert_eq!(get(&p, "accent_hover"), hex("#000001e6"));
    }

    #[test]
    fn tints_follow_their_base() {
        let (p, _) = over_builtin(json!({"base.red": "#ff0000"}));
        assert_eq!(get(&p, "banner_background"), hex("#ff000014"));
        assert_eq!(get(&p, "danger_tint"), hex("#ff000022"));
        let (p, _) = over_builtin(json!({"muted.foreground": "#010203"}));
        assert_eq!(get(&p, "diagram_line"), hex("#010203"));
    }

    #[test]
    fn bad_colour_keeps_builtin() {
        // The kit's parser alone reads "blue-ish" as its blue-500.
        for bad in [
            json!("blue-ish"),
            json!("#12"),
            json!("#a\u{e9}aaa"),
            json!("#\u{20ac}\u{20ac}"),
            json!("pink/lots"),
            json!(7),
        ] {
            let (p, problems) = over_builtin(json!({"tavo.accent": bad}));
            assert_eq!(get(&p, "accent"), hex("#7aa2f7"), "{bad}");
            assert!(
                matches!(&problems[..], [KeyProblem::BadColor { key, .. }] if key == "tavo.accent"),
                "{bad}: {problems:?}"
            );
        }
        // Named colours the kit documents still work.
        assert!(
            over_builtin(json!({"tavo.accent": "blue-600/50"}))
                .1
                .is_empty()
        );
    }

    #[test]
    fn unknown_tavo_key_is_reported() {
        let (p, problems) = over_builtin(json!({"tavo.acent": "#000002", "not.ours": "x"}));
        assert_eq!(p, builtin());
        assert_eq!(problems, [KeyProblem::Unknown("tavo.acent".into())]);
    }

    /// `keys.txt` is the list theme authors read; `TAVO_UPDATE_NAMES=1` rewrites it.
    #[test]
    fn theme_keys_are_listed() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/src/theme/keys.txt");
        let keys: Vec<String> = FIELDS.iter().map(|(n, _)| format!("tavo.{n}")).collect();
        if std::env::var_os("TAVO_UPDATE_NAMES").is_some() {
            std::fs::write(path, keys.join("\n") + "\n").unwrap();
        }
        let listed = std::fs::read_to_string(path).unwrap_or_default();
        assert_eq!(
            listed.lines().collect::<Vec<_>>(),
            keys,
            "run this test with TAVO_UPDATE_NAMES=1"
        );
    }
}
