use crate::*;
use serde_json::json;

#[test]
fn device_id_format() {
    assert_eq!(DeviceId::new(0x046D, 0xC539, 1).0, "046d:c539/1");
}

#[test]
fn binding_json_shape() {
    let v = serde_json::to_value(Binding::Macro {
        sector: 6,
        offset: 0,
    })
    .unwrap();
    assert_eq!(v, json!({"type":"macro","sector":6,"offset":0}));
}

#[test]
fn lighting_json_shape() {
    let v = serde_json::to_value(Lighting::Fixed {
        rgb: [255, 0, 0],
        brightness: 40,
    })
    .unwrap();
    assert_eq!(v, json!({"type":"fixed","rgb":[255,0,0],"brightness":40}));
    // Stored before it had a brightness.
    let old: Lighting = serde_json::from_value(json!({"type":"fixed","rgb":[255,0,0]})).unwrap();
    assert_eq!(
        old,
        Lighting::Fixed {
            rgb: [255, 0, 0],
            brightness: 100
        }
    );
}

#[test]
fn battery_roundtrip() {
    let b = Battery {
        millivolts: 4126,
        status: ChargeStatus::Discharging,
        critical: false,
        percent: Some(96),
    };
    let back: Battery = serde_json::from_str(&serde_json::to_string(&b).unwrap()).unwrap();
    assert_eq!(b, back);
}
