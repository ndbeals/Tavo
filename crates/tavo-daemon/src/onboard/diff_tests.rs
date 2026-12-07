use std::collections::BTreeMap;

use tavo_core::config::{
    ButtonAction, KeyCombo, MacroDef, ProfileId, ProfileProblem, Resolved, ResolvedMouse, Sourced,
    Step, parse_combo,
};
use tavo_core::{Binding, OnboardDiff};
use tavo_hidpp::decode::{binding, crc_ok, sector_with_crc};
use tavo_hidpp::encode::binding_bytes;
use tavo_hidpp::fixtures::{SECTOR1, hex};

use super::*;

const G502: &str = "g502-lightspeed";
const SLOT: u8 = 1;
const SECTORS: u8 = 16;

fn src<T>(value: T) -> Sourced<T> {
    Sourced {
        value,
        from: ProfileId::default_id(),
    }
}

fn key(s: &str) -> KeyCombo {
    parse_combo(s).unwrap()
}

fn resolved(m: ResolvedMouse, macros: Vec<(&str, MacroDef)>) -> Resolved {
    Resolved {
        profile: ProfileId::default_id(),
        chain: vec![ProfileId::default_id()],
        mice: BTreeMap::from([(G502.to_owned(), m)]),
        macros: macros
            .into_iter()
            .map(|(n, d)| (n.to_owned(), src(d)))
            .collect(),
        onboard: None,
        problems: Vec::new(),
    }
}

fn with_buttons(list: Vec<(&str, ButtonAction)>, macros: Vec<(&str, MacroDef)>) -> Resolved {
    let buttons = list.into_iter().map(|(b, a)| (b.to_owned(), src(a)));
    let m = ResolvedMouse {
        buttons: buttons.collect(),
        ..ResolvedMouse::default()
    };
    resolved(m, macros)
}

fn nothing() -> Resolved {
    resolved(ResolvedMouse::default(), Vec::new())
}

/// The captured sector 1 with its firmware-macro buttons cleared, so a save over it changes nothing.
fn plain_base() -> Vec<u8> {
    let mut s = hex(SECTOR1);
    for at in (32..160).step_by(4) {
        if let Binding::Macro { .. } | Binding::StopMacro { .. } = binding(&s[at..at + 4]) {
            s[at..at + 4].fill(0xFF);
        }
    }
    sector_with_crc(&s[..253], 255)
}

fn compile_over(base: &[u8], r: &Resolved) -> Compiled {
    compile(r, G502, SLOT, "Test", base, &[6, 11]).unwrap()
}

/// What the mouse holds when it holds exactly `image`.
fn held_from(image: &SaveImage) -> HeldSlot {
    HeldSlot {
        profile: Some(image.profile.clone()),
        macros: image
            .macros
            .iter()
            .map(|(s, b)| (*s, Some(b.clone())))
            .collect(),
    }
}

/// `profile` with `edit` applied to its body and a fresh CRC.
fn edited(profile: &[u8], edit: impl FnOnce(&mut Vec<u8>)) -> Vec<u8> {
    let mut body = profile[..253].to_vec();
    edit(&mut body);
    sector_with_crc(&body, 255)
}

fn run(held: &HeldSlot, compiled: &Compiled) -> OnboardDiff {
    diff(held, compiled, SLOT, SECTORS)
}

fn rows(d: &OnboardDiff) -> Vec<(&str, &str, &str)> {
    d.rows
        .iter()
        .map(|r| (r.setting.as_str(), r.profile.as_str(), r.mouse.as_str()))
        .collect()
}

fn once(steps: Vec<Step>) -> MacroDef {
    MacroDef::Once { steps }
}

/// G9 runs macro `m`, whose steps are `steps`.
fn g9_macro(steps: Vec<Step>) -> Compiled {
    let r = with_buttons(
        vec![("g9", ButtonAction::Macro("m".to_owned()))],
        vec![("m", once(steps))],
    );
    compile_over(&plain_base(), &r)
}

#[test]
fn identical_slots_have_no_rows() {
    let c = compile_over(&plain_base(), &nothing());
    let d = run(&held_from(&c.image), &c);
    assert_eq!(d.rows, []);
    assert!(d.matching > 0);
    assert_eq!(d.cannot_compare, None);
}

#[test]
fn report_rate_and_stage_differ() {
    let base = plain_base();
    let m = ResolvedMouse {
        report_rate: Some(src(1000)),
        stages: BTreeMap::from([(3, src(1600))]),
        ..ResolvedMouse::default()
    };
    let c = compile_over(&base, &resolved(m, Vec::new()));
    let held = HeldSlot {
        profile: Some(edited(&base, |b| {
            b[0] = 2; // 500 Hz
            b[7..9].copy_from_slice(&1200u16.to_le_bytes());
        })),
        macros: BTreeMap::new(),
    };
    let d = run(&held, &c);
    assert_eq!(
        rows(&d),
        [
            ("Report rate", "1000 Hz", "500 Hz"),
            ("DPI stage 3", "1600", "1200")
        ]
    );
    assert_eq!(d.matching, 38);
}

#[test]
fn default_and_shift_stage_differ() {
    let base = plain_base();
    let m = ResolvedMouse {
        default_stage: Some(src(4)),
        ..ResolvedMouse::default()
    };
    let c = compile_over(&base, &resolved(m, Vec::new()));
    let held = HeldSlot {
        profile: Some(edited(&base, |b| b[2] = 4)),
        macros: BTreeMap::new(),
    };
    let d = run(&held, &c);
    assert_eq!(
        rows(&d),
        [
            ("Default DPI stage", "stage 4", "stage 5"),
            ("Shift DPI stage", "stage 1", "stage 5")
        ]
    );
}

#[test]
fn a_button_row_names_the_button() {
    let base = plain_base();
    let r = with_buttons(vec![("g6", ButtonAction::Key(key("ctrl+v")))], Vec::new());
    let c = compile_over(&base, &r);
    let held = HeldSlot {
        profile: Some(edited(&base, |b| b[52..56].fill(0xFF))),
        macros: BTreeMap::new(),
    };
    // The G-Shift layer follows a button that has no G-Shift setting of its own.
    let want = [
        ("G6 button", "Ctrl+V", "Off"),
        ("G-Shift G6 button", "Ctrl+V", "F16"),
    ];
    assert_eq!(rows(&run(&held, &c)), want);
}

/// 0 and 1 both read as 1000 Hz, but a save writes 1: the byte differs, and the row says why.
#[test]
fn a_report_rate_stored_as_zero_is_a_difference() {
    let base = plain_base();
    let m = ResolvedMouse {
        report_rate: Some(src(1000)),
        ..ResolvedMouse::default()
    };
    let c = compile_over(&base, &resolved(m, Vec::new()));
    let held = HeldSlot {
        profile: Some(edited(&base, |b| b[0] = 0)),
        macros: BTreeMap::new(),
    };
    let d = run(&held, &c);
    assert_eq!(
        rows(&d),
        [("Report rate", "1000 Hz", "1000 Hz (stored as 0)")]
    );
}

#[test]
fn macro_steps_are_compared() {
    let c = g9_macro(vec![Step::Wait(50)]);
    let other = g9_macro(vec![Step::Wait(60)]);
    let held = HeldSlot {
        profile: Some(c.image.profile.clone()),
        macros: other
            .image
            .macros
            .iter()
            .map(|(s, b)| (*s, Some(b.clone())))
            .collect(),
    };
    let d = run(&held, &c);
    // G9 compiles into both layers, so both of its macros differ.
    let settings: Vec<_> = d.rows.iter().map(|r| r.setting.as_str()).collect();
    assert_eq!(settings, ["G9 macro", "G-Shift G9 macro"], "{:?}", d.rows);
    assert_eq!(d.rows[0].setting, "G9 macro");
    assert_ne!(d.rows[0].profile, d.rows[0].mouse);
    assert!(d.rows[0].profile.contains("50"), "{:?}", d.rows[0]);
    assert!(d.rows[0].mouse.contains("60"), "{:?}", d.rows[0]);
}

#[test]
fn a_macro_moved_with_the_same_steps_is_no_difference() {
    let c = g9_macro(vec![Step::Wait(50)]);
    let (sector, body) = c.image.macros[0].clone();
    // The same macro, one byte further into the sector, with the binding pointing there.
    let moved = {
        let mut b = vec![0xFF];
        b.extend_from_slice(&body[..body.len() - 2]);
        sector_with_crc(&b[..b.len() - 1], body.len())
    };
    let bytes = binding_bytes(&Binding::Macro { sector, offset: 1 });
    let held = HeldSlot {
        profile: Some(edited(&c.image.profile, |b| {
            b[64..68].copy_from_slice(&bytes);
            b[128..132].copy_from_slice(&bytes)
        })),
        macros: BTreeMap::from([(sector, Some(moved))]),
    };
    assert_eq!(run(&held, &c).rows, []);
}

#[test]
fn a_pointer_outside_the_slots_macro_sectors_differs() {
    let c = g9_macro(vec![Step::Wait(50)]);
    let outside = binding_bytes(&Binding::Macro {
        sector: 9,
        offset: 0,
    });
    let profile = edited(&c.image.profile, |b| {
        b[64..68].copy_from_slice(&outside);
        b[128..132].copy_from_slice(&outside);
    });
    assert_eq!(
        pointed_macro_sectors(&profile, SLOT, SECTORS),
        Vec::<u16>::new()
    );
    let held = HeldSlot {
        profile: Some(profile),
        macros: BTreeMap::new(),
    };
    let d = run(&held, &c);
    assert_eq!(d.cannot_compare, None);
    let rows: Vec<_> = d.rows.iter().map(|r| (&*r.setting, &*r.mouse)).collect();
    let outside = "macro outside this slot";
    assert_eq!(
        rows,
        [("G9 button", outside), ("G-Shift G9 button", outside)]
    );
}

#[test]
fn pointed_sectors_are_the_slots_own_and_sorted() {
    let c = g9_macro(vec![Step::Wait(50)]);
    let profile = edited(&c.image.profile, |b| {
        let two = binding_bytes(&Binding::StopMacro {
            sector: 11,
            offset: 0,
        });
        b[32..36].copy_from_slice(&two);
        let other = binding_bytes(&Binding::Macro {
            sector: 7,
            offset: 0,
        }); // slot 2's
        b[36..40].copy_from_slice(&other);
    });
    assert_eq!(pointed_macro_sectors(&profile, SLOT, SECTORS), [6, 11]);
}

#[test]
fn a_profile_sector_that_cant_be_trusted_cannot_compare() {
    let c = compile_over(&plain_base(), &nothing());
    let mut bad_crc = c.image.profile.clone();
    bad_crc[0] ^= 1;
    let truncated = c.image.profile[..100].to_vec();
    assert!(!crc_ok(&bad_crc));
    for profile in [None, Some(bad_crc), Some(truncated)] {
        let held = HeldSlot {
            profile,
            macros: BTreeMap::new(),
        };
        let d = run(&held, &c);
        assert!(d.cannot_compare.is_some(), "{d:?}");
        assert_eq!(d.rows, []);
    }
}

#[test]
fn a_macro_sector_that_cant_be_trusted_cannot_compare() {
    let c = g9_macro(vec![Step::Wait(50)]);
    let (sector, body) = c.image.macros[0].clone();
    let mut bad_crc = body.clone();
    bad_crc[0] ^= 1;
    let cases = [
        BTreeMap::from([(sector, None)]),
        BTreeMap::from([(sector, Some(bad_crc))]),
        BTreeMap::new(), // pointed at, never read
    ];
    for macros in cases {
        let held = HeldSlot {
            profile: Some(c.image.profile.clone()),
            macros,
        };
        let d = run(&held, &c);
        assert!(d.cannot_compare.is_some(), "{d:?}");
        assert_eq!(d.rows, []);
    }
}

#[test]
fn default_unset_values_never_differ() {
    let base = plain_base();
    let c = compile_over(&base, &nothing());
    let held = HeldSlot {
        profile: Some(base),
        macros: BTreeMap::new(),
    };
    let d = run(&held, &c);
    assert_eq!(d.rows, []);
    assert_eq!(d.cannot_compare, None);
}

#[test]
fn not_stored_lists_not_onboard_problems() {
    let mut c = compile_over(&plain_base(), &nothing());
    c.problems.push(ProfileProblem::NotOnboard {
        profile: ProfileId::default_id(),
        mouse: G502.to_owned(),
        button: "g5".to_owned(),
        why: "profile buttons would switch slots".to_owned(),
    });
    let d = run(&held_from(&c.image), &c);
    assert_eq!(d.not_stored, ["G5: profile buttons would switch slots"]);
}

#[test]
fn gshift_buttons_are_compared() {
    let base = plain_base();
    let m = ResolvedMouse {
        gshift: BTreeMap::from([("g4".to_owned(), src(ButtonAction::Key(key("ctrl+v"))))]),
        ..ResolvedMouse::default()
    };
    let c = compile_over(&base, &resolved(m, Vec::new()));
    let held = HeldSlot {
        profile: Some(base),
        macros: BTreeMap::new(),
    };
    let d = run(&held, &c);
    assert_eq!(d.rows.len(), 1, "{:?}", d.rows);
    assert_eq!(d.rows[0].setting, "G-Shift G4 button");
    assert_eq!(d.rows[0].profile, "Ctrl+V");
    assert_ne!(d.rows[0].mouse, "Ctrl+V");
    assert_eq!(d.matching, 39);
}

#[test]
fn gshift_macro_steps_are_compared() {
    let gshift_macro = |wait| {
        let m = ResolvedMouse {
            gshift: BTreeMap::from([("g9".to_owned(), src(ButtonAction::Macro("m".to_owned())))]),
            ..ResolvedMouse::default()
        };
        let macros = vec![("m", once(vec![Step::Wait(wait)]))];
        compile_over(&plain_base(), &resolved(m, macros))
    };
    let (c, other) = (gshift_macro(50), gshift_macro(60));
    let held = HeldSlot {
        profile: Some(c.image.profile.clone()),
        macros: other
            .image
            .macros
            .iter()
            .map(|(s, b)| (*s, Some(b.clone())))
            .collect(),
    };
    assert_eq!(pointed_macro_sectors(&c.image.profile, SLOT, SECTORS), [6]);
    let d = run(&held, &c);
    assert_eq!(d.rows.len(), 1, "{:?}", d.rows);
    assert_eq!(d.rows[0].setting, "G-Shift G9 macro");
    // A G-Shift macro whose sector can't be read is no match either.
    let held = HeldSlot {
        profile: Some(c.image.profile.clone()),
        macros: BTreeMap::from([(6, None)]),
    };
    assert!(run(&held, &c).cannot_compare.is_some());
}

#[test]
fn pointed_sectors_include_the_gshift_layer() {
    let c = g9_macro(vec![Step::Wait(50)]);
    let profile = edited(&c.image.profile, |b| {
        let stop = binding_bytes(&Binding::StopMacro {
            sector: 11,
            offset: 0,
        });
        b[96..100].copy_from_slice(&stop);
    });
    assert_eq!(pointed_macro_sectors(&profile, SLOT, SECTORS), [6, 11]);
}
