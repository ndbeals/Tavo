use std::collections::BTreeMap;

use tavo_core::config::{
    ButtonAction, DpiAction, MouseButton, ProfileId, ResolvedMouse, Route, Sourced, parse_combo,
};
use tavo_hidpp::decode::onboard_profile;
use tavo_hidpp::fixtures::{SECTOR1, hex};

use super::*;
use crate::buttons::DpiStages;

fn key(s: &str) -> ButtonAction {
    ButtonAction::Key(parse_combo(s).unwrap())
}

fn src<T>(value: T) -> Sourced<T> {
    Sourced {
        value,
        from: ProfileId::default_id(),
    }
}

const LEFT: ButtonAction = ButtonAction::Mouse(MouseButton::Left);
const RIGHT: ButtonAction = ButtonAction::Mouse(MouseButton::Right);
const BACK: ButtonAction = ButtonAction::Mouse(MouseButton::Back);

#[test]
fn remap_keeps_mouse_bindings_native() {
    let normal = BTreeMap::from([(1, LEFT), (2, RIGHT), (4, key("a"))]);
    let none = BTreeMap::new();
    // G3 and G5 are unknown to the daemon: they keep their factory entries
    assert_eq!(remap(&normal, &none, 5), [1, 2, 3, 0, 5]);
    let swapped = BTreeMap::from([(1, RIGHT), (2, LEFT)]);
    assert_eq!(remap(&swapped, &none, 5), [2, 1, 3, 4, 5]);
    // a G-Shift entry like the normal action keeps the button native; one alone takes it out
    assert_eq!(
        remap(&swapped, &BTreeMap::from([(1, RIGHT), (3, key("a"))]), 5),
        [2, 1, 0, 4, 5]
    );
}

#[test]
fn unset_buttons_fall_back_to_slot_1() {
    let slot1 = onboard_profile(1, &hex(SECTOR1));
    let binding = |g: u8| {
        &slot1
            .buttons
            .iter()
            .find(|b| b.button == g)
            .unwrap()
            .binding
    };
    assert_eq!(fallback_action(binding(6)), (key("f16"), false));
    assert_eq!(
        fallback_action(binding(7)),
        (ButtonAction::Dpi(DpiAction::Cycle), false)
    );
    assert_eq!(fallback_action(binding(9)), (ButtonAction::Off, true));

    let resolved = ResolvedMouse {
        buttons: BTreeMap::from([("g6".to_owned(), src(key("a")))]),
        gshift: BTreeMap::from([("g4".to_owned(), src(key("ctrl+v")))]),
        ..ResolvedMouse::default()
    };
    let (normal, gshift) = effective(&resolved, Some(&slot1));
    assert_eq!(normal[&1], LEFT);
    assert_eq!(normal[&6], key("a"), "a set button wins");
    assert_eq!(normal[&7], ButtonAction::Dpi(DpiAction::Cycle));
    assert_eq!(normal[&9], ButtonAction::Off);
    assert_eq!(gshift, BTreeMap::from([(4, key("ctrl+v"))]));

    // slot 1 unread: G1 to G5 stay the mouse buttons they are in the firmware
    let (normal, gshift) = effective(&ResolvedMouse::default(), None);
    assert_eq!(remap(&normal, &gshift, 5), [1, 2, 3, 4, 5]);
    // and G6 on, unknown, keep their factory entries
    assert_eq!(
        remap(&normal, &gshift, 11),
        [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11]
    );
}

#[test]
fn host_bindings_skip_native_buttons() {
    let normal = BTreeMap::from([(1, LEFT), (4, key("a")), (6, BACK)]);
    let gshift = BTreeMap::from([(4, key("ctrl+v"))]);
    let dpi = DpiStages {
        stages: vec![800, 1600],
        default_index: 1,
        shift: None,
        keep: false,
    };
    let b = host_bindings(normal, gshift.clone(), BTreeMap::new(), dpi.clone(), 5);
    // G6 is past the 5-entry table: its click goes through software
    assert_eq!(b.normal, BTreeMap::from([(4, key("a")), (6, BACK)]));
    assert_eq!(b.gshift, gshift);
    assert_eq!(b.dpi, dpi);
    assert_eq!(route(1, &LEFT, None, 5), Route::Native);
    assert_eq!(route(1, &LEFT, Some(&LEFT), 5), Route::Native);
    assert_eq!(route(6, &BACK, None, 5), Route::Software);
    assert_eq!(route(4, &key("a"), None, 5), Route::Software);
}

#[test]
fn gshift_on_a_native_button_takes_it_out_of_the_table() {
    // unset G4 is Back from slot 1; G-Shift+G4 pastes
    let resolved = ResolvedMouse {
        gshift: BTreeMap::from([("g4".to_owned(), src(key("ctrl+v")))]),
        ..ResolvedMouse::default()
    };
    let (normal, gshift) = effective(&resolved, None);
    assert_eq!(remap(&normal, &gshift, 5), [1, 2, 3, 0, 5]);
    assert_eq!(route(4, &BACK, gshift.get(&4), 5), Route::Software);
    let dpi = DpiStages {
        stages: vec![800],
        default_index: 0,
        shift: None,
        keep: false,
    };
    let b = host_bindings(normal, gshift.clone(), BTreeMap::new(), dpi, 5);
    assert_eq!(b.normal, BTreeMap::from([(4, BACK)]));
    assert_eq!(b.gshift, gshift);
}
