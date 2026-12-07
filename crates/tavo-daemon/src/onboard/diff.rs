//! What a slot holds against what a save would write, setting by setting.
//!
//! Both sides go through the same decoders, so a difference is a real one. Anything that can't be
//! trusted (a sector unread, a bad CRC) gives `cannot_compare`, never an empty list.

use std::collections::BTreeMap;

use tavo_core::config::{KeyCombo, Media, MouseButton, ProfileProblem, combo_text, media_name};
use tavo_core::{Binding, ButtonBinding, DiffRow, OnboardDiff, SpecialAction};
use tavo_hidpp::decode::{binding, crc_ok, macro_ops, onboard_profile};
use tavo_hidpp::encode::MacroOp;

use super::{Compiled, macro_sectors};

/// `onboard_profile` reads up to the name, which ends at byte 208.
const PROFILE_MIN: usize = 208;
/// Report rate, five DPI stages, default and shift stage, G1 to G16, and G1 to G16 under G-Shift.
const SETTINGS: u32 = 1 + 5 + 2 + 16 + 16;
/// Where a profile sector's two layers of 16 four-byte bindings start: normal, then G-Shift.
const LAYERS: [(&str, usize); 2] = [("", 32), ("G-Shift ", 96)];

/// One layer's 16 bindings (`from` is its first byte). An `FF` entry is `Disabled`: the button does
/// nothing, whether a profile turned it off or never set it.
fn layer(sector: &[u8], from: usize) -> Vec<ButtonBinding> {
    let entries = sector[from..from + 64].chunks(4).enumerate();
    entries
        .map(|(i, b)| ButtonBinding {
            button: i as u8 + 1,
            binding: binding(b),
        })
        .collect()
}
const OUTSIDE: &str = "macro outside this slot";

/// What the mouse holds for one slot: its profile sector and each macro sector read, by number
/// (`None`: the read failed).
pub struct HeldSlot {
    pub profile: Option<Vec<u8>>,
    pub macros: BTreeMap<u16, Option<Vec<u8>>>,
}

/// The macro sectors of `profile`'s buttons that lie inside `macro_sectors(slot, sector_count)`:
/// what must be read to compare it. A pointer anywhere else is not followed.
pub fn pointed_macro_sectors(profile: &[u8], slot: u8, sector_count: u8) -> Vec<u16> {
    if profile.len() < PROFILE_MIN {
        return Vec::new();
    }
    let own = macro_sectors(slot, sector_count);
    let bindings = LAYERS.iter().flat_map(|&(_, from)| layer(profile, from));
    let mut sectors: Vec<u16> = bindings
        .filter_map(|b| match b.binding {
            Binding::Macro { sector, .. } | Binding::StopMacro { sector, .. } => Some(sector),
            _ => None,
        })
        .filter(|s| own.contains(s))
        .collect();
    sectors.sort_unstable();
    sectors.dedup();
    sectors
}

/// The settings where `compiled` (what a save writes) differs from `held`, for slot `slot`.
/// `read_at` and `unread_bytes_differ` are left for the engine to set.
pub fn diff(held: &HeldSlot, compiled: &Compiled, slot: u8, sector_count: u8) -> OnboardDiff {
    let mut out = OnboardDiff {
        not_stored: not_stored(&compiled.problems),
        ..OnboardDiff::default()
    };
    match compare(held, compiled, slot, sector_count) {
        Ok(rows) => {
            out.matching = SETTINGS - rows.len() as u32;
            out.rows = rows;
        }
        Err(why) => out.cannot_compare = Some(why),
    }
    out
}

fn not_stored(problems: &[ProfileProblem]) -> Vec<String> {
    problems
        .iter()
        .filter_map(|p| match p {
            ProfileProblem::NotOnboard { button, why, .. } => {
                Some(format!("{}: {why}", capital(button)))
            }
            _ => None,
        })
        .collect()
}

fn compare(
    held: &HeldSlot,
    compiled: &Compiled,
    slot: u8,
    sector_count: u8,
) -> Result<Vec<DiffRow>, String> {
    let held_profile = held
        .profile
        .as_deref()
        .ok_or("the mouse's profile sector couldn't be read")?;
    sound(held_profile, PROFILE_MIN).map_err(|e| format!("the mouse's profile sector {e}"))?;
    sound(&compiled.image.profile, PROFILE_MIN).map_err(|e| format!("the profile to save {e}"))?;

    let mut mouse = Side {
        own: macro_sectors(slot, sector_count),
        sectors: BTreeMap::new(),
    };
    for sector in pointed_macro_sectors(held_profile, slot, sector_count) {
        let bytes = held
            .macros
            .get(&sector)
            .and_then(|b| b.as_deref())
            .ok_or_else(|| format!("macro sector {sector} couldn't be read"))?;
        sound(bytes, 4).map_err(|e| format!("macro sector {sector} {e}"))?;
        mouse.sectors.insert(sector, bytes);
    }
    let mut profile = Side {
        own: mouse.own.clone(),
        sectors: BTreeMap::new(),
    };
    for (sector, bytes) in &compiled.image.macros {
        sound(bytes, 4).map_err(|e| format!("the macro sector {sector} to save {e}"))?;
        profile.sectors.insert(*sector, bytes);
    }

    let (p, m) = (
        onboard_profile(0, &compiled.image.profile),
        onboard_profile(0, held_profile),
    );
    let mut rows = Vec::new();
    let mut row = |setting: String, profile: String, mouse: String| {
        rows.push(DiffRow {
            setting,
            profile,
            mouse,
        });
    };
    // The stored byte, not the rate it reads as: 0 and 1 both read as 1000 Hz.
    let (raw_p, raw_m) = (compiled.image.profile[0], held_profile[0]);
    if raw_p != raw_m {
        let (hz_p, hz_m) = (
            format!("{} Hz", p.report_rate_hz),
            format!("{} Hz", m.report_rate_hz),
        );
        let mouse = match hz_p == hz_m {
            true => format!("{hz_m} (stored as {raw_m})"),
            false => hz_m,
        };
        row("Report rate".into(), hz_p, mouse);
    }
    for (i, (a, b)) in p.dpi_stages.iter().zip(&m.dpi_stages).enumerate() {
        if a != b {
            row(format!("DPI stage {}", i + 1), a.to_string(), b.to_string());
        }
    }
    let stage = |n: u8| format!("stage {}", u16::from(n) + 1);
    if p.default_stage != m.default_stage {
        row(
            "Default DPI stage".into(),
            stage(p.default_stage),
            stage(m.default_stage),
        );
    }
    if p.shift_stage != m.shift_stage {
        row(
            "Shift DPI stage".into(),
            stage(p.shift_stage),
            stage(m.shift_stage),
        );
    }
    let mut macro_rows = Vec::new();
    for (prefix, from) in LAYERS {
        let (mine, theirs) = (
            layer(&compiled.image.profile, from),
            layer(held_profile, from),
        );
        let find = |layer: &[ButtonBinding], n: u8| {
            layer
                .iter()
                .find(|b| b.button == n)
                .map(|b| b.binding.clone())
        };
        for n in 1..=16u8 {
            let (a, b) = (find(&mine, n), find(&theirs, n));
            if let (
                Some(Binding::Macro {
                    sector: sa,
                    offset: oa,
                }),
                Some(Binding::Macro {
                    sector: sb,
                    offset: ob,
                }),
            )
            | (
                Some(Binding::StopMacro {
                    sector: sa,
                    offset: oa,
                }),
                Some(Binding::StopMacro {
                    sector: sb,
                    offset: ob,
                }),
            ) = (&a, &b)
                && let (Ok(x), Ok(y)) = (profile.steps(*sa, *oa), mouse.steps(*sb, *ob))
            {
                if x != y {
                    macro_rows.push(DiffRow {
                        setting: format!("{prefix}G{n} macro"),
                        profile: steps_text(&x),
                        mouse: steps_text(&y),
                    });
                }
                continue;
            }
            // A macro that can't be followed always differs: only the steps can say it's the same.
            let unfollowable = |side: &Side, b: &Option<Binding>| match b {
                Some(Binding::Macro { sector, offset } | Binding::StopMacro { sector, offset }) => {
                    side.steps(*sector, *offset).is_err()
                }
                _ => false,
            };
            if a != b || unfollowable(&profile, &a) || unfollowable(&mouse, &b) {
                let (text_p, text_m) = (profile.text(a.as_ref()), mouse.text(b.as_ref()));
                row(format!("{prefix}G{n} button"), text_p, text_m);
            }
        }
    }
    rows.extend(macro_rows);
    Ok(rows)
}

/// A sector with at least `min` bytes and a good CRC.
fn sound(bytes: &[u8], min: usize) -> Result<(), &'static str> {
    if bytes.len() < min {
        Err("is too short")
    } else if !crc_ok(bytes) {
        Err("failed its checksum")
    } else {
        Ok(())
    }
}

/// The macro sectors one side's bindings can be followed into.
struct Side<'a> {
    /// The slot's own macro sectors: a pointer anywhere else isn't followed.
    own: Vec<u16>,
    sectors: BTreeMap<u16, &'a [u8]>,
}

impl Side<'_> {
    /// The steps of the macro at `sector`/`offset`, up to its end or the end of the sector.
    fn steps(&self, sector: u16, offset: u16) -> Result<Vec<MacroOp>, &'static str> {
        if !self.own.contains(&sector) {
            return Err(OUTSIDE);
        }
        let bytes = self.sectors.get(&sector).ok_or("macro sector not read")?;
        let body = &bytes[..bytes.len() - 2];
        let body = body
            .get(usize::from(offset)..)
            .ok_or("macro offset past its sector")?;
        Ok(macro_ops(body))
    }

    fn text(&self, b: Option<&Binding>) -> String {
        let Some(b) = b else { return "unset".into() };
        let macro_text = |label: &str, sector, offset| match self.steps(sector, offset) {
            Ok(steps) => format!("{label}: {}", steps_text(&steps)),
            Err(why) => why.to_owned(),
        };
        match *b {
            Binding::Macro { sector, offset } => macro_text("macro", sector, offset),
            Binding::StopMacro { sector, offset } => macro_text("stop macro", sector, offset),
            ref other => binding_text(other),
        }
    }
}

fn capital(s: &str) -> String {
    let mut chars = s.chars();
    chars
        .next()
        .map_or_else(String::new, |c| c.to_uppercase().chain(chars).collect())
}

fn combo(mods: u8, key: u8) -> String {
    let text = combo_text(&KeyCombo { mods, key });
    if text.is_empty() {
        return "no key".into();
    }
    text.split('+').map(capital).collect::<Vec<_>>().join("+")
}

fn media(usage: u16) -> String {
    media_name(Media(usage)).map_or_else(|| format!("media 0x{usage:04x}"), capital)
}

fn mouse_button(n: u8) -> String {
    match MouseButton::from_number(n) {
        Some(MouseButton::Left) => "Left click".into(),
        Some(MouseButton::Right) => "Right click".into(),
        Some(MouseButton::Middle) => "Middle click".into(),
        Some(MouseButton::Back) => "Back".into(),
        Some(MouseButton::Forward) => "Forward".into(),
        None => format!("Mouse button {n}"),
    }
}

/// A binding that isn't a macro, in the window's words.
fn binding_text(b: &Binding) -> String {
    use SpecialAction as S;
    match b {
        Binding::MouseButton { n } => mouse_button(*n),
        Binding::Key { modifiers, key } => combo(*modifiers, *key),
        Binding::Consumer { usage } => media(*usage),
        Binding::Special { action } => match action {
            S::NoOp => "Nothing".into(),
            S::TiltLeft => "Tilt left".into(),
            S::TiltRight => "Tilt right".into(),
            S::NextDpi => "DPI up".into(),
            S::PreviousDpi => "DPI down".into(),
            S::CycleDpi => "DPI cycle".into(),
            S::DefaultDpi => "DPI default".into(),
            S::DpiShift => "DPI shift".into(),
            S::NextProfile => "Next profile".into(),
            S::PreviousProfile => "Previous profile".into(),
            S::CycleProfile => "Cycle profile".into(),
            S::GShift => "G-Shift".into(),
            S::BatteryIndicator => "Battery indicator".into(),
            S::EnableProfile => "Enable profile".into(),
            S::PerformanceSwitch => "Performance switch".into(),
            S::Host => "Host".into(),
            S::ScrollDown => "Scroll down".into(),
            S::ScrollUp => "Scroll up".into(),
            S::Other(code) => format!("Special 0x{code:02x}"),
        },
        Binding::StopAllMacros => "Stop all macros".into(),
        Binding::Disabled => "Off".into(),
        Binding::Unknown { bytes } => format!("unknown {bytes:02x?}"),
        // Followed by `Side::text`.
        Binding::Macro { .. } | Binding::StopMacro { .. } => "macro".into(),
    }
}

/// Every step but the closing `FF`, in words.
fn steps_text(steps: &[MacroOp]) -> String {
    let steps = steps.strip_suffix(&[MacroOp::End]).unwrap_or(steps);
    if steps.is_empty() {
        return "no steps".into();
    }
    let words: Vec<String> = steps.iter().map(op_text).collect();
    format!("{} steps: {}", steps.len(), words.join(", "))
}

fn op_text(op: &MacroOp) -> String {
    let edge = |down: &bool| if *down { "down" } else { "up" };
    match op {
        MacroOp::Key { down, mods, usage } => format!("{} {}", combo(*mods, *usage), edge(down)),
        MacroOp::Mouse { down, mask } if mask.count_ones() == 1 => {
            format!(
                "{} {}",
                mouse_button(mask.trailing_zeros() as u8 + 1),
                edge(down)
            )
        }
        MacroOp::Mouse { down, mask } => format!("buttons 0x{mask:04x} {}", edge(down)),
        MacroOp::Consumer { down, usage } => format!("{} {}", media(*usage), edge(down)),
        MacroOp::Delay(ms) => format!("wait {ms} ms"),
        MacroOp::WaitRelease => "wait for release".into(),
        MacroOp::RepeatWhileHeld => "repeat while held".into(),
        MacroOp::RepeatUntilCancelled => "repeat until stopped".into(),
        MacroOp::Jump { sector_offset } => format!("jump to 0x{sector_offset:04x}"),
        MacroOp::UnknownWide { op, args } => format!("unknown 0x{op:02x} {args:02x?}"),
        MacroOp::Unknown(op) => format!("unknown 0x{op:02x}"),
        MacroOp::End => "end".into(),
    }
}
