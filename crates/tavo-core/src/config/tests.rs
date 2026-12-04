use super::*;
use crate::ZoneLocation;
use serde_json::json;

#[test]
fn ids_refuse_reserved_windows_names() {
    for bad in ["con", "lpt1", "nul", "com9", "Con", "", "a b"] {
        assert!(ProfileId::new(bad).is_err(), "{bad}");
    }
    for ok in ["cs2", "con-2", "com10", "com0", "default"] {
        assert!(ProfileId::new(ok).is_ok(), "{ok}");
    }
    assert_eq!(ProfileId::default_id().as_str(), "default");
}

#[test]
fn model_key_slugs_device_names() {
    assert_eq!(model_key("G502 LIGHTSPEED"), "g502-lightspeed");
    assert_eq!(model_key("  PRO X  Superlight!"), "pro-x-superlight");
}

#[test]
fn zone_keys() {
    assert_eq!(zone_key(&ZoneLocation::Primary), "primary");
    assert_eq!(zone_key(&ZoneLocation::Logo), "logo");
    assert_eq!(zone_key(&ZoneLocation::Other(3)), "zone-3");
}

#[test]
fn edit_wire_shape() {
    let v = serde_json::to_value(Edit::Pin { profile: None }).unwrap();
    assert_eq!(v, json!({"type": "pin", "profile": null}));
}

#[test]
fn profile_auto_switch_defaults_true() {
    let p: Profile = serde_json::from_value(json!({"name": "x"})).unwrap();
    assert!(p.auto_switch);
}
