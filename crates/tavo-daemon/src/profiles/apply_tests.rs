use std::collections::BTreeMap;

use tavo_core::config::{ProfileId, ResolvedMouse, Sourced};
use tavo_core::{
    Capabilities, DpiCaps, Lighting, LightingEffect, LightingZone, Mode, ZoneLocation,
};

use super::*;

fn src<T>(value: T) -> Sourced<T> {
    Sourced {
        value,
        from: ProfileId::default_id(),
    }
}

const RED: Lighting = Lighting::Fixed {
    rgb: [255, 0, 0],
    brightness: 100,
};

/// Zones Primary (0) and Logo (1).
fn caps() -> Capabilities {
    let zone = |index, location| LightingZone {
        index,
        location,
        effects: vec![LightingEffect::Off, LightingEffect::Fixed],
    };
    Capabilities {
        dpi: Some(DpiCaps {
            values: vec![400, 800, 1600],
        }),
        report_rates_hz: vec![1000],
        lighting: vec![zone(0, ZoneLocation::Primary), zone(1, ZoneLocation::Logo)],
        onboard_profiles: true,
        buttons: None,
        battery: true,
    }
}

/// Host mode: 800 DPI, 500 Hz, the identity remap table, primary fixed red.
fn host() -> Target {
    Target {
        onboard_slot: None,
        dpi: Some(800),
        report_rate: Some(500),
        remap: Some(vec![1, 2, 3, 4, 5]),
        lighting: vec![(0, RED)],
    }
}

fn onboard(slot: u8) -> Target {
    Target {
        onboard_slot: Some(slot),
        ..host()
    }
}

fn host_writes() -> Vec<Write> {
    vec![
        Write::Mode(Mode::Host),
        Write::Remap(vec![1, 2, 3, 4, 5]),
        Write::Spy(true),
        Write::ReportRate(500),
        Write::Dpi(800),
        Write::Lighting {
            zone: 0,
            lighting: RED,
        },
    ]
}

fn recorded(writes: Vec<Write>) -> Applied {
    let mut applied = Applied::default();
    writes.into_iter().for_each(|w| applied.record(w));
    applied
}

#[test]
fn host_target_order() {
    assert_eq!(
        plan_writes(&host(), false, &Applied::default()),
        host_writes()
    );
}

#[test]
fn onboard_target_order() {
    assert_eq!(
        plan_writes(&onboard(3), false, &Applied::default()),
        [
            Write::Spy(false),
            Write::Mode(Mode::Onboard),
            Write::Slot(3),
            Write::Lighting {
                zone: 0,
                lighting: RED
            }
        ]
    );
}

/// Back from slot 3: slot 1 first, then everything host mode needs, as on connect. The slot's own
/// DPI and report rate took over meanwhile, so they go again.
#[test]
fn leaving_onboard_writes_slot_1() {
    let mut applied = recorded(host_writes());
    for w in plan_writes(&onboard(3), false, &applied) {
        applied.record(w);
    }
    let mut want = vec![Write::Slot(1)];
    want.extend(host_writes());
    want.pop(); // lighting: unchanged
    assert_eq!(plan_writes(&host(), true, &applied), want);
}

#[test]
fn nothing_when_unchanged() {
    let mut applied = recorded(host_writes());
    assert_eq!(plan_writes(&host(), false, &applied), []);
    for w in plan_writes(&onboard(3), false, &applied) {
        applied.record(w);
    }
    assert_eq!(plan_writes(&onboard(3), false, &applied), []);
}

#[test]
fn zones_skip_unknown() {
    let r = ResolvedMouse {
        lighting: BTreeMap::from([
            ("primary".to_owned(), src(RED)),
            ("zone-7".to_owned(), src(RED)),
        ]),
        ..ResolvedMouse::default()
    };
    assert_eq!(zones(&r, &caps()), [(0, RED)]);
}

#[test]
fn disabled_profile_applies_every_zone_off() {
    let r = ResolvedMouse {
        lighting_off: Some(src(true)),
        lighting: BTreeMap::from([("primary".to_owned(), src(RED))]),
        ..ResolvedMouse::default()
    };
    assert_eq!(zones(&r, &caps()), [(0, Lighting::Off), (1, Lighting::Off)]);
}

#[test]
fn record_keeps_what_was_written() {
    let mut applied = Applied::default();
    applied.record(Write::Dpi(800));
    applied.record(Write::Lighting {
        zone: 1,
        lighting: Lighting::Off,
    });
    assert_eq!(
        applied,
        Applied {
            dpi: Some(800),
            lighting: BTreeMap::from([(1, Lighting::Off)]),
            ..Applied::default()
        }
    );
}
