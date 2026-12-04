use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use tavo_core::Lighting;
use tavo_core::config::{
    ActiveProfile, ActiveReason, AppSettings, Dpi, MouseSettings, Profile, ProfileId,
    ProfileProblem, default_profile,
};
use tavo_hidpp::Connection;
use tavo_hidpp::fake::{Collection, FakeControl, scripted};
use tavo_hidpp::fixtures::{
    Exchange, MOUSE, SECTOR1, directory, g502_script, hex, profiles_descr, reply, sector_reads,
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

/// setSensorDpi answered "device offline", as the receiver does for a sleeping mouse.
fn set_dpi_offline(dpi: u16) -> Exchange {
    let (prefix, _) = set_dpi(dpi).remove(0);
    let offline = vec![0x10, prefix[1], 0x8F, prefix[2], prefix[3], 0x09, 0];
    (prefix, vec![(Collection::Short, offline)])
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

/// A write the sleeping mouse misses leaves nothing recorded, and goes again on the retry timer
/// until it lands; then the retries stop.
#[tokio::test(start_paused = true)]
async fn failed_write_is_retried() {
    let mut script = onboard_read();
    script.push(set_dpi_offline(ONBOARD_DPI));
    script.extend(set_dpi(ONBOARD_DPI));
    let (opener, ctl) = g502_opener(1, script);
    let _rig = rig(opener, config(vec![]));
    assert_eq!(dpi_writes_reach(&ctl, 1).await, [ONBOARD_DPI]);

    tokio::time::sleep(Duration::from_secs(4)).await;
    assert_eq!(
        dpi_writes(&ctl),
        [ONBOARD_DPI],
        "not before the retry is due"
    );
    assert_eq!(dpi_writes_reach(&ctl, 2).await, [ONBOARD_DPI, ONBOARD_DPI]);
    tokio::time::sleep(Duration::from_secs(30)).await;
    assert_eq!(
        dpi_writes(&ctl),
        [ONBOARD_DPI, ONBOARD_DPI],
        "landed: no more"
    );
}

/// A removed mouse is not retried: a retry would ask the manager for it, and the manager, with no
/// device left, would rescan and find the receiver put back.
#[tokio::test(start_paused = true)]
async fn retry_stops_on_removal() {
    let mut script = onboard_read();
    script.push(set_dpi_offline(ONBOARD_DPI));
    let (opener, ctl) = g502_opener(1, script);
    let mut rig = rig(opener.clone(), config(vec![]));
    dpi_writes_reach(&ctl, 1).await;

    // the retry finds the receiver gone, which removes the mouse
    ctl.unplug();
    next(&mut rig.events, |e| {
        matches!(e, Event::DeviceRemoved { .. })
    })
    .await;
    let (fresh, _fresh_ctl) = g502_opener(1, onboard_read());
    let receiver = fresh.receivers.lock().unwrap().pop().unwrap();
    *opener.receivers.lock().unwrap() = vec![receiver];
    tokio::time::sleep(Duration::from_secs(30)).await;
    while let Ok(e) = rig.events.try_recv() {
        assert!(!added(&e), "a retry asked for the removed mouse: {e:?}");
    }

    // the receiver put back is found by the next rescan
    assert!(rig.manager.list().devices.is_empty(), "asks for a rescan");
    next(&mut rig.events, added).await;
}

/// Alt-tab through A and explorer.exe to B: only B's DPI is written.
#[tokio::test(start_paused = true)]
async fn focus_waits_to_settle() {
    let mut script = onboard_read();
    script.extend(set_dpi(ONBOARD_DPI));
    script.extend(set_dpi(1600));
    let (opener, ctl) = g502_opener(1, script);
    let profiles = vec![
        ("a", profile(&["a.exe"], 2, 800)),
        ("b", profile(&["b.exe"], 1, 1600)),
    ];
    let mut rig = rig(opener, config(profiles));
    dpi_writes_reach(&ctl, 1).await;

    for app in [r"C:\x\a.exe", r"C:\Windows\explorer.exe", r"C:\x\b.exe"] {
        rig.focus.send(Some(app.into())).unwrap();
        tokio::time::sleep(Duration::from_millis(80)).await;
    }
    next(&mut rig.events, became(active("b", ActiveReason::App))).await;
    dpi_writes_reach(&ctl, 2).await;
    tokio::time::sleep(Duration::from_secs(5)).await;
    assert_eq!(dpi_writes(&ctl), [ONBOARD_DPI, 1600], "a's DPI never sent");
}

/// A loop of parents is reported on each profile in it, at the parent line that closes it; a
/// profile that only leads into the loop is not.
#[tokio::test(start_paused = true)]
async fn cycle_reported_on_each_profile_in_the_loop() {
    let child = |parent: &str| Profile {
        parent: Some(id(parent)),
        ..default_profile()
    };
    let cfg = config(vec![
        ("a", child("b")),
        ("b", child("a")),
        ("c", child("a")),
    ]);
    let rig = rig(Arc::new(FakeOpener::default()), cfg);
    let mut cycles: Vec<ProfileId> = (rig.engine.problems().into_iter())
        .filter_map(|p| match p {
            ProfileProblem::Cycle { profile } => Some(profile),
            _ => None,
        })
        .collect();
    cycles.sort();
    assert_eq!(cycles, [id("a"), id("b")]);
}

/// `script` addressed to device `index` instead of the fixture's 1.
fn at_index(index: u8, script: Vec<Exchange>) -> Vec<Exchange> {
    (script.into_iter())
        .map(|(mut prefix, frames)| {
            prefix[1] = index;
            let frames = (frames.into_iter())
                .map(|(c, mut f)| {
                    f[1] = index;
                    (c, f)
                })
                .collect();
            (prefix, frames)
        })
        .collect()
}

/// A second mouse added while the first waits for its retry: its slow onboard reads outlast the
/// retry deadline, which must not cut its adding short.
#[tokio::test(start_paused = true)]
async fn mouse_added_during_a_retry_is_kept() {
    let mut script = onboard_read();
    script.push(set_dpi_offline(800));
    script.extend(set_dpi(800));
    let (opener, ctl) = g502_opener(1, script);
    let mut cfg = Arc::unwrap_or_clone(config(vec![]));
    let default = cfg.profiles.get_mut(&ProfileId::default_id()).unwrap();
    default.mice = profile(&[], 1, 800).mice;
    let mut rig = rig(opener.clone(), Arc::new(cfg));
    assert_eq!(
        dpi_writes_reach(&ctl, 1).await,
        [800],
        "failed: retry due in 5 s"
    );

    // a wired G502: found in onboard mode; its onboard reads get no answer, so they time out (2 s)
    let mut more = vec![reply(0x09, 2, &[], &[1])];
    more.extend(set_dpi(800));
    let (long, short, write, wired) = scripted(at_index(0xFF, g502_script(MOUSE, more)));
    let conn = Arc::new(Connection::spawn(long, short, write));
    tokio::time::sleep(Duration::from_millis(4900)).await;
    opener.receivers.lock().unwrap().push((0xC08B, conn));
    opener.changed.notify_one();
    next(&mut rig.events, added).await;

    assert_eq!(
        dpi_writes_reach(&wired, 1).await,
        [800],
        "the wired mouse is managed"
    );
    assert_eq!(dpi_writes_reach(&ctl, 2).await, [800, 800]);
}
