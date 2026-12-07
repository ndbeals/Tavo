use super::*;
use serde_json::json;

#[test]
fn combo_parsing() {
    assert_eq!(parse_combo("a"), Ok(KeyCombo { mods: 0, key: 0x04 }));
    assert_eq!(parse_combo("F16"), Ok(KeyCombo { mods: 0, key: 0x6B }));
    assert_eq!(parse_combo("ctrl+c"), Ok(KeyCombo { mods: 1, key: 0x06 }));
    assert_eq!(
        parse_combo("Ctrl+Shift+Esc"),
        Ok(KeyCombo { mods: 3, key: 0x29 })
    );
    assert_eq!(parse_combo("shift"), Ok(KeyCombo { mods: 2, key: 0 }));
    assert!(parse_combo("ctrl+").is_err());
    assert!(parse_combo("bogus").is_err());
    assert!(parse_combo("entr").unwrap_err().contains("enter"));
}

#[test]
fn combo_text_round_trips() -> Result<(), String> {
    for t in ["a", "f16", "ctrl+c", "shift"] {
        assert_eq!(parse_combo(&combo_text(&parse_combo(t)?)), parse_combo(t));
    }
    Ok(())
}

#[test]
fn media_names() {
    for (name, usage) in [
        ("play_pause", 0xCD),
        ("next", 0xB5),
        ("previous", 0xB6),
        ("stop", 0xB7),
        ("mute", 0xE2),
        ("volume_up", 0xE9),
        ("volume_down", 0xEA),
    ] {
        assert_eq!(parse_media(name), Ok(Media(usage)), "{name}");
        assert_eq!(media_name(Media(usage)), Some(name));
    }
    assert!(parse_media("bogus").is_err());
}

#[test]
fn button_names() {
    assert_eq!(button_number("g1"), Some(1));
    assert_eq!(button_number("G11"), Some(11));
    assert_eq!(button_number("g0"), None);
    assert_eq!(button_number("g17"), None);
    assert_eq!(button_number("left"), None);
}

#[test]
fn action_json_shapes() -> Result<(), String> {
    let key = ButtonAction::Key(parse_combo("ctrl+c")?);
    assert_eq!(serde_json::to_value(&key).unwrap(), json!({"key":"ctrl+c"}));
    assert_eq!(
        serde_json::to_value(ButtonAction::Off).unwrap(),
        json!("off")
    );
    let m = MacroDef::Once {
        steps: vec![Step::Wait(50)],
    };
    assert_eq!(
        serde_json::to_value(&m).unwrap(),
        json!({"kind":"once","steps":[{"wait":50}]})
    );
    let back: ButtonAction = serde_json::from_value(json!({"key":"ctrl+c"})).unwrap();
    assert_eq!(back, key);
    assert_eq!(action_text(&key), "key = \"ctrl+c\"");
    assert_eq!(action_text(&ButtonAction::Off), "\"off\"");
    for (action, value, text) in [
        (
            ButtonAction::GShift,
            json!({"gshift": true}),
            "gshift = true",
        ),
        (ButtonAction::Battery, json!("battery"), "\"battery\""),
        (
            ButtonAction::Profile(ProfileAction::Cycle),
            json!({"profile": "cycle"}),
            "profile = \"cycle\"",
        ),
        (
            ButtonAction::Profile(ProfileAction::Select(ProfileId::new("cs2").unwrap())),
            json!({"profile": "cs2"}),
            "profile = \"cs2\"",
        ),
    ] {
        assert_eq!(serde_json::to_value(&action).unwrap(), value);
        assert_eq!(
            serde_json::from_value::<ButtonAction>(value).unwrap(),
            action
        );
        assert_eq!(action_text(&action), text);
    }
    assert!(serde_json::from_value::<ButtonAction>(json!({"gshift": false})).is_err());
    Ok(())
}

#[test]
fn us_layout() {
    assert_eq!(us_char('a'), Some((0, 0x04)));
    assert_eq!(us_char('A'), Some((2, 0x04)));
    assert_eq!(us_char('!'), Some((2, 0x1E)));
    assert_eq!(us_char('é'), None);
}

#[test]
fn scan_codes_and_modifiers() {
    assert_eq!(scan_code(0x04), Some((0x1E, false)));
    assert_eq!(scan_code(0x50), Some((0x4B, true)));
    assert_eq!(modifier_usages(0b1011), vec![0xE0, 0xE1, 0xE3]);
    assert_eq!(media_vk(Media(0xCD)), Some(0xB3));
}

#[test]
fn modifiers_have_scan_codes() {
    // every modifier a combo can hold must be typeable, or software ctrl+c sends just c
    let codes: Vec<_> = modifier_usages(0x0F).into_iter().map(scan_code).collect();
    assert_eq!(
        codes,
        [
            Some((0x1D, false)),
            Some((0x2A, false)),
            Some((0x38, false)),
            Some((0x5B, true))
        ]
    );
}
