//! The approved designs' sample data. All of it is made up: never real names or paths.

use std::collections::BTreeMap;
use std::time::{Duration, SystemTime};

use tavo_core::config::{
    ButtonAction, Dpi, DpiAction, MacroDef, MouseButton, MouseSettings, Profile, ProfileId, Step,
    Tilt, default_profile, model_key, parse_combo, parse_media,
};
use tavo_core::{
    Battery, Capabilities, ChargeStatus, DeviceId, DeviceInfo, DpiCaps, LightingEffect,
    LightingZone, Link, ZoneLocation,
};

use super::daemon::Extra;
use crate::protocol::{
    Backup, BatteryReading, DaemonSettings, DeviceKind, DeviceState, Effect, Game, Presence,
    RunningApp, Settings, Store, ZoneLighting,
};

pub(super) const MOUSE: &str = "G502 LIGHTSPEED";

/// The app in focus.
pub(super) const APP: &str = "ExampleShooter.exe";

/// 26's running apps, in its order.
pub(super) fn running_apps() -> Vec<RunningApp> {
    [
        r"C:\Program Files\ExampleBrowser\ExampleBrowser.exe",
        r"D:\Games\ExampleShooter\ExampleShooter.exe",
        r"C:\Program Files\ExampleChat\ExampleChat.exe",
        r"C:\Program Files\ExampleEditor\ExampleEditor.exe",
    ]
    .map(|path| RunningApp {
        name: path.rsplit('\\').next().unwrap_or(path).into(),
        path: path.into(),
    })
    .into()
}

pub(super) fn ago(minutes: u64) -> SystemTime {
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

/// The screens give Shooter's and Games' settings, and only a count for the others: what those
/// set is made up to match the count.
pub(super) fn profiles() -> BTreeMap<ProfileId, Profile> {
    use ButtonAction::{Dpi as DpiButton, Macro, Mouse, Tilt as TiltButton};
    let profile = |name: &str, parent: Option<&'static str>| Profile {
        name: name.into(),
        parent: parent.map(id),
        ..default_profile()
    };
    let with = |mut p: Profile, settings: MouseSettings| {
        p.mice.insert(model_key(MOUSE), settings);
        p
    };
    let buttons = |bound: Vec<(u8, ButtonAction)>| {
        let named = bound.into_iter().map(|(n, a)| (format!("g{n}"), a));
        named.collect::<BTreeMap<_, _>>()
    };
    let key = |text| ButtonAction::Key(parse_combo(text).expect("a seed key"));
    let media = |text| ButtonAction::Media(parse_media(text).expect("a seed media key"));
    let stages = |dpi: &[u16]| (1..).zip(dpi.iter().copied()).collect();

    let mut default = with(
        default_profile(),
        MouseSettings {
            dpi: Dpi {
                stages: stages(&[400, 800, 1600]),
                default_stage: Some(2),
                shift: None,
            },
            buttons: buttons(vec![
                (1, Mouse(MouseButton::Left)),
                (2, Mouse(MouseButton::Right)),
                (3, Mouse(MouseButton::Middle)),
                (4, Mouse(MouseButton::Back)),
                (5, Mouse(MouseButton::Forward)),
                (7, DpiButton(DpiAction::Previous)),
                (8, DpiButton(DpiAction::Next)),
                (10, TiltButton(Tilt::Right)),
                (11, TiltButton(Tilt::Left)),
            ]),
            ..Default::default()
        },
    );
    default.macros = macros();

    let desktop = with(
        profile("Desktop", None),
        MouseSettings {
            report_rate: Some(125),
            buttons: buttons(vec![(7, media("volume_down")), (8, media("volume_up"))]),
            ..Default::default()
        },
    );
    let browser = with(
        profile("Browser", Some("desktop")),
        MouseSettings {
            buttons: buttons(vec![(10, key("ctrl+tab")), (11, key("ctrl+shift+tab"))]),
            ..Default::default()
        },
    );
    let games = with(
        profile("Games", None),
        MouseSettings {
            dpi: Dpi {
                shift: Some(800),
                ..Default::default()
            },
            report_rate: Some(1000),
            buttons: buttons(vec![(6, DpiButton(DpiAction::Shift))]),
            ..Default::default()
        },
    );
    let mut shooter = with(
        profile("Shooter", Some("games")),
        MouseSettings {
            dpi: Dpi {
                stages: stages(&[800, 1600, 3200, 6400, 12000]),
                default_stage: Some(2),
                shift: Some(400),
            },
            buttons: buttons(vec![
                (6, DpiButton(DpiAction::Shift)),
                (9, Macro("Reload burst".into())),
            ]),
            ..Default::default()
        },
    );
    shooter.apps = vec![r"D:\Games\ExampleShooter\ExampleShooter.exe".into()];
    shooter.running_apps = vec![r"D:\Games\Arena\".into()];
    shooter.onboard = Some(2);
    let strategy = with(
        profile("Strategy", Some("games")),
        MouseSettings {
            buttons: buttons(vec![
                (4, key("f1")),
                (5, key("f2")),
                (7, key("1")),
                (8, key("2")),
                (11, key("3")),
            ]),
            ..Default::default()
        },
    );
    let mut racing = with(
        profile("Racing", Some("games")),
        MouseSettings {
            buttons: buttons(vec![(3, key("space")), (4, key("q")), (5, key("e"))]),
            ..Default::default()
        },
    );
    racing.onboard = Some(3);

    BTreeMap::from([
        (ProfileId::default_id(), default),
        (id("desktop"), desktop),
        (id("browser"), browser),
        (id("games"), games),
        (id("shooter"), shooter),
        (id("strategy"), strategy),
        (id("racing"), racing),
    ])
}

/// Screen 15's macros. "Ping spam" is a toggle, and one click step stands for down, delay, up.
fn macros() -> BTreeMap<String, MacroDef> {
    let key = |text| parse_combo(text).expect("a seed key");
    let click = Step::Click;
    [
        (
            "Reload burst",
            MacroDef::WhileHeld {
                steps: vec![
                    Step::Down(key("r")),
                    Step::Wait(40),
                    Step::Up(key("r")),
                    Step::Wait(40),
                    click(MouseButton::Left),
                ],
            },
        ),
        (
            "Craft stack",
            MacroDef::Sequence {
                press: vec![Step::Down(key("shift"))],
                hold: vec![click(MouseButton::Left), Step::Wait(100)],
                release: vec![Step::Up(key("shift"))],
            },
        ),
        (
            "Hold sprint",
            MacroDef::Toggle {
                steps: vec![Step::Down(key("shift")), Step::Wait(100)],
            },
        ),
        (
            "Ping spam",
            MacroDef::Toggle {
                steps: vec![click(MouseButton::Middle), Step::Wait(500)],
            },
        ),
        (
            "Signature",
            MacroDef::Once {
                steps: vec![Step::Text("gg, well played".into())],
            },
        ),
    ]
    .map(|(name, def)| (name.to_owned(), def))
    .into()
}

/// What core's `Profile` has no field for yet.
pub(super) fn overlay() -> BTreeMap<ProfileId, Extra> {
    let zone = |name: &str, effect, rgb, period_ms, brightness| {
        let lighting = ZoneLighting {
            effect,
            rgb,
            period_ms,
            brightness,
        };
        BTreeMap::from([(name.to_owned(), lighting)])
    };
    let fixed = |rgb| Extra {
        lighting: zone("logo", Effect::Fixed, rgb, 0, 100),
        ..Default::default()
    };
    BTreeMap::from([
        (ProfileId::default_id(), fixed([0x7A, 0xA2, 0xF7])),
        (
            id("desktop"),
            Extra {
                lighting: zone("logo", Effect::Off, [0; 3], 0, 100),
                ..Default::default()
            },
        ),
        (
            id("games"),
            Extra {
                lighting: zone("primary", Effect::Cycle, [0; 3], 10_000, 50),
                ..Default::default()
            },
        ),
        (
            id("shooter"),
            Extra {
                lighting: zone("logo", Effect::Breathing, [0xFF, 0x6B, 0x6B], 4000, 80),
                // Screen 16's "Lighting · on".
                lighting_off: Some(false),
            },
        ),
        (id("racing"), fixed([0xE0, 0xAF, 0x68])),
    ])
}

/// Screen 18b's values.
pub(super) fn settings() -> Settings {
    Settings {
        daemon: DaemonSettings {
            never_switch_apps: vec!["ExampleOverlay.exe".into(), "ExampleLauncher.exe".into()],
            backup_keep: 20,
            lights_off_on_lock: true,
            ..Default::default()
        },
        ..Default::default()
    }
}

/// 22's games, in its order. Which have a profile is found at scan time.
pub(super) fn games() -> Vec<Game> {
    [
        (
            "Example Racer",
            r"D:\Games\Steam\ExampleRacer",
            Store::Steam,
        ),
        ("Star Frontier", r"D:\Games\Epic\StarFrontier", Store::Epic),
        ("Arena Tactics", r"D:\Games\GOG\ArenaTactics", Store::Gog),
        ("ExampleShooter", r"D:\Games\ExampleShooter", Store::Steam),
        (
            "Kingdom Builder",
            r"D:\Games\Xbox\KingdomBuilder",
            Store::Xbox,
        ),
    ]
    .map(|(name, dir, store)| Game {
        name: name.into(),
        dir: dir.into(),
        store,
        profile: None,
    })
    .into()
}

/// "Copy diagnostic report".
pub(super) const REPORT: &str = concat!(
    tavo_core::product_name!(),
    " diagnostic report (made-up sample data)\n\
    version: 0.1.0\n\
    config problems: none\n\
    recent log:\n\
    INFO tavod: started\n"
);

/// Screen 18b's three backups, newest first.
pub(super) fn backups() -> Vec<Backup> {
    [("backup-3", 3), ("backup-2", 13), ("backup-1", 43)]
        .map(|(name, minutes)| Backup {
            name: name.into(),
            taken: ago(minutes),
            settings: true,
            profiles: 7,
        })
        .into()
}
