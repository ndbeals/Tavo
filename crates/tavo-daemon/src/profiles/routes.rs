//! Which buttons the mouse runs itself in host mode and which the daemon runs.

use std::collections::BTreeMap;

use tavo_core::config::{
    ButtonAction, DpiAction, KeyCombo, MacroDef, Media, MouseButton, ResolvedMouse, Route, Sourced,
    Tilt, button_number,
};
use tavo_core::{Binding, OnboardProfile, SpecialAction};

use crate::buttons::{Bindings, DpiStages};

/// A slot-1 firmware binding as the daemon runs it; `true` when it was a firmware macro, which the
/// daemon doesn't interpret (so `Off`). Profile buttons and unknown codes are `Off` too.
pub fn fallback_action(b: &Binding) -> (ButtonAction, bool) {
    use SpecialAction as S;
    let action = match b {
        Binding::MouseButton { n } => {
            MouseButton::from_number(*n).map_or(ButtonAction::Off, ButtonAction::Mouse)
        }
        // the firmware's right-hand modifiers (high nibble) count as the left-hand ones
        Binding::Key { modifiers, key } => ButtonAction::Key(KeyCombo {
            mods: (modifiers | modifiers >> 4) & 0x0F,
            key: *key,
        }),
        Binding::Consumer { usage } => ButtonAction::Media(Media(*usage)),
        Binding::Special { action } => match action {
            S::TiltLeft => ButtonAction::Tilt(Tilt::Left),
            S::TiltRight => ButtonAction::Tilt(Tilt::Right),
            S::NextDpi => ButtonAction::Dpi(DpiAction::Next),
            S::PreviousDpi => ButtonAction::Dpi(DpiAction::Previous),
            S::CycleDpi => ButtonAction::Dpi(DpiAction::Cycle),
            S::DefaultDpi => ButtonAction::Dpi(DpiAction::Default),
            S::DpiShift => ButtonAction::Dpi(DpiAction::Shift),
            S::GShift => ButtonAction::GShift,
            S::BatteryIndicator => ButtonAction::Battery,
            _ => ButtonAction::Off,
        },
        Binding::Macro { .. } => return (ButtonAction::Off, true),
        _ => ButtonAction::Off,
    };
    (action, false)
}

/// The normal and G-Shift button sets by G number. Unset normal buttons do what slot 1 binds them
/// to; unset G-Shift buttons act as normal, so that set is only what the profile sets.
pub fn effective(
    resolved: &ResolvedMouse,
    slot1: Option<&OnboardProfile>,
) -> (BTreeMap<u8, ButtonAction>, BTreeMap<u8, ButtonAction>) {
    let set = |m: &BTreeMap<String, Sourced<ButtonAction>>| -> BTreeMap<u8, ButtonAction> {
        (m.iter())
            .filter_map(|(k, a)| Some((button_number(k)?, a.value.clone())))
            .collect()
    };
    let mut normal: BTreeMap<u8, ButtonAction> = match slot1 {
        Some(p) => (p.buttons.iter())
            .map(|b| (b.button, fallback_action(&b.binding).0))
            .collect(),
        // slot 1 unread: G1-G5 stay the mouse buttons they are in the firmware, so left click survives
        None => (1..=5)
            .filter_map(|g| Some((g, ButtonAction::Mouse(MouseButton::from_number(g)?))))
            .collect(),
    };
    normal.extend(set(&resolved.buttons));
    (normal, set(&resolved.gshift))
}

/// The remap table: the entry for G(i+1) is the mouse button it's bound to when that is native
/// (see [`route`]), else 0 (out of the table, so it reaches only the daemon). A button the daemon
/// knows nothing about (slot 1 unread, nothing set) keeps its factory entry, its own number, so the
/// firmware keeps running it.
pub fn remap(
    normal: &BTreeMap<u8, ButtonAction>,
    gshift: &BTreeMap<u8, ButtonAction>,
    len: usize,
) -> Vec<u8> {
    (1..=len as u8)
        .map(|g| match normal.get(&g) {
            Some(a @ ButtonAction::Mouse(b))
                if route(g, a, gshift.get(&g), len) == Route::Native =>
            {
                b.number()
            }
            None if !gshift.contains_key(&g) => g,
            _ => 0,
        })
        .collect()
}

/// What the button engine runs: every binding but those the remap table makes native.
pub fn host_bindings(
    normal: BTreeMap<u8, ButtonAction>,
    mut gshift: BTreeMap<u8, ButtonAction>,
    macros: BTreeMap<String, MacroDef>,
    dpi: DpiStages,
    remap_len: usize,
) -> Bindings {
    let (native, normal): (BTreeMap<_, _>, _) = (normal.into_iter())
        .partition(|(g, a)| route(*g, a, gshift.get(g), remap_len) == Route::Native);
    // a native button's G-Shift entry is the same action, which the mouse already sends
    gshift.retain(|g, _| !native.contains_key(g));
    Bindings {
        normal,
        gshift,
        macros,
        dpi,
    }
}

/// A mouse-button binding within the remap table is native unless G-Shift binds the button to
/// something else (then both run in software, as the mouse can't tell them apart); anything else
/// is the daemon's.
pub fn route(
    g: u8,
    action: &ButtonAction,
    gshift: Option<&ButtonAction>,
    remap_len: usize,
) -> Route {
    match action {
        ButtonAction::Mouse(_)
            if usize::from(g) <= remap_len && gshift.is_none_or(|s| s == action) =>
        {
            Route::Native
        }
        _ => Route::Software,
    }
}
