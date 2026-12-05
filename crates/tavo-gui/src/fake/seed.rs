//! The approved designs' sample data. All of it is made up: never real names or paths.

use std::collections::BTreeMap;
use std::time::{Duration, SystemTime};

use tavo_core::config::{Dpi, MouseSettings, Profile, ProfileId, default_profile, model_key};
use tavo_core::{
    Battery, Capabilities, ChargeStatus, DeviceId, DeviceInfo, DpiCaps, LightingEffect,
    LightingZone, Link, ZoneLocation,
};

use crate::protocol::{BatteryReading, DeviceKind, DeviceState, Presence};

const MOUSE: &str = "G502 LIGHTSPEED";

/// The app in focus.
pub(super) const APP: &str = "ExampleShooter.exe";

fn ago(minutes: u64) -> SystemTime {
    SystemTime::now() - Duration::from_secs(minutes * 60)
}

fn device(index: u8, name: &str, capabilities: Capabilities) -> DeviceInfo {
    DeviceInfo {
        id: DeviceId::new(0x046d, 0xc539, index),
        name: name.into(),
        link: Link::Receiver { pid: 0xc539, index },
        protocol: (4, 2),
        capabilities,
    }
}

fn no_capabilities() -> Capabilities {
    Capabilities {
        dpi: None,
        report_rates_hz: Vec::new(),
        lighting: Vec::new(),
        onboard_profiles: false,
        buttons: None,
        battery: true,
    }
}

fn reading(percent: u8, millivolts: u16) -> Option<BatteryReading> {
    Some(BatteryReading {
        battery: Battery {
            millivolts,
            status: ChargeStatus::NotCharging,
            critical: false,
            percent: Some(percent),
        },
        read_at: ago(3),
    })
}

pub(super) fn devices() -> Vec<DeviceState> {
    let zone = |index, location| LightingZone {
        index,
        location,
        effects: vec![
            LightingEffect::Off,
            LightingEffect::Fixed,
            LightingEffect::Cycle,
            LightingEffect::Breathing,
        ],
    };
    let mouse = Capabilities {
        dpi: Some(DpiCaps {
            values: (100..=25_600).step_by(50).collect(),
        }),
        report_rates_hz: vec![125, 250, 500, 1000],
        lighting: vec![zone(0, ZoneLocation::Primary), zone(1, ZoneLocation::Logo)],
        onboard_profiles: true,
        buttons: Some(11),
        battery: true,
    };
    vec![
        DeviceState {
            info: device(1, MOUSE, mouse),
            kind: DeviceKind::Mouse,
            presence: Presence::Connected,
            battery: reading(78, 4020),
            // Stage 3.
            dpi: Some(3200),
        },
        DeviceState {
            info: device(2, "G915 TKL", no_capabilities()),
            kind: DeviceKind::Keyboard,
            presence: Presence::Connected,
            battery: reading(41, 3800),
            dpi: None,
        },
        DeviceState {
            info: device(3, "PRO X Headset", no_capabilities()),
            kind: DeviceKind::Headset,
            presence: Presence::Offline { last_seen: ago(40) },
            battery: None,
            dpi: None,
        },
    ]
}

pub(super) fn id(id: &'static str) -> ProfileId {
    ProfileId::new(id).expect("a seed id is valid")
}

pub(super) fn profiles() -> BTreeMap<ProfileId, Profile> {
    let profile = |name: &str, parent: Option<&'static str>| Profile {
        name: name.into(),
        parent: parent.map(id),
        ..default_profile()
    };
    let mut shooter = profile("Shooter", Some("games"));
    shooter.apps = vec![
        r"D:\Games\ExampleShooter\ExampleShooter.exe".into(),
        r"D:\Games\Arena\".into(),
    ];
    let stages = [800, 1600, 3200, 6400, 12000];
    let dpi = Dpi {
        stages: (1..).zip(stages).collect(),
        default_stage: Some(2),
        shift: None,
    };
    let settings = MouseSettings {
        dpi,
        ..Default::default()
    };
    shooter.mice.insert(model_key(MOUSE), settings);
    BTreeMap::from([
        (ProfileId::default_id(), default_profile()),
        (id("desktop"), profile("Desktop", None)),
        (id("browser"), profile("Browser", Some("desktop"))),
        (id("games"), profile("Games", None)),
        (id("shooter"), shooter),
        (id("strategy"), profile("Strategy", Some("games"))),
        (id("racing"), profile("Racing", Some("games"))),
    ])
}
