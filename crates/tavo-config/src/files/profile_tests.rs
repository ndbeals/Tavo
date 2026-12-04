//! The profile file against the spec's examples.

use tavo_core::Lighting;
use tavo_core::config::{AppSettings, ProfileId};
use serde_json::json;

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
    buttons = { g6 = { type = "key", key = "F16" } },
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
            rgb: [0xff, 0x40, 0x00]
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

#[test]
fn buttons_keep_any_value() {
    let text = "version = 1\nname = \"a\"\n[mice.g502-lightspeed]\nbuttons = { g6 = { type = \"key\", key = \"F16\" } }\n";
    let mut file = read(text);
    let buttons = &file.0.mice["g502-lightspeed"].buttons;
    assert_eq!(buttons["g6"], json!({ "type": "key", "key": "F16" }));
    file.0.name = "b".to_owned();
    let patched = file.patch(text).unwrap();
    assert_eq!(patched, text.replace("\"a\"", "\"b\""));
    assert_eq!(read(&patched), file);
}

#[test]
fn settings_defaults() {
    let settings = SettingsFile::read("version = 1\n").unwrap().value.0;
    assert_eq!(
        settings,
        AppSettings {
            auto_switch: true,
            pinned: None,
            lighting_lock: None,
        }
    );
}
