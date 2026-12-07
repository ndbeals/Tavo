use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use tavo_core::config::{
    ActiveProfile, ActiveReason, AppSettings, ButtonAction, Dpi, DpiAction, DpiOnSwitch, MacroDef,
    MouseButton, MouseSettings, Profile, ProfileAction, ProfileId, ProfileProblem, Settings, Step,
    Tilt, default_profile, parse_combo,
};
use tavo_core::{Lighting, LightingEffect, OnboardDiff, Presence};
use tavo_hidpp::fake::{Collection, FakeControl, scripted};
use tavo_hidpp::fixtures::{
    Exchange, MOUSE, SECTOR_SIZE, SECTOR1, directory, g502_script, hex, profiles_descr,
    profiles_descr16, reply, sector_reads,
};
use tavo_hidpp::{Connection, frame};
use tavo_ipc::transport::Peer;
use tavo_ipc::{Event, OnboardState, Paths};
use tokio::sync::{broadcast, mpsc, watch};
use tokio_util::sync::CancellationToken;

use super::*;
use crate::buttons::{Bindings, ButtonEngine, DpiStages};
use crate::config::Config;
use crate::devices::DeviceManager;
use crate::devices::testing::{FakeOpener, added, g502_opener, id as mouse_id, next};
use crate::input::{FakeTyper, Input};
use crate::onboard::image;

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
        settings: Settings::default(),
    })
}

/// What a new mouse is asked: the current slot (1), the profile directory (sector 1 enabled),
/// then sector 1.
fn onboard_read() -> Vec<Exchange> {
    let mut s = vec![reply(0x09, 4, &[], &[0, 1]), profiles_descr()];
    s.extend(sector_reads(0, &directory()));
    s.extend(sector_reads(1, &hex(SECTOR1)));
    s.extend(sector_reads(0x0101, &rom_profile()));
    s
}

/// The G502 LIGHTSPEED's ROM profile (sector 0x0101, read from the mouse 2026-12-07): 1000 Hz,
/// stages 400 to 6400, G1-G5 mouse buttons, G6 DPI shift, G7 previous DPI, G8 next DPI, G9 the
/// battery indicator, G10 tilt right, G11 tilt left. Its CRC doesn't hold.
fn rom_profile() -> Vec<u8> {
    let mut s = vec![0xFF; SECTOR_SIZE];
    s[..13].copy_from_slice(&[
        1, 1, 1, 0x90, 0x01, 0x20, 0x03, 0x40, 0x06, 0x80, 0x0C, 0, 0x19,
    ]);
    let bindings: [[u8; 4]; 11] = [
        [0x80, 1, 0, 1],
        [0x80, 1, 0, 2],
        [0x80, 1, 0, 4],
        [0x80, 1, 0, 8],
        [0x80, 1, 0, 0x10],
        [0x90, 7, 0, 0],
        [0x90, 4, 0, 0],
        [0x90, 3, 0, 0],
        [0x90, 0x0C, 0, 0],
        [0x90, 2, 0, 0],
        [0x90, 1, 0, 0],
    ];
    for (i, b) in bindings.iter().enumerate() {
        s[32 + 4 * i..][..4].copy_from_slice(b);
    }
    s
}

/// Taking the mouse: setOnboardMode(host), the remap table read then written (slot 1's G1-G5 are
/// mouse buttons 1-5), then the spy's remap table read and start.
fn host_setup() -> Vec<Exchange> {
    vec![
        reply(0x09, 1, &[2], &[]),
        reply(0x0A, 3, &[], &[1, 2, 3, 4, 5]),
        reply(0x0A, 4, &[1, 2, 3, 4, 5], &[]),
        reply(0x0A, 3, &[], &[1, 2, 3, 4, 5]),
        reply(0x0A, 1, &[], &[]),
    ]
}

/// The frames of [`host_setup`], as sent.
fn host_setup_frames() -> Vec<[u8; 20]> {
    vec![
        frame::request(1, 0x09, 1, &[2]),
        frame::request(1, 0x0A, 3, &[]),
        frame::request(1, 0x0A, 4, &[1, 2, 3, 4, 5]),
        frame::request(1, 0x0A, 3, &[]),
        frame::request(1, 0x0A, 1, &[]),
    ]
}

/// Waits until `want` has been sent, one frame right after another.
async fn sent_in_order(ctl: &FakeControl, want: &[[u8; 20]]) {
    let want: Vec<Vec<u8>> = want.iter().map(|w| w.to_vec()).collect();
    let wait = async {
        while !ctl.writes().windows(want.len()).any(|w| w == want) {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    if tokio::time::timeout(Duration::from_secs(30), wait)
        .await
        .is_err()
    {
        panic!("{want:02x?} not sent in order; sent {:02x?}", ctl.writes());
    }
}

/// How many times `frame` was sent.
fn sent(ctl: &FakeControl, frame: [u8; 20]) -> usize {
    ctl.writes().iter().filter(|w| **w == frame).count()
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
    move |e| matches!(e, Event::ActiveProfile { active, .. } if *active == want)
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
    buttons: Arc<ButtonEngine>,
    typer: Arc<FakeTyper>,
    events: broadcast::Receiver<Event>,
    config: watch::Sender<Arc<Config>>,
    focus: watch::Sender<Option<String>>,
    _profile_actions: mpsc::UnboundedReceiver<ProfileAction>,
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
    let typer = Arc::new(FakeTyper::default());
    let (profile_tx, profile_actions) = mpsc::unbounded_channel();
    let dpi = Arc::new(DeviceDpi::new(manager.clone()));
    let buttons = Arc::new(ButtonEngine::start(
        typer.clone(),
        dpi,
        profile_tx,
        events.clone(),
    ));
    let engine = ProfileEngine::start(
        config_rx,
        focus_rx,
        manager.clone(),
        events,
        buttons.clone(),
    );
    Rig {
        engine,
        manager,
        buttons,
        typer,
        _profile_actions: profile_actions,
        events: rx,
        config: config_tx,
        focus: focus_tx,
        _dir: dir,
    }
}

#[tokio::test(start_paused = true)]
async fn focus_switch_applies_once() {
    let mut script = onboard_read();
    script.extend(host_setup());
    script.extend(set_dpi(ONBOARD_DPI));
    script.extend(set_dpi(800));
    let (opener, ctl) = g502_opener(script);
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
    script.extend(host_setup());
    script.extend(set_dpi(ONBOARD_DPI));
    script.extend(set_dpi(800));
    let (opener, ctl) = g502_opener(script);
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
    script.extend(host_setup());
    script.extend(set_dpi(800));
    let (opener, ctl) = g502_opener(script);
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
    let (opener, _ctl) = g502_opener(vec![]);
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
async fn unsupported_effect_is_a_warning() {
    let (opener, ctl) = g502_opener(vec![]);
    let mut cfg = Arc::unwrap_or_clone(config(vec![]));
    let breathing = Lighting::Breathing {
        rgb: [255, 0, 0],
        period_ms: 4000,
        brightness: 80,
    };
    let g502 = MouseSettings {
        lighting: BTreeMap::from([("logo".to_owned(), breathing)]),
        ..MouseSettings::default()
    };
    let default = cfg.profiles.get_mut(&ProfileId::default_id()).unwrap();
    default.mice.insert(G502.to_owned(), g502);
    let mut rig = rig(opener, Arc::new(cfg));
    next(&mut rig.events, added).await;
    tokio::time::sleep(Duration::from_secs(2)).await;

    let want = ProfileProblem::UnsupportedEffect {
        profile: ProfileId::default_id(),
        mouse: G502.to_owned(),
        zone: "logo".to_owned(),
        effect: LightingEffect::Breathing,
    };
    assert!(want.is_warning());
    assert_eq!(rig.engine.problems(), [want]);
    // nothing was sent to COLOR_LED_EFFECTS' setZoneEffect (index 7, function 3)
    assert!(!ctl.writes().iter().any(|w| w[2] == 0x07 && w[3] >> 4 == 3));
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
    cfg.settings.app.pinned = Some(id("gone"));
    cfg.settings.app.lighting_lock = Some(id("gone2"));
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
    script.extend(host_setup());
    script.extend(set_dpi(ONBOARD_DPI));
    let (opener, ctl) = g502_opener(script);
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
    script.extend(host_setup());
    script.push(set_dpi_offline(ONBOARD_DPI));
    script.extend(host_setup());
    script.extend(set_dpi(ONBOARD_DPI));
    let (opener, ctl) = g502_opener(script);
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
    script.extend(host_setup());
    script.push(set_dpi_offline(ONBOARD_DPI));
    let (opener, ctl) = g502_opener(script);
    let mut rig = rig(opener.clone(), config(vec![]));
    dpi_writes_reach(&ctl, 1).await;

    // the retry finds the receiver gone, which removes the mouse
    ctl.unplug();
    next(&mut rig.events, |e| {
        matches!(e, Event::DeviceRemoved { .. })
    })
    .await;
    let (fresh, _fresh_ctl) = g502_opener(onboard_read());
    let receiver = fresh.receivers.lock().unwrap().pop().unwrap();
    *opener.receivers.lock().unwrap() = vec![receiver];
    tokio::time::sleep(Duration::from_secs(30)).await;
    while let Ok(e) = rig.events.try_recv() {
        assert!(!added(&e), "a retry asked for the removed mouse: {e:?}");
    }

    // the receiver put back is found by the next rescan, which listing the offline mouse asks for
    let listed = rig.manager.list().devices;
    assert!(matches!(listed[0].presence, Presence::Offline { .. }));
    next(&mut rig.events, added).await;
}

/// Alt-tab through A and explorer.exe to B: only B's DPI is written.
#[tokio::test(start_paused = true)]
async fn focus_waits_to_settle() {
    let mut script = onboard_read();
    script.extend(host_setup());
    script.extend(set_dpi(ONBOARD_DPI));
    script.extend(set_dpi(1600));
    let (opener, ctl) = g502_opener(script);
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
    script.extend(host_setup());
    script.push(set_dpi_offline(800));
    script.extend(host_setup());
    script.extend(set_dpi(800));
    let (opener, ctl) = g502_opener(script);
    let mut cfg = Arc::unwrap_or_clone(config(vec![]));
    let default = cfg.profiles.get_mut(&ProfileId::default_id()).unwrap();
    default.mice = profile(&[], 1, 800).mice;
    let mut rig = rig(opener.clone(), Arc::new(cfg));
    assert_eq!(
        dpi_writes_reach(&ctl, 1).await,
        [800],
        "failed: retry due in 5 s"
    );

    // a wired G502: its onboard reads get no answer, so they time out (2 s)
    let mut more = vec![profiles_descr()];
    more.extend(host_setup());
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

fn key(s: &str) -> ButtonAction {
    ButtonAction::Key(parse_combo(s).unwrap())
}

/// An empty default profile whose G502 buttons are `buttons`, with `macros`.
fn with_buttons(buttons: Vec<(&str, ButtonAction)>, macros: Vec<(&str, MacroDef)>) -> Arc<Config> {
    let mut cfg = Arc::unwrap_or_clone(config(vec![]));
    let default = cfg.profiles.get_mut(&ProfileId::default_id()).unwrap();
    let g502 = MouseSettings {
        buttons: (buttons.into_iter())
            .map(|(b, a)| (b.to_owned(), a))
            .collect(),
        ..MouseSettings::default()
    };
    default.mice.insert(G502.to_owned(), g502);
    default.macros = (macros.into_iter())
        .map(|(n, m)| (n.to_owned(), m))
        .collect();
    Arc::new(cfg)
}

/// What the fake typer got, once it holds `n` inputs.
async fn typed_reach(typer: &FakeTyper, n: usize) -> Vec<Input> {
    let wait = async {
        while typer.0.lock().unwrap().len() < n {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(30), wait)
        .await
        .expect("typed in time");
    typer.0.lock().unwrap().clone()
}

fn a(down: bool) -> Input {
    Input::Key { usage: 0x04, down }
}

/// A mouse connected, taken into host mode and given its DPI: its bindings are with the button
/// engine.
fn host_script() -> Vec<Exchange> {
    let mut script = onboard_read();
    script.extend(host_setup());
    script.extend(set_dpi(ONBOARD_DPI));
    script
}

#[tokio::test(start_paused = true)]
async fn connect_takes_host_mode_in_order() {
    let (opener, ctl) = g502_opener(host_script());
    let _rig = rig(opener, config(vec![]));
    let mut want = host_setup_frames();
    want.push(frame::request(1, 0x0C, 3, &[0, 0x0B, 0x54]));
    sent_in_order(&ctl, &want).await;
}

#[tokio::test(start_paused = true)]
async fn onboard_profile_switches_slot_and_mode() {
    let mut script = host_script();
    // slot 3, read for its on-board status
    script.extend(sector_reads(3, &hex(SECTOR1)));
    script.extend([
        reply(0x0A, 2, &[], &[]),
        reply(0x09, 1, &[1], &[]),
        reply(0x09, 3, &[0, 3], &[]),
        reply(0x09, 3, &[0, 1], &[]),
    ]);
    script.extend(host_setup());
    script.extend(set_dpi(ONBOARD_DPI));
    let (opener, ctl) = g502_opener(script);
    let mut game = profile(&["game.exe"], 2, 800);
    game.onboard = Some(3);
    let mut rig = rig(opener, config(vec![("game", game)]));
    assert_eq!(dpi_writes_reach(&ctl, 1).await, [ONBOARD_DPI]);
    let moved = || {
        let d = rig.manager.get(&mouse_id()).unwrap();
        d.slot_moved.load(Ordering::SeqCst)
    };
    assert!(!moved());

    rig.focus.send(Some(r"C:\x\game.exe".into())).unwrap();
    next(&mut rig.events, became(active("game", ActiveReason::App))).await;
    sent_in_order(
        &ctl,
        &[
            frame::request(1, 0x0A, 2, &[]),
            frame::request(1, 0x09, 1, &[1]),
            frame::request(1, 0x09, 3, &[0, 3]),
        ],
    )
    .await;
    assert!(moved());
    assert_eq!(dpi_writes(&ctl), [ONBOARD_DPI], "the slot's own DPI");

    // back to host mode as on connect, from slot 1
    rig.focus.send(Some(r"C:\x\notepad.exe".into())).unwrap();
    next(
        &mut rig.events,
        became(active("default", ActiveReason::Default)),
    )
    .await;
    let mut want = vec![frame::request(1, 0x09, 3, &[0, 1])];
    want.extend(host_setup_frames());
    sent_in_order(&ctl, &want).await;
    assert_eq!(dpi_writes_reach(&ctl, 2).await, [ONBOARD_DPI, ONBOARD_DPI]);
    assert!(!moved());
}

/// A mouse found on slot 3 (left there by a crash, say) goes back to slot 1 before host mode.
#[tokio::test(start_paused = true)]
async fn connect_on_another_slot_selects_slot_1() {
    let mut script = vec![reply(0x09, 4, &[], &[0, 3])];
    script.extend(onboard_read().into_iter().skip(1));
    script.push(reply(0x09, 3, &[0, 1], &[]));
    script.extend(host_setup());
    script.extend(set_dpi(ONBOARD_DPI));
    let (opener, ctl) = g502_opener(script);
    let rig = rig(opener, config(vec![]));
    let mut want = vec![frame::request(1, 0x09, 3, &[0, 1])];
    want.extend(host_setup_frames());
    sent_in_order(&ctl, &want).await;
    let d = rig.manager.get(&mouse_id()).unwrap();
    assert!(!d.slot_moved.load(Ordering::SeqCst));
}

/// A profile whose slot another has first runs in host mode: no slot switch.
#[tokio::test(start_paused = true)]
async fn duplicate_slot_loser_stays_in_host_mode() {
    let mut script = host_script();
    // slot 3, read for aim's on-board status
    script.extend(sector_reads(3, &hex(SECTOR1)));
    script.extend(set_dpi(800));
    let (opener, ctl) = g502_opener(script);
    let mut aim = profile(&[], 1, 400);
    aim.onboard = Some(3);
    let mut game = profile(&["game.exe"], 2, 800);
    game.onboard = Some(3);
    let mut rig = rig(opener, config(vec![("aim", aim), ("game", game)]));
    dpi_writes_reach(&ctl, 1).await;

    rig.focus.send(Some(r"C:\x\game.exe".into())).unwrap();
    next(&mut rig.events, became(active("game", ActiveReason::App))).await;
    assert_eq!(dpi_writes_reach(&ctl, 2).await, [ONBOARD_DPI, 800]);
    assert_eq!(sent(&ctl, frame::request(1, 0x09, 3, &[0, 3])), 0);
}

/// A mouse asleep or power-cycled forgets host mode, the remap table and the spy: a failed write
/// sends them all again before the DPI.
#[tokio::test(start_paused = true)]
async fn retry_resends_host_setup() {
    let mut script = onboard_read();
    script.extend(host_setup());
    script.push(set_dpi_offline(ONBOARD_DPI));
    script.extend(host_setup());
    script.extend(set_dpi(ONBOARD_DPI));
    let (opener, ctl) = g502_opener(script);
    let _rig = rig(opener, config(vec![]));
    assert_eq!(dpi_writes_reach(&ctl, 2).await, [ONBOARD_DPI, ONBOARD_DPI]);
    for frame in host_setup_frames() {
        let times = if frame[3] >> 4 == 3 { 4 } else { 2 };
        assert_eq!(sent(&ctl, frame), times, "{frame:02x?}");
    }
}

/// What the window shows for a button no profile sets: slot 1's binding, as read on connect.
#[tokio::test(start_paused = true)]
async fn mouse_defaults_are_slot_1s_bindings() {
    let (opener, ctl) = g502_opener(host_script());
    let rig = rig(opener, config(vec![]));
    dpi_writes_reach(&ctl, 1).await;
    let defaults = rig.engine.mouse_defaults();
    let buttons = defaults
        .values()
        .next()
        .expect("the mouse's slot 1 was read");
    assert_eq!(
        buttons.get("g1"),
        Some(&ButtonAction::Mouse(MouseButton::Left))
    );
    assert_eq!(
        buttons.get("g7"),
        Some(&ButtonAction::Dpi(DpiAction::Cycle))
    );

    // The factory ones come from the ROM profile: G7 was DPI down, G9 the battery indicator.
    let factory = rig.engine.factory_defaults();
    let shipped = factory.values().next().expect("the ROM profile was read");
    assert_eq!(
        shipped.get("g6"),
        Some(&ButtonAction::Dpi(DpiAction::Shift))
    );
    assert_eq!(
        shipped.get("g7"),
        Some(&ButtonAction::Dpi(DpiAction::Previous))
    );
    assert_eq!(shipped.get("g11"), Some(&ButtonAction::Tilt(Tilt::Left)));
    assert_eq!(shipped.get("g9"), Some(&ButtonAction::Battery));
}

#[tokio::test(start_paused = true)]
async fn software_bindings_reach_the_button_engine() {
    let (opener, ctl) = g502_opener(host_script());
    let cfg = with_buttons(
        vec![
            ("g1", ButtonAction::Mouse(MouseButton::Left)),
            ("g6", key("a")),
        ],
        vec![],
    );
    let rig = rig(opener, cfg);
    dpi_writes_reach(&ctl, 1).await;
    tokio::time::sleep(Duration::from_millis(100)).await;

    // G1 is native through the remap table: the daemon doesn't click it again
    rig.buttons.buttons(mouse_id(), vec![1]);
    rig.buttons.buttons(mouse_id(), vec![]);
    rig.buttons.buttons(mouse_id(), vec![6]);
    assert_eq!(typed_reach(&rig.typer, 1).await, [a(true)]);
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(rig.typer.take(), [a(true)]);

    // slot 1's G9 runs a firmware macro, which does nothing in host mode
    let want = ProfileProblem::FirmwareMacroButton {
        mouse: G502.to_owned(),
        button: "g9".to_owned(),
    };
    assert!(rig.engine.problems().contains(&want));
}

#[tokio::test(start_paused = true)]
async fn removed_mouse_releases_held_keys() {
    let (opener, ctl) = g502_opener(host_script());
    let mut rig = rig(opener.clone(), with_buttons(vec![("g6", key("a"))], vec![]));
    dpi_writes_reach(&ctl, 1).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    rig.buttons.buttons(mouse_id(), vec![6]);
    assert_eq!(typed_reach(&rig.typer, 1).await, [a(true)]);

    opener.receivers.lock().unwrap().clear();
    opener.changed.notify_one();
    next(&mut rig.events, |e| {
        matches!(e, Event::DeviceRemoved { .. })
    })
    .await;
    assert_eq!(typed_reach(&rig.typer, 2).await, [a(true), a(false)]);
}

/// The receiver's device-connection report for the fixture mouse: link down or up.
fn link(up: bool) -> Vec<u8> {
    vec![
        0x10,
        0x01,
        0x41,
        0x10,
        if up { 0x02 } else { 0x42 },
        0x8A,
        0x40,
    ]
}

#[tokio::test(start_paused = true)]
async fn link_loss_releases_held_keys() {
    let (opener, ctl) = g502_opener(host_script());
    let rig = rig(opener, with_buttons(vec![("g6", key("a"))], vec![]));
    dpi_writes_reach(&ctl, 1).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    rig.buttons.buttons(mouse_id(), vec![6]);
    assert_eq!(typed_reach(&rig.typer, 1).await, [a(true)]);

    ctl.push(Collection::Short, link(false));
    assert_eq!(typed_reach(&rig.typer, 2).await, [a(true), a(false)]);
}

/// A mouse switched off and on comes back in onboard mode: its link coming back sends host mode,
/// the remap table, the spy and the DPI again, with no failed write needed.
#[tokio::test(start_paused = true)]
async fn reconnect_resends_host_setup() {
    let mut script = host_script();
    script.push(reply(0x09, 4, &[], &[0, 1]));
    script.extend(sector_reads(0, &directory()));
    script.extend(sector_reads(1, &hex(SECTOR1)));
    script.extend(host_setup());
    script.extend(set_dpi(ONBOARD_DPI));
    let (opener, ctl) = g502_opener(script);
    let _rig = rig(opener, config(vec![]));
    dpi_writes_reach(&ctl, 1).await;
    tokio::time::sleep(Duration::from_millis(100)).await;

    ctl.push(Collection::Short, link(false));
    ctl.push(Collection::Short, link(true));
    assert_eq!(dpi_writes_reach(&ctl, 2).await, [ONBOARD_DPI, ONBOARD_DPI]);
    for frame in host_setup_frames() {
        let times = if frame[3] >> 4 == 3 { 4 } else { 2 };
        assert_eq!(sent(&ctl, frame), times, "{frame:02x?}");
    }
}

/// A slot-1 read that gets no reply after a reconnect (the mouse not answering yet) leaves G6 on
/// to the firmware, then is tried again: once it reads, the remap table takes slot 1's bindings.
#[tokio::test(start_paused = true)]
async fn slot_1_read_after_reconnect_is_retried() {
    const FACTORY: [u8; 11] = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11];
    // slot 1's G6 on are keys, DPI, a macro and tilt: none native
    const SLOT1: [u8; 11] = [1, 2, 3, 4, 5, 0, 0, 0, 0, 0, 0];
    let remap = |table: &[u8]| vec![reply(0x0A, 3, &[], &FACTORY), reply(0x0A, 4, table, &[])];
    let host = |table: &[u8]| {
        let mut s = vec![reply(0x09, 1, &[2], &[])];
        s.extend(remap(table));
        s.extend([reply(0x0A, 3, &[], &FACTORY), reply(0x0A, 1, &[], &[])]);
        s
    };
    let mut script = onboard_read();
    script.extend(host(&SLOT1));
    script.extend(set_dpi(ONBOARD_DPI));
    // after the reconnect the slot-1 reads find host mode at the front, so get no reply; with no
    // slot 1 there are no DPI stages to send
    script.extend(host(&FACTORY));
    script.push(reply(0x09, 4, &[], &[0, 1]));
    script.extend(sector_reads(0, &directory()));
    script.extend(sector_reads(1, &hex(SECTOR1)));
    script.extend(remap(&SLOT1));
    script.extend(set_dpi(ONBOARD_DPI));
    let (opener, ctl) = g502_opener(script);
    let _rig = rig(opener, config(vec![]));
    dpi_writes_reach(&ctl, 1).await;
    tokio::time::sleep(Duration::from_millis(100)).await;

    ctl.push(Collection::Short, link(false));
    ctl.push(Collection::Short, link(true));
    dpi_writes_reach(&ctl, 2).await;
    let remaps: Vec<Vec<u8>> = (ctl.writes().iter())
        .filter(|w| w[2] == 0x0A && w[3] >> 4 == 4)
        .map(|w| w[4..15].to_vec())
        .collect();
    assert_eq!(remaps, [SLOT1, FACTORY, SLOT1]);
    // read on connect, after the reconnect, at the pass and on the retry
    assert_eq!(sent(&ctl, frame::request(1, 0x09, 4, &[])), 4);
}

/// In host mode the mouse reports slot 0 (hardware check, 2026-12-05). After a reconnect that finds it
/// still in host mode, that's no slot to leave: setCurrentProfile, which the mouse refuses in host
/// mode, is never sent.
#[tokio::test(start_paused = true)]
async fn host_mode_slot_0_is_not_a_move() {
    let mut script = host_script();
    script.push(reply(0x09, 4, &[], &[0, 0]));
    script.extend(sector_reads(0, &directory()));
    script.extend(sector_reads(1, &hex(SECTOR1)));
    script.extend(host_setup());
    script.extend(set_dpi(ONBOARD_DPI));
    let (opener, ctl) = g502_opener(script);
    let _rig = rig(opener, config(vec![]));
    dpi_writes_reach(&ctl, 1).await;
    tokio::time::sleep(Duration::from_millis(100)).await;

    ctl.push(Collection::Short, link(false));
    ctl.push(Collection::Short, link(true));
    dpi_writes_reach(&ctl, 2).await;
    assert_eq!(sent(&ctl, frame::request(1, 0x09, 3, &[0, 1])), 0);
}

#[tokio::test(start_paused = true)]
async fn ghub_running_stops_macros() {
    let (opener, ctl) = g502_opener(host_script());
    let hold_a = MacroDef::Once {
        steps: vec![Step::Down(parse_combo("a").unwrap()), Step::Wait(60_000)],
    };
    let cfg = with_buttons(
        vec![("g6", ButtonAction::Macro("hold".into()))],
        vec![("hold", hold_a)],
    );
    let mut rig = rig(opener.clone(), cfg);
    dpi_writes_reach(&ctl, 1).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    rig.buttons.buttons(mouse_id(), vec![6]);
    assert_eq!(typed_reach(&rig.typer, 1).await, [a(true)]);

    opener
        .processes
        .lock()
        .unwrap()
        .push("lghub_agent.exe".into());
    next(&mut rig.events, |e| {
        matches!(e, Event::GhubRunning { running: true, .. })
    })
    .await;
    next(&mut rig.events, |e| {
        matches!(e, Event::Macro { running: false, .. })
    })
    .await;
    assert_eq!(typed_reach(&rig.typer, 2).await, [a(true), a(false)]);
}

fn two_linked() -> Arc<Config> {
    config(vec![
        ("a", profile(&["x.exe"], 2, 800)),
        ("b", profile(&["x.exe"], 1, 1600)),
        ("c", profile(&["y.exe"], 1, 1600)),
    ])
}

#[tokio::test(start_paused = true)]
async fn cycle_walks_linked_then_default() {
    let mut rig = rig(Arc::new(FakeOpener::default()), two_linked());
    rig.focus.send(Some(r"C:\p\x.exe".into())).unwrap();
    next(&mut rig.events, became(active("a", ActiveReason::App))).await;
    for want in ["b", "default", "a"] {
        rig.engine.profile_action(ProfileAction::Cycle);
        assert_eq!(rig.engine.active().id, id(want));
    }
    // nothing linked: default only
    rig.focus.send(Some(r"C:\p\z.exe".into())).unwrap();
    tokio::time::sleep(Duration::from_secs(1)).await;
    rig.engine.profile_action(ProfileAction::Cycle);
    assert_eq!(rig.engine.active().id, id("default"));
}

#[tokio::test(start_paused = true)]
async fn previous_goes_back() {
    let rig = rig(Arc::new(FakeOpener::default()), two_linked());
    rig.engine.profile_action(ProfileAction::Previous);
    assert_eq!(rig.engine.active().id, id("default"), "no history yet");
    rig.engine.profile_action(ProfileAction::Select(id("a")));
    rig.engine.profile_action(ProfileAction::Select(id("b")));
    rig.engine.profile_action(ProfileAction::Previous);
    assert_eq!(rig.engine.active(), active("a", ActiveReason::Manual));
    rig.engine.profile_action(ProfileAction::Previous);
    assert_eq!(rig.engine.active().id, id("b"));
}

#[tokio::test(start_paused = true)]
async fn select_unknown_is_ignored() {
    let rig = rig(Arc::new(FakeOpener::default()), two_linked());
    rig.engine.profile_action(ProfileAction::Select(id("nope")));
    assert_eq!(rig.engine.active().id, id("default"));
    rig.engine.profile_action(ProfileAction::Previous);
    assert_eq!(rig.engine.active().id, id("default"), "no history made");
}

#[tokio::test(start_paused = true)]
async fn pin_beats_profile_buttons() {
    let cfg = two_linked();
    let pinned = Arc::new(Config {
        profiles: cfg.profiles.clone(),
        settings: Settings {
            app: AppSettings {
                pinned: Some(id("c")),
                ..AppSettings::default()
            },
            ..Settings::default()
        },
    });
    let rig = rig(Arc::new(FakeOpener::default()), pinned);
    rig.engine.profile_action(ProfileAction::Select(id("a")));
    assert_eq!(rig.engine.active(), active("c", ActiveReason::Pinned));
    rig.engine.profile_action(ProfileAction::Cycle);
    assert_eq!(rig.engine.active(), active("c", ActiveReason::Pinned));
}

/// Waits until `default`'s on-board state is `want`.
async fn default_becomes(engine: &ProfileEngine, want: OnboardState) {
    let wait = async {
        while engine.onboard_status().get(&ProfileId::default_id()) != Some(&want) {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    if tokio::time::timeout(Duration::from_secs(30), wait)
        .await
        .is_err()
    {
        panic!("not {want:?}: {:?}", engine.onboard_status());
    }
}

/// Slot 1 holding what saving `default` would write is saved; renaming `default` makes it out of
/// date, with nothing read again.
#[tokio::test(start_paused = true)]
async fn onboard_status_compares_with_the_mouse() {
    let cfg = config(vec![]);
    let default = ProfileId::default_id();
    let saved = image(&cfg, &default, G502, 1, &hex(SECTOR1), 0).unwrap();
    let mut script = vec![reply(0x09, 4, &[], &[0, 1]), profiles_descr()];
    script.extend(sector_reads(0, &directory()));
    script.extend(sector_reads(1, &saved.image.profile));
    script.extend(host_setup());
    script.extend(set_dpi(ONBOARD_DPI));
    let (opener, ctl) = g502_opener(script);
    let rig = rig(opener, cfg.clone());
    default_becomes(&rig.engine, OnboardState::Saved).await;

    let before = ctl.writes().len();
    let mut renamed = Arc::unwrap_or_clone(cfg);
    renamed.profiles.get_mut(&default).unwrap().name = "Renamed".into();
    rig.config.send(Arc::new(renamed)).unwrap();
    default_becomes(&rig.engine, OnboardState::OutOfDate).await;
    assert_eq!(ctl.writes().len(), before, "slot 1 was not read again");
}

/// A rig whose slot 1 holds what saving `cfg`'s `default` writes.
fn saved_default(cfg: &Arc<Config>) -> (Rig, FakeControl) {
    let saved = image(cfg, &ProfileId::default_id(), G502, 1, &hex(SECTOR1), 0).unwrap();
    let mut script = vec![reply(0x09, 4, &[], &[0, 1]), profiles_descr()];
    script.extend(sector_reads(0, &directory()));
    script.extend(sector_reads(1, &saved.image.profile));
    script.extend(host_setup());
    script.extend(set_dpi(ONBOARD_DPI));
    let (opener, ctl) = g502_opener(script);
    (rig(opener, cfg.clone()), ctl)
}

/// `cfg` with default's stage 2 set to `dpi`.
fn with_default_stage_2(cfg: &Arc<Config>, dpi: u16) -> Arc<Config> {
    let mut changed = Arc::unwrap_or_clone(cfg.clone());
    let default = changed.profiles.get_mut(&ProfileId::default_id()).unwrap();
    default.mice.insert(
        G502.to_owned(),
        MouseSettings {
            dpi: Dpi {
                stages: BTreeMap::from([(2, dpi)]),
                default_stage: None,
                shift: None,
            },
            ..MouseSettings::default()
        },
    );
    Arc::new(changed)
}

fn default_diff(engine: &ProfileEngine) -> OnboardDiff {
    engine
        .onboard_view()
        .1
        .get(&ProfileId::default_id())
        .cloned()
        .expect("a diff for default")
}

#[tokio::test(start_paused = true)]
async fn saved_slot_has_no_rows() {
    let (rig, _ctl) = saved_default(&config(vec![]));
    default_becomes(&rig.engine, OnboardState::Saved).await;
    let d = default_diff(&rig.engine);
    assert_eq!((d.rows.len(), d.matching), (0, 40), "{d:?}");
    assert_eq!(d.cannot_compare, None);
    assert!(!d.unread_bytes_differ);
    assert!(d.read_at.is_some_and(|t| t > 0), "{d:?}");
}

/// Slot 1 holds stage 2 as 1200; the profile now sets 1300. Nothing is read again.
#[tokio::test(start_paused = true)]
async fn out_of_date_slot_has_rows() {
    let cfg = config(vec![]);
    let (rig, ctl) = saved_default(&cfg);
    default_becomes(&rig.engine, OnboardState::Saved).await;

    let reads = |ctl: &FakeControl| {
        ctl.writes()
            .iter()
            .filter(|w| w[2] == 0x09 && w[3] >> 4 == 5)
            .count()
    };
    let before = reads(&ctl);
    assert!(before > 0);
    rig.config.send(with_default_stage_2(&cfg, 1300)).unwrap();
    default_becomes(&rig.engine, OnboardState::OutOfDate).await;
    let d = default_diff(&rig.engine);
    let rows: Vec<_> = d
        .rows
        .iter()
        .map(|r| (&*r.setting, &*r.profile, &*r.mouse))
        .collect();
    assert_eq!(rows, [("DPI stage 2", "1300", "1200")], "{d:?}");
    assert!(!d.unread_bytes_differ);
    assert_eq!(reads(&ctl), before, "no sector was read again");
}

/// A window fetches the profile again on `ConfigChanged`: one must follow a new diff, or the
/// window keeps the old one (a green "matches" after an edit).
#[tokio::test(start_paused = true)]
async fn a_new_diff_is_announced_once_stored() {
    let cfg = config(vec![]);
    let (mut rig, _ctl) = saved_default(&cfg);
    default_becomes(&rig.engine, OnboardState::Saved).await;
    while rig.events.try_recv().is_ok() {}

    rig.config.send(with_default_stage_2(&cfg, 1300)).unwrap();
    let engine = &rig.engine;
    let events = &mut rig.events;
    let announced = async {
        loop {
            let event = events.recv().await.expect("the bus stays open");
            let rows = engine
                .onboard_view()
                .1
                .get(&ProfileId::default_id())
                .cloned()
                .map(|d| d.rows.len());
            if event == Event::ConfigChanged && rows == Some(1) {
                break;
            }
        }
    };
    let waited = tokio::time::timeout(Duration::from_secs(30), announced).await;
    assert!(waited.is_ok(), "no ConfigChanged followed the new diff");
}

/// The state and the diff come from one lock, so a window never pairs a tag with another pass's diff.
#[tokio::test(start_paused = true)]
async fn the_state_and_the_diff_are_read_together() {
    let (rig, _ctl) = saved_default(&config(vec![]));
    default_becomes(&rig.engine, OnboardState::Saved).await;
    let default = ProfileId::default_id();
    let (status, diffs) = rig.engine.onboard_view();
    assert_eq!(status.get(&default), Some(&OnboardState::Saved));
    assert_eq!(diffs.get(&default), Some(&default_diff(&rig.engine)));
}

/// Only the name differs, which the diff doesn't read: out of date, and the widget must not say
/// "matches".
#[tokio::test(start_paused = true)]
async fn out_of_date_with_no_rows_flags_unread_bytes() {
    let cfg = config(vec![]);
    let (rig, _ctl) = saved_default(&cfg);
    default_becomes(&rig.engine, OnboardState::Saved).await;

    let mut renamed = Arc::unwrap_or_clone(cfg);
    renamed
        .profiles
        .get_mut(&ProfileId::default_id())
        .unwrap()
        .name = "Renamed".into();
    rig.config.send(Arc::new(renamed)).unwrap();
    default_becomes(&rig.engine, OnboardState::OutOfDate).await;
    let d = default_diff(&rig.engine);
    assert_eq!(d.rows, []);
    assert!(d.unread_bytes_differ, "{d:?}");
    assert_eq!(d.cannot_compare, None);
}

/// Slot 1's G9 points at macro sector 6, which the mouse doesn't answer for.
#[tokio::test(start_paused = true)]
async fn unreadable_macro_sector_cannot_compare() {
    let mut script = vec![reply(0x09, 4, &[], &[0, 1]), profiles_descr16()];
    script.extend(sector_reads(0, &directory()));
    script.extend(sector_reads(1, &hex(SECTOR1)));
    script.extend(host_setup());
    script.extend(set_dpi(ONBOARD_DPI));
    let (opener, _ctl) = g502_opener(script);
    let rig = rig(opener, config(vec![]));
    default_becomes(&rig.engine, OnboardState::OutOfDate).await;
    let d = default_diff(&rig.engine);
    assert!(d.cannot_compare.is_some(), "{d:?}");
    assert_eq!(d.rows, []);
    assert!(!d.unread_bytes_differ);
}

#[tokio::test(start_paused = true)]
async fn no_mouse_no_diff() {
    let rig = rig(Arc::new(FakeOpener::default()), config(vec![]));
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(
        rig.engine
            .onboard_view()
            .1
            .get(&ProfileId::default_id())
            .cloned(),
        None
    );
}

#[tokio::test(start_paused = true)]
async fn switch_waits_the_configured_delay() {
    let mut cfg = Arc::unwrap_or_clone(config(vec![("cs2", profile(&["cs2.exe"], 2, 800))]));
    cfg.settings.daemon.switch_delay_ms = 1000;
    let rig = rig(Arc::new(FakeOpener::default()), Arc::new(cfg));
    tokio::time::sleep(Duration::from_millis(10)).await;
    rig.focus.send(Some(r"C:\x\cs2.exe".into())).unwrap();
    tokio::time::sleep(Duration::from_millis(900)).await;
    assert_eq!(rig.engine.active().id, id("default"));
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(rig.engine.active().id, id("cs2"));
}

/// The mouse is on stage 5 of default's; cs2 starts on stage 1, but the stage is kept.
#[tokio::test(start_paused = true)]
async fn keep_stage_does_not_jump() {
    let mut script = onboard_read();
    script.extend(host_setup());
    script.extend(set_dpi(ONBOARD_DPI));
    script.extend(set_dpi(800));
    let (opener, ctl) = g502_opener(script);
    let mut cs2 = profile(&["cs2.exe"], 5, 800);
    cs2.mice.get_mut(G502).unwrap().dpi.default_stage = Some(1);
    let mut cfg = Arc::unwrap_or_clone(config(vec![("cs2", cs2)]));
    cfg.settings.daemon.dpi_on_switch = DpiOnSwitch::KeepStage;
    let rig = rig(opener, Arc::new(cfg));
    assert_eq!(dpi_writes_reach(&ctl, 1).await, [ONBOARD_DPI]);

    rig.focus.send(Some(r"C:\x\cs2.exe".into())).unwrap();
    assert_eq!(dpi_writes_reach(&ctl, 2).await, [ONBOARD_DPI, 800]);
}

#[tokio::test(start_paused = true)]
async fn dpi_button_emits_dpi() {
    let mut script = onboard_read();
    script.extend(host_setup());
    script.extend(set_dpi(ONBOARD_DPI));
    script.extend(set_dpi(1600));
    let (opener, ctl) = g502_opener(script);
    let mut rig = rig(opener, config(vec![]));
    dpi_writes_reach(&ctl, 1).await;
    tokio::time::sleep(Duration::from_millis(10)).await;

    let bindings = Bindings {
        normal: BTreeMap::from([(4, ButtonAction::Dpi(DpiAction::Next))]),
        gshift: BTreeMap::new(),
        macros: BTreeMap::new(),
        dpi: DpiStages {
            stages: vec![800, 1600],
            default_index: 0,
            shift: None,
            keep: false,
        },
    };
    rig.buttons.set_bindings(mouse_id(), Some(bindings));
    rig.buttons.buttons(mouse_id(), vec![4]);
    next(&mut rig.events, |e| {
        matches!(e, Event::Dpi { dpi: 1600, .. })
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn write_failed_is_sent_once() {
    let mut script = onboard_read();
    for _ in 0..6 {
        script.extend(host_setup());
        script.push(set_dpi_offline(ONBOARD_DPI));
    }
    let (opener, ctl) = g502_opener(script);
    let mut rig = rig(opener, config(vec![]));
    // the first try and two retries say nothing
    dpi_writes_reach(&ctl, 3).await;
    let failed = |e: &Event| matches!(e, Event::WriteFailed { .. });
    while let Ok(e) = rig.events.try_recv() {
        assert!(!failed(&e), "{e:?}");
    }
    let said = next(&mut rig.events, failed).await;
    assert_eq!(dpi_writes(&ctl).len(), 4);
    let want = Event::WriteFailed {
        id: mouse_id(),
        what: "DPI".into(),
    };
    assert_eq!(said, want);

    dpi_writes_reach(&ctl, 6).await;
    tokio::time::sleep(Duration::from_secs(30)).await;
    while let Ok(e) = rig.events.try_recv() {
        assert!(!failed(&e), "twice: {e:?}");
    }
}

/// Testing on: the remap table read, then written with only G1, as left click.
fn test_on() -> Vec<Exchange> {
    vec![
        reply(0x0A, 3, &[], &[1, 2, 3, 4, 5]),
        reply(0x0A, 4, &[1, 0, 0, 0, 0], &[]),
    ]
}

/// A connected mouse on `config`, with testing on for a connection that closes with the token.
async fn testing(
    config: Arc<Config>,
    then: Vec<Exchange>,
) -> (Rig, FakeControl, CancellationToken) {
    let mut script = host_script();
    script.extend(test_on());
    script.extend(then);
    let (opener, ctl) = g502_opener(script);
    let rig = rig(opener, config);
    dpi_writes_reach(&ctl, 1).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    let closed = CancellationToken::new();
    (rig, ctl, closed)
}

fn start_test(rig: &Rig, closed: &CancellationToken) {
    let peer = Peer {
        id: jsonrpsee::ConnectionId(1),
        closed: closed.clone(),
    };
    rig.engine.button_test(&mouse_id(), Some(peer)).unwrap();
}

fn remap_write(table: &[u8]) -> [u8; 20] {
    frame::request(1, 0x0A, 4, table)
}

#[tokio::test(start_paused = true)]
async fn no_action_runs_while_testing() {
    let (rig, ctl, closed) = testing(with_buttons(vec![("g6", key("a"))], vec![]), vec![]).await;
    start_test(&rig, &closed);
    sent_in_order(&ctl, &[remap_write(&[1, 0, 0, 0, 0])]).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    rig.buttons.buttons(mouse_id(), vec![6]);
    rig.buttons.buttons(mouse_id(), vec![]);
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert_eq!(rig.typer.take(), []);
}

/// G1 bound elsewhere (G2 the left click) is a left click while testing, and the daemon sends nothing
/// for it.
#[tokio::test(start_paused = true)]
async fn left_click_stays_native() {
    let mut script = onboard_read();
    // G1 is the daemon's: out of the table
    script.extend([
        reply(0x09, 1, &[2], &[]),
        reply(0x0A, 3, &[], &[1, 2, 3, 4, 5]),
        reply(0x0A, 4, &[0, 1, 3, 4, 5], &[]),
        reply(0x0A, 3, &[], &[1, 2, 3, 4, 5]),
        reply(0x0A, 1, &[], &[]),
    ]);
    script.extend(set_dpi(ONBOARD_DPI));
    script.extend(test_on());
    let (opener, ctl) = g502_opener(script);
    let left = ButtonAction::Mouse(MouseButton::Left);
    let rig = rig(
        opener,
        with_buttons(vec![("g1", key("a")), ("g2", left)], vec![]),
    );
    dpi_writes_reach(&ctl, 1).await;
    start_test(&rig, &CancellationToken::new());
    sent_in_order(&ctl, &[remap_write(&[1, 0, 0, 0, 0])]).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    rig.buttons.buttons(mouse_id(), vec![1]);
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert_eq!(rig.typer.take(), []);
    // no mode or slot call but the first one into host mode
    assert_eq!(sent(&ctl, frame::request(1, 0x09, 1, &[2])), 1);
    assert_eq!(sent(&ctl, frame::request(1, 0x09, 3, &[0, 1])), 0);
}

#[tokio::test(start_paused = true)]
async fn disconnect_restores_bindings() {
    let mut off = vec![
        reply(0x0A, 3, &[], &[1, 2, 3, 4, 5]),
        reply(0x0A, 4, &[1, 2, 3, 4, 5], &[]),
    ];
    off.extend(set_dpi(ONBOARD_DPI));
    let (rig, ctl, closed) = testing(with_buttons(vec![("g6", key("a"))], vec![]), off).await;
    start_test(&rig, &closed);
    sent_in_order(&ctl, &[remap_write(&[1, 0, 0, 0, 0])]).await;

    closed.cancel();
    dpi_writes_reach(&ctl, 2).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(sent(&ctl, remap_write(&[1, 2, 3, 4, 5])), 2);
    rig.buttons.buttons(mouse_id(), vec![6]);
    assert_eq!(typed_reach(&rig.typer, 1).await, [a(true)]);
}

#[tokio::test(start_paused = true)]
async fn running_macros_stop_when_testing_starts() {
    let held = MacroDef::Toggle {
        steps: vec![Step::Down(parse_combo("a").unwrap()), Step::Wait(10_000)],
    };
    let config = with_buttons(
        vec![("g6", ButtonAction::Macro("hold".into()))],
        vec![("hold", held)],
    );
    let (rig, _ctl, closed) = testing(config, vec![]).await;
    rig.buttons.buttons(mouse_id(), vec![6]);
    assert_eq!(typed_reach(&rig.typer, 1).await, [a(true)]);

    start_test(&rig, &closed);
    assert_eq!(typed_reach(&rig.typer, 2).await, [a(true), a(false)]);
}

/// An empty default profile whose logo is red, with `lights_off_on_lock` as given.
fn red_logo(lights_off_on_lock: bool) -> Arc<Config> {
    let mut cfg = Arc::unwrap_or_clone(config(vec![]));
    cfg.settings.daemon.lights_off_on_lock = lights_off_on_lock;
    let g502 = MouseSettings {
        lighting: BTreeMap::from([(
            "logo".to_owned(),
            Lighting::Fixed {
                rgb: [255, 0, 0],
                brightness: 100,
            },
        )]),
        ..MouseSettings::default()
    };
    let default = cfg.profiles.get_mut(&ProfileId::default_id()).unwrap();
    default.mice.insert(G502.to_owned(), g502);
    Arc::new(cfg)
}

/// The red byte of each lighting write, in order.
fn reds(ctl: &FakeControl) -> Vec<u8> {
    (ctl.writes().iter())
        .filter(|w| w[2] == 0x07 && w[3] >> 4 == 3)
        .map(|w| w[6])
        .collect()
}

#[tokio::test(start_paused = true)]
async fn lock_turns_lights_off_and_unlock_restores() {
    let mut script = host_script();
    script.extend(vec![reply(0x07, 3, &[], &[]); 5]);
    let (opener, ctl) = g502_opener(script);
    let rig = rig(opener, red_logo(true));
    let after = async |event: Option<SessionEvent>, want: &[u8]| {
        if let Some(event) = event {
            rig.engine.session(event);
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
        assert_eq!(reds(&ctl), want);
    };
    after(None, &[255]).await;
    after(Some(SessionEvent::Lock), &[255, 0]).await;
    after(Some(SessionEvent::Unlock), &[255, 0, 255]).await;
    after(Some(SessionEvent::Suspend), &[255, 0, 255, 0]).await;
    // and stopping while it's dark gives them back
    rig.engine.stop().await;
    assert_eq!(reds(&ctl), [255, 0, 255, 0, 255]);
}

#[tokio::test(start_paused = true)]
async fn setting_off_does_nothing() {
    let mut script = host_script();
    script.extend(vec![reply(0x07, 3, &[], &[]); 2]);
    let (opener, ctl) = g502_opener(script);
    let rig = rig(opener, red_logo(false));
    tokio::time::sleep(Duration::from_secs(1)).await;
    rig.engine.session(SessionEvent::Lock);
    tokio::time::sleep(Duration::from_secs(1)).await;
    rig.engine.stop().await;
    assert_eq!(reds(&ctl), [255]);
}

#[tokio::test(start_paused = true)]
async fn no_polling_without_running_links() {
    let without = config(vec![("cs2", profile(&["cs2.exe"], 2, 800))]);
    let (config_tx, config_rx) = watch::channel(without);
    let listed = Arc::new(AtomicUsize::new(0));
    let count = listed.clone();
    let list = move || {
        count.fetch_add(1, Ordering::SeqCst);
        Vec::new()
    };
    tokio::spawn(follow_running(config_rx, list, |_| {}));
    tokio::time::sleep(Duration::from_secs(60)).await;
    assert_eq!(listed.load(Ordering::SeqCst), 0);

    let mut chat = profile(&[], 2, 800);
    chat.running_apps = vec!["chat.exe".into()];
    config_tx.send(config(vec![("chat", chat)])).unwrap();
    tokio::time::sleep(Duration::from_secs(5)).await;
    assert_eq!(listed.load(Ordering::SeqCst), 3, "at once, then every 2 s");
}
