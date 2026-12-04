use std::collections::BTreeMap;

use tavo_core::config::{ProfileId, ResolvedMouse, Sourced};
use tavo_core::{Capabilities, DpiCaps, Lighting, LightingEffect, LightingZone, ZoneLocation};

use super::*;

fn src<T>(value: T) -> Sourced<T> {
    Sourced {
        value,
        from: ProfileId::default_id(),
    }
}

const RED: Lighting = Lighting::Fixed { rgb: [255, 0, 0] };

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

/// Stage 2 = 800 as the default stage, primary fixed red.
fn resolved() -> ResolvedMouse {
    ResolvedMouse {
        stages: BTreeMap::from([(2, src(800))]),
        default_stage: Some(src(2)),
        lighting: BTreeMap::from([("primary".to_owned(), src(RED))]),
        ..ResolvedMouse::default()
    }
}

#[test]
fn writes_dpi_and_set_zones() {
    let writes = plan_writes(Some(&resolved()), &caps(), None, &Applied::default());
    assert_eq!(
        writes,
        [
            Write::Dpi(800),
            Write::Lighting {
                zone: 0,
                lighting: RED
            }
        ]
    );
}

#[test]
fn nothing_when_unchanged() {
    let applied = Applied {
        dpi: Some(800),
        lighting: BTreeMap::from([(0, RED)]),
    };
    assert_eq!(
        plan_writes(Some(&resolved()), &caps(), Some(1600), &applied),
        []
    );
}

#[test]
fn onboard_dpi_when_unset() {
    let applied = Applied::default();
    assert_eq!(
        plan_writes(None, &caps(), Some(1600), &applied),
        [Write::Dpi(1600)]
    );
    let no_stages = ResolvedMouse::default();
    assert_eq!(
        plan_writes(Some(&no_stages), &caps(), Some(1600), &applied),
        [Write::Dpi(1600)]
    );
}

#[test]
fn unknown_zone_skipped() {
    let r = ResolvedMouse {
        lighting: BTreeMap::from([("zone-7".to_owned(), src(RED))]),
        ..ResolvedMouse::default()
    };
    assert_eq!(
        plan_writes(Some(&r), &caps(), None, &Applied::default()),
        []
    );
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
        }
    );
}
