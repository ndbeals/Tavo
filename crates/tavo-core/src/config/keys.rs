//! Key names, HID usages and the scan codes and virtual keys used to type them.

use crate::config::KeyCombo;
use crate::config::Media;

/// (name, HID keyboard usage, set-1 scan code, extended). Scan 0 means none: Pause sends a
/// multi-byte sequence, so it can't be typed by scan code (shortcut: skipped, until a macro needs Pause).
const KEYS: &[(&str, u8, u16, bool)] = &[
    ("a", 0x04, 0x1E, false),
    ("b", 0x05, 0x30, false),
    ("c", 0x06, 0x2E, false),
    ("d", 0x07, 0x20, false),
    ("e", 0x08, 0x12, false),
    ("f", 0x09, 0x21, false),
    ("g", 0x0A, 0x22, false),
    ("h", 0x0B, 0x23, false),
    ("i", 0x0C, 0x17, false),
    ("j", 0x0D, 0x24, false),
    ("k", 0x0E, 0x25, false),
    ("l", 0x0F, 0x26, false),
    ("m", 0x10, 0x32, false),
    ("n", 0x11, 0x31, false),
    ("o", 0x12, 0x18, false),
    ("p", 0x13, 0x19, false),
    ("q", 0x14, 0x10, false),
    ("r", 0x15, 0x13, false),
    ("s", 0x16, 0x1F, false),
    ("t", 0x17, 0x14, false),
    ("u", 0x18, 0x16, false),
    ("v", 0x19, 0x2F, false),
    ("w", 0x1A, 0x11, false),
    ("x", 0x1B, 0x2D, false),
    ("y", 0x1C, 0x15, false),
    ("z", 0x1D, 0x2C, false),
    ("1", 0x1E, 0x02, false),
    ("2", 0x1F, 0x03, false),
    ("3", 0x20, 0x04, false),
    ("4", 0x21, 0x05, false),
    ("5", 0x22, 0x06, false),
    ("6", 0x23, 0x07, false),
    ("7", 0x24, 0x08, false),
    ("8", 0x25, 0x09, false),
    ("9", 0x26, 0x0A, false),
    ("0", 0x27, 0x0B, false),
    ("enter", 0x28, 0x1C, false),
    ("escape", 0x29, 0x01, false),
    ("backspace", 0x2A, 0x0E, false),
    ("tab", 0x2B, 0x0F, false),
    ("space", 0x2C, 0x39, false),
    ("minus", 0x2D, 0x0C, false),
    ("equal", 0x2E, 0x0D, false),
    ("left_bracket", 0x2F, 0x1A, false),
    ("right_bracket", 0x30, 0x1B, false),
    ("backslash", 0x31, 0x2B, false),
    ("semicolon", 0x33, 0x27, false),
    ("quote", 0x34, 0x28, false),
    ("grave", 0x35, 0x29, false),
    ("comma", 0x36, 0x33, false),
    ("period", 0x37, 0x34, false),
    ("slash", 0x38, 0x35, false),
    ("caps_lock", 0x39, 0x3A, false),
    ("f1", 0x3A, 0x3B, false),
    ("f2", 0x3B, 0x3C, false),
    ("f3", 0x3C, 0x3D, false),
    ("f4", 0x3D, 0x3E, false),
    ("f5", 0x3E, 0x3F, false),
    ("f6", 0x3F, 0x40, false),
    ("f7", 0x40, 0x41, false),
    ("f8", 0x41, 0x42, false),
    ("f9", 0x42, 0x43, false),
    ("f10", 0x43, 0x44, false),
    ("f11", 0x44, 0x57, false),
    ("f12", 0x45, 0x58, false),
    ("f13", 0x68, 0x64, false),
    ("f14", 0x69, 0x65, false),
    ("f15", 0x6A, 0x66, false),
    ("f16", 0x6B, 0x67, false),
    ("f17", 0x6C, 0x68, false),
    ("f18", 0x6D, 0x69, false),
    ("f19", 0x6E, 0x6A, false),
    ("f20", 0x6F, 0x6B, false),
    ("f21", 0x70, 0x6C, false),
    ("f22", 0x71, 0x6D, false),
    ("f23", 0x72, 0x6E, false),
    ("f24", 0x73, 0x76, false),
    ("print_screen", 0x46, 0x37, true),
    ("scroll_lock", 0x47, 0x46, false),
    ("pause", 0x48, 0x00, false),
    ("insert", 0x49, 0x52, true),
    ("home", 0x4A, 0x47, true),
    ("page_up", 0x4B, 0x49, true),
    ("delete", 0x4C, 0x53, true),
    ("end", 0x4D, 0x4F, true),
    ("page_down", 0x4E, 0x51, true),
    ("right", 0x4F, 0x4D, true),
    ("left", 0x50, 0x4B, true),
    ("down", 0x51, 0x50, true),
    ("up", 0x52, 0x48, true),
    ("num_lock", 0x53, 0x45, false),
    ("kp_divide", 0x54, 0x35, true),
    ("kp_multiply", 0x55, 0x37, false),
    ("kp_minus", 0x56, 0x4A, false),
    ("kp_plus", 0x57, 0x4E, false),
    ("kp_enter", 0x58, 0x1C, true),
    ("kp_1", 0x59, 0x4F, false),
    ("kp_2", 0x5A, 0x50, false),
    ("kp_3", 0x5B, 0x51, false),
    ("kp_4", 0x5C, 0x4B, false),
    ("kp_5", 0x5D, 0x4C, false),
    ("kp_6", 0x5E, 0x4D, false),
    ("kp_7", 0x5F, 0x47, false),
    ("kp_8", 0x60, 0x48, false),
    ("kp_9", 0x61, 0x49, false),
    ("kp_0", 0x62, 0x52, false),
    ("kp_period", 0x63, 0x53, false),
    ("menu", 0x65, 0x5D, true),
];

const MODIFIERS: [(&str, u8); 4] = [("ctrl", 1), ("shift", 2), ("alt", 4), ("win", 8)];

/// (name, consumer usage, virtual key).
const MEDIA: [(&str, u16, u16); 7] = [
    ("play_pause", 0xCD, 0xB3),
    ("next", 0xB5, 0xB0),
    ("previous", 0xB6, 0xB1),
    ("stop", 0xB7, 0xB2),
    ("mute", 0xE2, 0xAD),
    ("volume_up", 0xE9, 0xAF),
    ("volume_down", 0xEA, 0xAE),
];

/// Unshifted char, shifted char, usage, for the punctuation keys.
const US_PUNCT: [(char, char, u8); 11] = [
    ('-', '_', 0x2D),
    ('=', '+', 0x2E),
    ('[', '{', 0x2F),
    (']', '}', 0x30),
    ('\\', '|', 0x31),
    (';', ':', 0x33),
    ('\'', '"', 0x34),
    ('`', '~', 0x35),
    (',', '<', 0x36),
    ('.', '>', 0x37),
    ('/', '?', 0x38),
];

/// Same similarity cut-off as `tavo-config`'s `closest_name`.
fn closest<'a>(typed: &str, names: impl Iterator<Item = &'a str>) -> Option<&'a str> {
    names
        .map(|name| (strsim::jaro_winkler(typed, name), name))
        .filter(|(similarity, _)| *similarity >= 0.8)
        .max_by(|(a, _), (b, _)| a.total_cmp(b))
        .map(|(_, name)| name)
}

fn unknown(kind: &str, typed: &str, names: impl Iterator<Item = &'static str>) -> String {
    match closest(typed, names) {
        Some(near) => format!("unknown {kind} {typed:?}, did you mean {near:?}?"),
        None => format!("unknown {kind} {typed:?}"),
    }
}

/// Parses `ctrl+shift+esc`: case-insensitive, at most one non-modifier key.
pub fn parse_combo(text: &str) -> Result<KeyCombo, String> {
    let mut combo = KeyCombo { mods: 0, key: 0 };
    for part in text.split('+') {
        let name = part.trim().to_ascii_lowercase();
        if name.is_empty() {
            return Err(format!("{text:?} has an empty key name"));
        }
        if let Some((_, bit)) = MODIFIERS.iter().find(|(n, _)| *n == name) {
            combo.mods |= bit;
            continue;
        }
        let name = if name == "esc" { "escape" } else { &name };
        let Some((_, usage, ..)) = KEYS.iter().find(|k| k.0 == name) else {
            let names = KEYS
                .iter()
                .map(|k| k.0)
                .chain(MODIFIERS.iter().map(|m| m.0));
            return Err(unknown("key", name, names));
        };
        if combo.key != 0 {
            return Err(format!("{text:?} has more than one key"));
        }
        combo.key = *usage;
    }
    Ok(combo)
}

/// The file form of a combo, parsed back by [`parse_combo`].
pub fn combo_text(c: &KeyCombo) -> String {
    let mut parts: Vec<String> = MODIFIERS
        .iter()
        .filter(|(_, bit)| c.mods & bit != 0)
        .map(|(n, _)| n.to_string())
        .collect();
    if c.key != 0 {
        match KEYS.iter().find(|k| k.1 == c.key) {
            Some(k) => parts.push(k.0.to_string()),
            None => parts.push(format!("0x{:02x}", c.key)),
        }
    }
    parts.join("+")
}

/// A media key by name, or by consumer usage as `0x..` (what [`Media`] writes for an unnamed usage).
pub fn parse_media(text: &str) -> Result<Media, String> {
    let name = text.trim().to_ascii_lowercase();
    if let Some((_, usage, _)) = MEDIA.iter().find(|m| m.0 == name) {
        return Ok(Media(*usage));
    }
    if let Some(hex) = name.strip_prefix("0x")
        && let Ok(usage) = u16::from_str_radix(hex, 16)
    {
        return Ok(Media(usage));
    }
    Err(unknown("media key", &name, MEDIA.iter().map(|m| m.0)))
}

pub fn media_name(m: Media) -> Option<&'static str> {
    MEDIA.iter().find(|e| e.1 == m.0).map(|e| e.0)
}

/// Set-1 scan code and extended flag for a HID keyboard usage, modifiers (`0xE0`-`0xE3`) included.
pub fn scan_code(usage: u8) -> Option<(u16, bool)> {
    // left Ctrl, Shift, Alt, Win: the modifier bits of a combo are typed as these keys
    match usage {
        0xE0 => return Some((0x1D, false)),
        0xE1 => return Some((0x2A, false)),
        0xE2 => return Some((0x38, false)),
        0xE3 => return Some((0x5B, true)),
        _ => {}
    }
    KEYS.iter()
        .find(|k| k.1 == usage && k.2 != 0)
        .map(|k| (k.2, k.3))
}

/// HID usages of the modifier keys set in `mods`: Ctrl, Shift, Alt, Win.
pub fn modifier_usages(mods: u8) -> Vec<u8> {
    (0..4)
        .filter(|i| mods & (1 << i) != 0)
        .map(|i| 0xE0 + i)
        .collect()
}

/// The Windows virtual key for a media key, if it has one.
pub fn media_vk(m: Media) -> Option<u16> {
    MEDIA.iter().find(|e| e.1 == m.0).map(|e| e.2)
}

/// (modifiers, usage) that types `c` on a US layout.
pub fn us_char(c: char) -> Option<(u8, u8)> {
    match c {
        'a'..='z' => Some((0, 0x04 + (c as u8 - b'a'))),
        'A'..='Z' => Some((2, 0x04 + (c as u8 - b'A'))),
        '1'..='9' => Some((0, 0x1E + (c as u8 - b'1'))),
        '0' => Some((0, 0x27)),
        '!' | '@' | '#' | '$' | '%' | '^' | '&' | '*' | '(' | ')' => {
            let i = "!@#$%^&*()".find(c)? as u8;
            Some((2, if i == 9 { 0x27 } else { 0x1E + i }))
        }
        ' ' => Some((0, 0x2C)),
        '\n' => Some((0, 0x28)),
        '\t' => Some((0, 0x2B)),
        _ => US_PUNCT.iter().find_map(|&(plain, shifted, usage)| {
            if c == plain {
                Some((0, usage))
            } else if c == shifted {
                Some((2, usage))
            } else {
                None
            }
        }),
    }
}
