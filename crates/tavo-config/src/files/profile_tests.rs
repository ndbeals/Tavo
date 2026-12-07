//! The profile file against the spec's examples.

use tavo_core::Lighting;
use tavo_core::config::{
    ButtonAction, DpiAction, MacroDef, ProfileId, Settings, Step, parse_combo,
};

use super::*;
use crate::Severity;

/// The spec's *A profile* example.
const SPEC_EXAMPLE: &str = r##"version = 1
name = "Counter-Strike 2"
parent = "default"          # absent only in default.toml; default.toml may not have one
auto_switch = true          # false: trigger #5, never activated by an app link
apps = [
  'C:\Games\Steam\steamapps\common\Counter-Strike Global Offensive\',   # folder: trailing \
  'cs2.exe',                                                           # file name only
]
mice = {
  g502-lightspeed = {
    dpi = { stages = { 1 = 400, 2 = 800, 3 = 1600 }, default_stage = 2, shift = 400 },
    report_rate = 1000,
    lighting = {
      primary = { effect = "fixed", rgb = "#ff4000" },
      logo = { effect = "off" },
    },
    buttons = { g6 = { key = "f16" } },
  },
}
"##;

fn read(text: &str) -> ProfileFile {
    ProfileFile::read(text)
        .unwrap_or_else(|diagnostics| panic!("{diagnostics:#?}"))
        .value
}

/// The only error `text` gives.
fn only_error(text: &str) -> Diagnostic {
    let diagnostics = ProfileFile::read(text).expect_err("should not read");
    let errors: Vec<_> = diagnostics
        .into_iter()
        .filter(|d| d.severity == Severity::Error)
        .collect();
    let [error] = &errors[..] else {
        panic!("{errors:#?}");
    };
    error.clone()
}

#[test]
fn spec_example_reads() {
    let profile = read(SPEC_EXAMPLE).0;
    assert_eq!(profile.name, "Counter-Strike 2");
    assert_eq!(profile.parent, Some(ProfileId::default_id()));
    assert!(profile.auto_switch);
    assert_eq!(profile.apps.len(), 2);
    assert_eq!(profile.apps[1], "cs2.exe");
    let mouse = &profile.mice["g502-lightspeed"];
    assert_eq!(
        mouse.dpi.stages,
        [(1, 400), (2, 800), (3, 1600)].into_iter().collect()
    );
    assert_eq!(mouse.dpi.default_stage, Some(2));
    assert_eq!(mouse.dpi.shift, Some(400));
    assert_eq!(mouse.report_rate, Some(1000));
    assert_eq!(
        mouse.lighting["primary"],
        Lighting::Fixed {
            rgb: [0xff, 0x40, 0x00],
            brightness: 100
        }
    );
    assert_eq!(mouse.lighting["logo"], Lighting::Off);
}

#[test]
fn patch_adds_an_app_and_keeps_comments() {
    let mut file = read(SPEC_EXAMPLE);
    file.0.apps.push("game.exe".to_owned());
    let patched = file.patch(SPEC_EXAMPLE).unwrap();
    assert_eq!(read(&patched), file);
    for line in SPEC_EXAMPLE.lines().filter(|line| line.contains('#')) {
        assert!(patched.contains(line), "lost {line:?} in:\n{patched}");
    }
    // Everything but the `apps` array is as it was.
    let split = |text: &str| {
        let start = text.find("apps = [").unwrap();
        let end = start + text[start..].find("\n]\n").unwrap();
        (text[..start].to_owned(), text[end..].to_owned())
    };
    assert_eq!(split(&patched), split(SPEC_EXAMPLE));
    assert!(patched.contains("game.exe"));
}

/// An unknown key is a warning, as in OldProject, so a file from a newer version still loads and
/// patching keeps the key.
#[test]
fn unknown_key_is_a_warning_with_a_line() {
    let text =
        "version = 1\nname = \"a\"\nmice = {\n  g502-lightspeed = {\n    dpii = {},\n  },\n}\n";
    let warnings = ProfileFile::read(text).unwrap().warnings;
    let [warning] = &warnings[..] else {
        panic!("{warnings:#?}");
    };
    assert_eq!(warning.severity, Severity::Warning);
    assert_eq!(warning.line, 5, "{warning:#?}");
    assert!(warning.message.contains("`dpi`"), "{warning:#?}");
}

#[test]
fn bad_rgb_is_an_error() {
    let text = "version = 1\nname = \"a\"\n[mice.g502-lightspeed.lighting.primary]\neffect = \"fixed\"\nrgb = \"#ff40\"\n";
    let error = only_error(text);
    assert_eq!(error.line, 5, "{error:#?}");
}

/// The buttons spec's *File format* example, after a version and name.
const BUTTONS_EXAMPLE: &str = r##"version = 1
name = "Buttons"
onboard = 3                              # on-board profile in slot 3; absent = host-mode profile
mice = { g502-lightspeed = {
  buttons = {
    g1 = { mouse = "left" },             # left | right | middle | back | forward
    g4 = { key = "ctrl+c" },
    g6 = { dpi = "shift" },              # shift | next | previous | cycle | default
    g7 = { media = "play_pause" },
    g8 = { profile = "cycle" },          # cycle | previous | "<profile id>"
    g9 = { macro = "spray" },
    g10 = { tilt = "left" },             # left | right
    g5 = { stop = "run" },               # stops macro "run"
    g11 = { gshift = true },
    g3 = "off",                          # does nothing
    g2 = "battery",                      # shows the charge on the DPI lights
  },
  gshift = { g4 = { key = "ctrl+v" } },  # buttons left out act as normal
} }

macros = {
  spray = { kind = "while_held", steps = [{ tap = "a" }, { wait = 50 }] },
  gg    = { kind = "once", steps = [{ tap = "enter" }, { text = "gg wp" }, { tap = "enter" }] },
  run   = { kind = "toggle", steps = [{ down = "w" }, { wait = 2000 }, { up = "w" }] },
  combo = { kind = "sequence", press = [{ tap = "q" }], hold = [{ tap = "e" }, { wait = 100 }], release = [{ tap = "r" }] },
}
"##;

#[test]
fn reads_the_spec_example() {
    let parsed = ProfileFile::read(BUTTONS_EXAMPLE).unwrap_or_else(|d| panic!("{d:#?}"));
    assert_eq!(parsed.warnings, []);
    let profile = parsed.value.0;
    let key = |s: &str| parse_combo(s).unwrap();
    let mouse = &profile.mice["g502-lightspeed"];
    assert_eq!(mouse.buttons.len(), 11);
    assert_eq!(mouse.buttons["g2"], ButtonAction::Battery);
    assert_eq!(mouse.buttons["g4"], ButtonAction::Key(key("ctrl+c")));
    assert_eq!(mouse.buttons["g6"], ButtonAction::Dpi(DpiAction::Shift));
    assert_eq!(mouse.buttons["g3"], ButtonAction::Off);
    assert_eq!(mouse.buttons["g11"], ButtonAction::GShift);
    assert_eq!(mouse.gshift["g4"], ButtonAction::Key(key("ctrl+v")));
    assert_eq!(
        profile.macros["combo"],
        MacroDef::Sequence {
            press: vec![Step::Tap(key("q"))],
            hold: vec![Step::Tap(key("e")), Step::Wait(100)],
            release: vec![Step::Tap(key("r"))],
        }
    );
    assert_eq!(profile.macros.len(), 4);
    assert_eq!(profile.onboard, Some(3));
}

#[test]
fn button_mistakes_are_located() {
    let button = |line: &str| format!("version = 1\nname = \"a\"\n[mice.g502.buttons]\n{line}\n");
    for (text, line, column, message) in [
        (
            button(r#"g4 = { key = "ctrl+c", mouse = "left" }"#),
            4,
            6,
            "one table with one key",
        ),
        (button(r#"g4 = { keyy = "a" }"#), 4, 8, "did you mean `key`?"),
        (button(r#"g5 = { key = "bogus" }"#), 4, 14, "not a key"),
        (button(r#"g5 = { gshift = false }"#), 4, 17, "true"),
        (button(r#"foo = "off""#), 4, 1, "g1 to g16"),
        (button(r#"G4 = "off""#), 4, 1, "did you mean `g4`?"),
        (button(r#"g04 = "off""#), 4, 1, "did you mean `g4`?"),
        (
            "version = 1\nname = \"a\"\nonboard = 1\n".to_owned(),
            3,
            11,
            "onboard must be 2–5 (slot 1 is default's)",
        ),
        (
            "version = 1\nname = \"a\"\n[macros.combo]\nkind = \"sequence\"\nsteps = [{ tap = \"q\" }]\n"
                .to_owned(),
            5,
            9,
            "`press`, `hold` and `release`",
        ),
    ] {
        let error = only_error(&text);
        assert_eq!((error.line, error.column), (line, column), "{text}\n{error:#?}");
        assert!(error.message.contains(message), "{text}\n{error:#?}");
    }
}

#[test]
fn settings_defaults() {
    let settings = SettingsFile::read("version = 1\n").unwrap().value.0;
    assert_eq!(settings, Settings::default());
}
