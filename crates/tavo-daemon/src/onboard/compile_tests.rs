use std::collections::BTreeMap;

use tavo_core::config::{
    ButtonAction, KeyCombo, MacroDef, ProfileAction, ProfileId, ProfileProblem, Resolved,
    ResolvedMouse, Sourced, Step, parse_combo,
};
use tavo_hidpp::decode::crc_ok;
use tavo_hidpp::fixtures::{SECTOR1, hex};

use super::*;

const G502: &str = "g502-lightspeed";

fn src<T>(value: T) -> Sourced<T> {
    Sourced {
        value,
        from: ProfileId::default_id(),
    }
}

fn key(s: &str) -> KeyCombo {
    parse_combo(s).unwrap()
}

fn set(list: Vec<(&str, ButtonAction)>) -> BTreeMap<String, Sourced<ButtonAction>> {
    list.into_iter()
        .map(|(b, a)| (b.to_owned(), src(a)))
        .collect()
}

fn macro_(name: &str) -> ButtonAction {
    ButtonAction::Macro(name.to_owned())
}

/// `default` with `m` for the G502 and `macros`.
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

fn buttons(list: Vec<(&str, ButtonAction)>, macros: Vec<(&str, MacroDef)>) -> Resolved {
    let m = ResolvedMouse {
        buttons: set(list),
        ..ResolvedMouse::default()
    };
    resolved(m, macros)
}

/// Slot 1 over the captured sector 1, macros in sectors 6 and 11.
fn run(r: &Resolved) -> Compiled {
    compile(r, G502, 1, "Test", &hex(SECTOR1), &[6, 11]).unwrap()
}

fn not_onboard(c: &Compiled) -> Vec<&str> {
    c.problems
        .iter()
        .filter_map(|p| match p {
            ProfileProblem::NotOnboard { button, .. } => Some(button.as_str()),
            _ => None,
        })
        .collect()
}

/// Bindings to firmware macros (sector 1's G9 in both areas) point at sectors saves rewrite.
fn firmware_macros(c: &Compiled) -> Vec<&str> {
    c.problems
        .iter()
        .filter_map(|p| match p {
            ProfileProblem::FirmwareMacroButton { button, .. } => Some(button.as_str()),
            _ => None,
        })
        .collect()
}

#[test]
fn nothing_set_keeps_base() {
    let base = hex(SECTOR1);
    let c = run(&resolved(ResolvedMouse::default(), Vec::new()));
    let p = &c.image.profile;
    assert_eq!(p.len(), base.len());
    assert_eq!(p[..64], base[..64]);
    assert_eq!(p[68..128], base[68..128]);
    assert_eq!(p[132..160], base[132..160]);
    assert_eq!(p[208..253], base[208..253]);
    assert!(crc_ok(p));
    assert_eq!(c.image.slot, 1);
    assert!(c.image.macros.is_empty());
    assert_eq!(firmware_macros(&c), ["g9"]);
    assert_eq!(c.problems.len(), 1, "{:?}", c.problems);
}

#[test]
fn base_macro_buttons_are_disabled() {
    let mut base = hex(SECTOR1);
    base[56..60].copy_from_slice(&[0x00, 0x07, 0x00, 0x00]);
    base[124..128].copy_from_slice(&[0x10, 0x07, 0x00, 0x00]);
    let c = compile(
        &resolved(ResolvedMouse::default(), Vec::new()),
        G502,
        2,
        "T",
        &base,
        &[7, 12],
    )
    .unwrap();
    let p = &c.image.profile;
    assert_eq!(p[56..60], [0xFF; 4]);
    assert_eq!(p[64..68], [0xFF; 4]);
    assert_eq!(p[120..124], [0x90, 0x05, 0x00, 0x00]);
    assert_eq!(p[124..128], [0xFF; 4]);
    assert_eq!(p[128..132], [0xFF; 4]);
    assert_eq!(firmware_macros(&c), ["g7", "g9", "g8"]);
}

#[test]
fn name_is_utf16_zero_padded() {
    let c = run(&resolved(ResolvedMouse::default(), Vec::new()));
    let mut want = vec![0u8; 48];
    want[..8].copy_from_slice(&[b'T', 0, b'e', 0, b's', 0, b't', 0]);
    assert_eq!(c.image.profile[160..208], want);
    let long = "x".repeat(30);
    let c = compile(
        &resolved(ResolvedMouse::default(), Vec::new()),
        G502,
        1,
        &long,
        &hex(SECTOR1),
        &[6, 11],
    )
    .unwrap();
    assert_eq!(c.image.profile[160..208], [b'x', 0].repeat(24));
}

#[test]
fn fields_land_where_the_layout_says() {
    let m = ResolvedMouse {
        report_rate: Some(src(1000)),
        stages: BTreeMap::from([(1, src(400)), (2, src(800)), (3, src(1600))]),
        default_stage: Some(src(2)),
        shift: Some(src(400)),
        buttons: set(vec![("g6", ButtonAction::Key(key("f16")))]),
        gshift: set(vec![("g4", ButtonAction::Key(key("ctrl+v")))]),
        ..ResolvedMouse::default()
    };
    let c = run(&resolved(m, Vec::new()));
    let p = &c.image.profile;
    assert_eq!(p[0], 1);
    assert_eq!(p[1], 1);
    assert_eq!(p[2], 0);
    assert_eq!(p[3..9], [0x90, 0x01, 0x20, 0x03, 0x40, 0x06]);
    assert_eq!(p[52..56], [0x80, 0x02, 0x00, 0x6B]);
    assert_eq!(p[108..112], [0x80, 0x02, 0x01, 0x19]);
    // G-Shift's G6 is the normal set's.
    assert_eq!(p[116..120], [0x80, 0x02, 0x00, 0x6B]);
    assert!(crc_ok(p));
    assert_eq!(firmware_macros(&c), ["g9"]);
    assert_eq!(c.problems.len(), 1, "{:?}", c.problems);
}

#[test]
fn extra_stages_and_unknown_shift_are_not_onboard() {
    let base = hex(SECTOR1);
    let m = ResolvedMouse {
        stages: BTreeMap::from([(6, src(3200))]),
        shift: Some(src(123)),
        ..ResolvedMouse::default()
    };
    let c = run(&resolved(m, Vec::new()));
    assert_eq!(c.image.profile[..32], base[..32]);
    assert_eq!(not_onboard(&c).len(), 2, "{:?}", c.problems);
}

#[test]
fn while_held_macro_matches_proven_bytes() {
    let spray = MacroDef::WhileHeld {
        steps: vec![Step::Tap(key("a")), Step::Wait(50)],
    };
    let c = run(&buttons(
        vec![("g9", macro_("spray"))],
        vec![("spray", spray)],
    ));
    let (sector, bytes) = &c.image.macros[0];
    assert_eq!(*sector, 6);
    assert_eq!(bytes.len(), 255);
    assert!(bytes.starts_with(&hex("43000440001444000440003202FF")));
    assert!(crc_ok(bytes));
    assert_eq!(c.image.profile[64..68], [0x00, 0x06, 0x00, 0x00]);
    assert_eq!(c.image.macros.len(), 1);
}

#[test]
fn toggle_needs_a_stop_button() {
    let run_ = MacroDef::Toggle {
        steps: vec![Step::Tap(key("a"))],
    };
    let c = run(&buttons(vec![("g9", macro_("run"))], vec![("run", run_)]));
    assert_eq!(c.image.profile[64..68], [0xFF; 4]);
    assert!(c.image.macros.is_empty());
    assert_eq!(
        c.problems,
        [ProfileProblem::ToggleWithoutStop {
            profile: ProfileId::default_id(),
            name: "run".into(),
        }]
    );
}

#[test]
fn stop_binding_points_at_the_macro() {
    let first = MacroDef::Once {
        steps: vec![Step::Tap(key("b"))],
    };
    let run_ = MacroDef::Toggle {
        steps: vec![Step::Tap(key("a"))],
    };
    let r = buttons(
        vec![
            ("g4", macro_("first")),
            ("g5", ButtonAction::Stop("run".into())),
            ("g9", macro_("run")),
        ],
        vec![("first", first), ("run", run_)],
    );
    let c = run(&r);
    let p = &c.image.profile;
    assert_eq!(p[44..48], [0x00, 0x06, 0x00, 0x00]);
    assert_eq!(p[48..52], [0x10, 0x06, 0x00, 0x0A]);
    assert_eq!(p[64..68], [0x00, 0x06, 0x00, 0x0A]);
    let (sector, bytes) = &c.image.macros[0];
    assert_eq!(*sector, 6);
    assert!(bytes.starts_with(&hex("430005400014440005FF43000440001444000403FF")));
    assert!(c.problems.is_empty(), "{:?}", c.problems);
}

#[test]
fn profile_buttons_and_sequences_are_not_onboard() {
    let seq = MacroDef::Sequence {
        press: vec![Step::Tap(key("a"))],
        hold: Vec::new(),
        release: Vec::new(),
    };
    let r = buttons(
        vec![
            ("g7", ButtonAction::Profile(ProfileAction::Cycle)),
            ("g8", macro_("seq")),
        ],
        vec![("seq", seq)],
    );
    let c = run(&r);
    let p = &c.image.profile;
    assert_eq!(p[56..64], [0xFF; 8]);
    assert_eq!(p[120..128], [0xFF; 8]);
    assert!(c.image.macros.is_empty());
    // Once each, though the G-Shift area repeats them.
    assert_eq!(not_onboard(&c), ["g7", "g8"]);
}

#[test]
fn text_skips_chars_with_no_us_key() {
    let hi = MacroDef::Once {
        steps: vec![Step::Text("Hé".into())],
    };
    let c = run(&buttons(vec![("g9", macro_("hi"))], vec![("hi", hi)]));
    let (_, bytes) = &c.image.macros[0];
    assert!(bytes.starts_with(&hex("43020B40001444020BFF")));
    assert_eq!(not_onboard(&c), ["g9"]);
}

#[test]
fn macro_sectors_by_slot() {
    assert_eq!(macro_sectors(1, 16), [6, 11]);
    assert_eq!(macro_sectors(5, 16), [10, 15]);
    assert_eq!(macro_sectors(3, 8), Vec::<u16>::new());
}

#[test]
fn macros_that_dont_fit_are_an_error() {
    let long = MacroDef::Once {
        steps: vec![Step::Text("a".repeat(40))],
    };
    let r = buttons(vec![("g9", macro_("long"))], vec![("long", long)]);
    assert!(compile(&r, G502, 1, "T", &hex(SECTOR1), &[6, 11]).is_err());
    let short = MacroDef::Once {
        steps: vec![Step::Tap(key("a"))],
    };
    let r = buttons(vec![("g9", macro_("short"))], vec![("short", short)]);
    assert!(compile(&r, G502, 1, "T", &hex(SECTOR1), &[]).is_err());
}
