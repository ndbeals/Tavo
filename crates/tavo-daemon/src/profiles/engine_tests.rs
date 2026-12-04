use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use tavo_core::Lighting;
use tavo_core::config::{
    ActiveProfile, ActiveReason, AppSettings, Dpi, MouseSettings, Profile, ProfileId,
    ProfileProblem, default_profile,
};
use tavo_hidpp::fake::FakeControl;
use tavo_hidpp::fixtures::{
    Exchange, SECTOR1, directory, hex, profiles_descr, reply, sector_reads,
};
use tavo_ipc::{Event, Paths};
use tokio::sync::{broadcast, watch};

use super::*;
use crate::config::Config;
use crate::devices::DeviceManager;
use crate::devices::testing::{FakeOpener, added, g502_opener, next};

const G502: &str = "g502-lightspeed";
/// The fixture's onboard profile: default stage 5 of 400, 1200, 2400, 2600, 2900.
const ONBOARD_DPI: u16 = 2900;

fn id(s: &str) -> ProfileId {
    ProfileId::new(s).unwrap()
}

/// A child of default linked to `apps`, whose default stage `stage` is `dpi` on the G502.
fn profile(apps: &[&str], stage: u8, dpi: u16) -> Profile {
    let g502 = MouseSettings {
        dpi: Dpi {
            stages: BTreeMap::from([(stage, dpi)]),
            default_stage: Some(stage),
            shift: None,
        },
        ..MouseSettings::default()
    };
    Profile {
        parent: Some(ProfileId::default_id()),
        apps: apps.iter().map(|a| a.to_string()).collect(),
        mice: BTreeMap::from([(G502.to_owned(), g502)]),
        ..default_profile()
    }
}

/// An empty default profile and `profiles`.
fn config(profiles: Vec<(&str, Profile)>) -> Arc<Config> {
    let mut map = BTreeMap::from([(ProfileId::default_id(), default_profile())]);
    map.extend(profiles.into_iter().map(|(i, p)| (id(i), p)));
    Arc::new(Config {
        profiles: map,
        settings: AppSettings::default(),
    })
}

/// What a new mouse is asked: the profile directory (sector 1 enabled), then sector 1.
fn onboard_read() -> Vec<Exchange> {
    let mut s = vec![profiles_descr()];
    s.extend(sector_reads(0, &directory()));
    s.extend(sector_reads(1, &hex(SECTOR1)));
    s
}

/// setSensorDpi, then the read back.
fn set_dpi(dpi: u16) -> Vec<Exchange> {
    let [hi, lo] = dpi.to_be_bytes();
    vec![
        reply(0x0C, 3, &[0, hi, lo], &[]),
        reply(0x0C, 2, &[0], &[0, hi, lo]),
    ]
}

/// The DPIs sent with setSensorDpi, in order.
fn dpi_writes(ctl: &FakeControl) -> Vec<u16> {
    (ctl.writes().iter())
        .filter(|w| w[2] == 0x0C && w[3] >> 4 == 3)
        .map(|w| u16::from_be_bytes([w[5], w[6]]))
        .collect()
}

/// The setSensorDpi writes once there are `n`.
async fn dpi_writes_reach(ctl: &FakeControl, n: usize) -> Vec<u16> {
    let wait = async {
        while dpi_writes(ctl).len() < n {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(30), wait)
        .await
        .expect("DPI writes in time");
    dpi_writes(ctl)
}

fn became(want: ActiveProfile) -> impl Fn(&Event) -> bool {
    move |e| matches!(e, Event::ActiveProfile { active } if *active == want)
}

fn active(profile: &str, reason: ActiveReason) -> ActiveProfile {
    ActiveProfile {
        id: id(profile),
        reason,
    }
}

struct Rig {
    engine: ProfileEngine,
    manager: DeviceManager,
    events: broadcast::Receiver<Event>,
    config: watch::Sender<Arc<Config>>,
    focus: watch::Sender<Option<String>>,
    _dir: tempfile::TempDir,
}

/// A device manager over `opener` and an engine on `config`, nothing in focus.
fn rig(opener: Arc<FakeOpener>, config: Arc<Config>) -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let (events, rx) = broadcast::channel(64);
    let manager = DeviceManager::start(
        opener,
        events.clone(),
        &Paths::for_dir(dir.path().into()),
        |_| None,
    );
    let (config_tx, config_rx) = watch::channel(config);
    let (focus_tx, focus_rx) = watch::channel(None);
    let engine = ProfileEngine::start(config_rx, focus_rx, manager.clone(), events);
    Rig {
        engine,
        manager,
        events: rx,
        config: config_tx,
        focus: focus_tx,
        _dir: dir,
    }
}

#[tokio::test(start_paused = true)]
async fn focus_switch_applies_once() {
    let mut script = onboard_read();
    script.extend(set_dpi(ONBOARD_DPI));
    script.extend(set_dpi(800));
    let (opener, ctl) = g502_opener(1, script);
    let mut rig = rig(opener, config(vec![("cs2", profile(&["cs2.exe"], 2, 800))]));
    // default sets no DPI: the onboard profile's default stage
    assert_eq!(dpi_writes_reach(&ctl, 1).await, [ONBOARD_DPI]);

    rig.focus.send(Some(r"C:\x\cs2.exe".into())).unwrap();
    next(&mut rig.events, became(active("cs2", ActiveReason::App))).await;
    assert_eq!(dpi_writes_reach(&ctl, 2).await, [ONBOARD_DPI, 800]);

    rig.focus.send(Some(r"C:\x\cs2.exe".into())).unwrap();
    tokio::time::sleep(Duration::from_secs(5)).await;
    assert_eq!(dpi_writes(&ctl), [ONBOARD_DPI, 800]);
}

#[tokio::test(start_paused = true)]
async fn burst_applies_latest() {
    let mut script = onboard_read();
    script.extend(set_dpi(ONBOARD_DPI));
    script.extend(set_dpi(800));
    let (opener, ctl) = g502_opener(1, script);
    let profiles = vec![
        ("cs2", profile(&["cs2.exe"], 2, 800)),
        ("valorant", profile(&["valorant.exe"], 1, 1600)),
    ];
    let mut rig = rig(opener, config(profiles));
    dpi_writes_reach(&ctl, 1).await;

    for app in [r"C:\x\cs2.exe", r"C:\x\valorant.exe", r"C:\x\cs2.exe"] {
        rig.focus.send(Some(app.into())).unwrap();
    }
    next(&mut rig.events, became(active("cs2", ActiveReason::App))).await;
    dpi_writes_reach(&ctl, 2).await;
    tokio::time::sleep(Duration::from_secs(5)).await;
    assert_eq!(rig.engine.active(), active("cs2", ActiveReason::App));
    assert_eq!(
        dpi_writes(&ctl),
        [ONBOARD_DPI, 800],
        "valorant's DPI never sent"
    );
}

#[tokio::test(start_paused = true)]
async fn device_added_gets_active_profile() {
    let mut script = onboard_read();
    script.extend(set_dpi(800));
    let (opener, ctl) = g502_opener(1, script);
    // the mouse is asleep at start
    let receiver = opener.receivers.lock().unwrap().pop().unwrap();
    let mut rig = rig(opener.clone(), config(vec![("cs2", profile(&[], 2, 800))]));
    tokio::time::sleep(Duration::from_millis(1)).await;
    assert_eq!(
        rig.engine.pick(id("cs2")),
        Ok(active("cs2", ActiveReason::Manual))
    );

    opener.receivers.lock().unwrap().push(receiver);
    assert!(rig.manager.list().devices.is_empty(), "asks for a rescan");
    next(&mut rig.events, added).await;
    assert_eq!(dpi_writes_reach(&ctl, 1).await, [800]);
}

#[tokio::test(start_paused = true)]
async fn deleted_active_falls_back() {
    let opener = Arc::new(FakeOpener::default());
    let mut rig = rig(opener, config(vec![("cs2", profile(&[], 2, 800))]));
    assert!(rig.engine.pick(id("nope")).is_err());
    rig.engine.pick(id("cs2")).unwrap();
    next(&mut rig.events, became(active("cs2", ActiveReason::Manual))).await;

    rig.config.send(config(vec![])).unwrap();
    next(
        &mut rig.events,
        became(active("default", ActiveReason::Default)),
    )
    .await;
    assert_eq!(
        rig.engine.active(),
        active("default", ActiveReason::Default)
    );
}

#[tokio::test(start_paused = true)]
async fn unsupported_zone_is_a_warning() {
    let (opener, _ctl) = g502_opener(1, vec![]);
    let mut cfg = Arc::unwrap_or_clone(config(vec![]));
    let g502 = MouseSettings {
        lighting: BTreeMap::from([("zone-7".to_owned(), Lighting::Off)]),
        ..MouseSettings::default()
    };
    let default = cfg.profiles.get_mut(&ProfileId::default_id()).unwrap();
    default.mice.insert(G502.to_owned(), g502);
    let mut rig = rig(opener, Arc::new(cfg));
    next(&mut rig.events, added).await;

    let want = ProfileProblem::UnsupportedZone {
        profile: ProfileId::default_id(),
        mouse: G502.to_owned(),
        zone: "zone-7".to_owned(),
    };
    assert!(want.is_warning());
    assert_eq!(rig.engine.problems(), [want]);
}

#[tokio::test(start_paused = true)]
async fn config_problems_listed() {
    let mut cfg = Arc::unwrap_or_clone(config(vec![
        ("a", profile(&["cs2.exe"], 1, 400)),
        ("b", profile(&["CS2.exe"], 1, 400)),
        (
            "c",
            Profile {
                parent: Some(id("gone")),
                ..default_profile()
            },
        ),
    ]));
    cfg.settings.pinned = Some(id("gone"));
    cfg.settings.lighting_lock = Some(id("gone2"));
    let rig = rig(Arc::new(FakeOpener::default()), Arc::new(cfg));
    let problems = rig.engine.problems();
    for want in [
        ProfileProblem::MissingParent {
            profile: id("c"),
            parent: id("gone"),
        },
        ProfileProblem::DuplicateLink {
            profile: id("b"),
            app: "CS2.exe".into(),
        },
        ProfileProblem::MissingPinned {
            profile: id("gone"),
        },
        ProfileProblem::MissingLightingLock {
            profile: id("gone2"),
        },
    ] {
        assert!(!want.is_warning());
        assert!(problems.contains(&want), "{want:?} not in {problems:?}");
    }
    assert_eq!(problems.len(), 4, "{problems:?}");
}

/// Once stopped, the engine still picks profiles but writes nothing more.
#[tokio::test(start_paused = true)]
async fn stop_ends_writes() {
    let mut script = onboard_read();
    script.extend(set_dpi(ONBOARD_DPI));
    let (opener, ctl) = g502_opener(1, script);
    let rig = rig(opener, config(vec![("cs2", profile(&["cs2.exe"], 2, 800))]));
    assert_eq!(dpi_writes_reach(&ctl, 1).await, [ONBOARD_DPI]);

    rig.engine.stop().await;
    rig.focus.send(Some(r"C:\x\cs2.exe".into())).unwrap();
    rig.engine.pick(id("cs2")).unwrap();
    tokio::time::sleep(Duration::from_secs(5)).await;
    assert_eq!(dpi_writes(&ctl), [ONBOARD_DPI]);
}
