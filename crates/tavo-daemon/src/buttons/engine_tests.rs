use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tavo_core::DeviceId;
use tavo_core::config::{
    ButtonAction, DpiAction, KeyCombo, MacroDef, MouseButton, ProfileAction, ProfileId, Step, Tilt,
    parse_combo,
};
use tavo_ipc::Event;
use tokio::sync::{broadcast, mpsc};
use tokio::time::{Instant, sleep_until};

use super::*;
use crate::input::{FakeTyper, Input};

const CTRL: u8 = 0xE0;
const SHIFT: u8 = 0xE1;
const A: u8 = 0x04;
const C: u8 = 0x06;
const E: u8 = 0x08;
const Q: u8 = 0x14;
const R: u8 = 0x15;
const V: u8 = 0x19;
const W: u8 = 0x1A;

#[derive(Default)]
struct Dpis(Mutex<Vec<u16>>);

impl Dpis {
    fn take(&self) -> Vec<u16> {
        std::mem::take(&mut self.0.lock().unwrap())
    }
}

impl DpiSink for Dpis {
    fn set_dpi(&self, id: &DeviceId, dpi: u16, _stage: Option<usize>) {
        assert_eq!(*id, mouse());
        self.0.lock().unwrap().push(dpi);
    }

    fn show_battery(&self, id: &DeviceId, stage: usize) {
        assert_eq!(*id, mouse());
        // stage + 10_000 tells it from a DPI in the same list
        self.0.lock().unwrap().push(10_000 + stage as u16);
    }
}

struct Harness {
    engine: ButtonEngine,
    typer: Arc<FakeTyper>,
    dpi: Arc<Dpis>,
    profiles: mpsc::UnboundedReceiver<ProfileAction>,
    events: broadcast::Receiver<Event>,
    start: Instant,
}

impl Harness {
    fn new(bindings: Bindings) -> Harness {
        let typer = Arc::new(FakeTyper::default());
        let dpi = Arc::new(Dpis::default());
        let (profile_tx, profiles) = mpsc::unbounded_channel();
        let (events_tx, events) = broadcast::channel(64);
        let engine = ButtonEngine::start(typer.clone(), dpi.clone(), profile_tx, events_tx);
        engine.set_bindings(mouse(), Some(bindings));
        Harness {
            engine,
            typer,
            dpi,
            profiles,
            events,
            start: Instant::now(),
        }
    }

    fn press(&self, pressed: &[u8]) {
        self.engine.buttons(mouse(), pressed.to_vec());
    }

    /// Presses and releases one button.
    fn click(&self, button: u8) {
        self.press(&[button]);
        self.press(&[]);
    }

    /// Lets everything due up to `ms` after the start run.
    async fn at(&self, ms: u64) {
        sleep_until(self.start + Duration::from_millis(ms)).await;
    }

    fn typed(&self) -> Vec<Input> {
        self.typer.take()
    }

    fn macro_events(&mut self) -> Vec<(String, bool)> {
        std::iter::from_fn(|| self.events.try_recv().ok())
            .map(|e| match e {
                Event::Macro { id, name, running } => {
                    assert_eq!(id, mouse());
                    (name, running)
                }
                other => panic!("unexpected {other:?}"),
            })
            .collect()
    }
}

fn mouse() -> DeviceId {
    DeviceId::new(0x046d, 0xc539, 1)
}

fn combo(s: &str) -> KeyCombo {
    parse_combo(s).unwrap()
}

fn key(usage: u8, down: bool) -> Input {
    Input::Key { usage, down }
}

fn tap(usage: u8) -> [Input; 2] {
    [key(usage, true), key(usage, false)]
}

fn taps(usage: u8, n: usize) -> Vec<Input> {
    (0..n).flat_map(|_| tap(usage)).collect()
}

fn bindings(normal: Vec<(u8, ButtonAction)>) -> Bindings {
    Bindings {
        normal: normal.into_iter().collect(),
        gshift: BTreeMap::new(),
        macros: BTreeMap::new(),
        dpi: DpiStages {
            stages: vec![800, 1600, 3200],
            default_index: 1,
            shift: Some(400),
            keep: false,
        },
    }
}

/// G4 runs macro `name`.
fn macro_on_g4(name: &str, def: MacroDef) -> Bindings {
    let mut b = bindings(vec![(4, ButtonAction::Macro(name.into()))]);
    b.macros.insert(name.into(), def);
    b
}

fn hold_w() -> Vec<Step> {
    vec![Step::Down(combo("w")), Step::Wait(1000)]
}

#[tokio::test(start_paused = true)]
async fn key_combo_press_release_order() {
    let h = Harness::new(bindings(vec![(
        4,
        ButtonAction::Key(combo("ctrl+shift+c")),
    )]));
    h.press(&[4]);
    h.at(1).await;
    assert_eq!(h.typed(), [key(CTRL, true), key(SHIFT, true), key(C, true)]);
    h.press(&[]);
    h.at(2).await;
    assert_eq!(
        h.typed(),
        [key(C, false), key(SHIFT, false), key(CTRL, false)]
    );
}

#[tokio::test(start_paused = true)]
async fn once_ignores_presses_while_running() {
    let h = Harness::new(macro_on_g4(
        "gg",
        MacroDef::Once {
            steps: vec![Step::Tap(combo("a")), Step::Wait(100)],
        },
    ));
    h.click(4);
    h.at(50).await;
    h.click(4);
    h.at(200).await;
    assert_eq!(h.typed(), tap(A));
    h.click(4);
    h.at(210).await;
    assert_eq!(h.typed(), [key(A, true)]);
}

#[tokio::test(start_paused = true)]
async fn while_held_repeats_until_release() {
    let h = Harness::new(macro_on_g4(
        "spray",
        MacroDef::WhileHeld {
            steps: vec![Step::Tap(combo("a")), Step::Wait(30)],
        },
    ));
    h.press(&[4]);
    // Passes start at 0, 50 and 100; the one running at the release finishes.
    h.at(110).await;
    h.press(&[]);
    h.at(400).await;
    assert_eq!(h.typed(), taps(A, 3));
}

#[tokio::test(start_paused = true)]
async fn toggle_stops_on_second_press() {
    let mut h = Harness::new(macro_on_g4(
        "run",
        MacroDef::Toggle {
            steps: vec![Step::Tap(combo("a")), Step::Wait(30)],
        },
    ));
    h.click(4);
    // The third tap is down from 100 to 120: stopping at 110 lets it up at once.
    h.at(110).await;
    h.click(4);
    h.at(115).await;
    assert_eq!(h.typed(), taps(A, 3));
    h.at(400).await;
    assert_eq!(h.typed(), []);
    assert_eq!(
        h.macro_events(),
        [("run".to_owned(), true), ("run".to_owned(), false)]
    );
}

#[tokio::test(start_paused = true)]
async fn toggle_stops_on_stop_button() {
    let mut b = macro_on_g4(
        "run",
        MacroDef::Toggle {
            steps: vec![Step::Tap(combo("a")), Step::Wait(30)],
        },
    );
    b.normal.insert(5, ButtonAction::Stop("run".into()));
    let h = Harness::new(b);
    h.click(4);
    h.at(110).await;
    h.click(5);
    h.at(115).await;
    assert_eq!(h.typed(), taps(A, 3));
    h.at(400).await;
    assert_eq!(h.typed(), []);
}

/// A pass with no waits repeats at most every 10 ms, and a stop still lets go at once.
#[tokio::test(start_paused = true)]
async fn repeating_without_waits_is_bounded() {
    let h = Harness::new(macro_on_g4(
        "clicker",
        MacroDef::Toggle {
            steps: vec![Step::Down(combo("w")), Step::Click(MouseButton::Left)],
        },
    ));
    h.click(4);
    // Stepped by hand: a busy macro would keep the paused clock from moving on by itself.
    for _ in 0..105 {
        tokio::time::advance(Duration::from_millis(1)).await;
    }
    let clicks = (h.typed().iter())
        .filter(|i| {
            **i == Input::Mouse {
                button: MouseButton::Left,
                down: true,
            }
        })
        .count();
    // At most one pass per 10 ms; timers may fire a tick late, so a few fewer is fine.
    assert!((8..=11).contains(&clicks), "{clicks} passes in 105 ms");
    h.click(4);
    tokio::time::advance(Duration::from_millis(1)).await;
    assert_eq!(h.typed(), [key(W, false)]);
    for _ in 0..100 {
        tokio::time::advance(Duration::from_millis(1)).await;
    }
    assert_eq!(h.typed(), []);
}

#[tokio::test(start_paused = true)]
async fn sequence_press_hold_release() {
    let h = Harness::new(macro_on_g4(
        "combo",
        MacroDef::Sequence {
            press: vec![Step::Tap(combo("q"))],
            hold: vec![Step::Tap(combo("e")), Step::Wait(30)],
            release: vec![Step::Tap(combo("r"))],
        },
    ));
    h.press(&[4]);
    // q 0-20, then e taps from 20, 70 and 120: the release at 130 cuts the third one short.
    h.at(130).await;
    h.press(&[]);
    h.at(131).await;
    let mut want = tap(Q).to_vec();
    want.extend(taps(E, 3));
    want.push(key(R, true));
    assert_eq!(h.typed(), want);
    h.at(300).await;
    assert_eq!(h.typed(), [key(R, false)]);
}

#[tokio::test(start_paused = true)]
async fn switching_bindings_releases_held_keys() {
    let h = Harness::new(macro_on_g4("hold", MacroDef::Once { steps: hold_w() }));
    h.click(4);
    h.at(100).await;
    assert_eq!(h.typed(), [key(W, true)]);
    h.engine.set_bindings(mouse(), Some(bindings(vec![])));
    h.at(101).await;
    assert_eq!(h.typed(), [key(W, false)]);
    h.at(2000).await;
    assert_eq!(h.typed(), []);
}

#[tokio::test(start_paused = true)]
async fn gshift_uses_alternate_and_stops_macros() {
    let mut b = bindings(vec![
        (4, ButtonAction::Key(combo("c"))),
        (5, ButtonAction::Macro("run".into())),
        (6, ButtonAction::GShift),
    ]);
    b.gshift.insert(4, ButtonAction::Key(combo("v")));
    b.macros
        .insert("run".into(), MacroDef::Toggle { steps: hold_w() });
    let mut h = Harness::new(b);
    h.click(5);
    h.at(10).await;
    assert_eq!(h.typed(), [key(W, true)]);
    h.press(&[6]);
    h.at(20).await;
    assert_eq!(h.typed(), [key(W, false)]);
    assert_eq!(
        h.macro_events(),
        [("run".to_owned(), true), ("run".to_owned(), false)]
    );
    h.press(&[4, 6]);
    h.at(30).await;
    assert_eq!(h.typed(), [key(V, true)]);
    // Letting go of G-Shift first releases v; G4's release then belongs to v, not c.
    h.press(&[4]);
    h.at(40).await;
    assert_eq!(h.typed(), [key(V, false)]);
    h.press(&[]);
    h.at(50).await;
    assert_eq!(h.typed(), []);
    h.click(4);
    h.at(60).await;
    assert_eq!(h.typed(), tap(C));
}

#[tokio::test(start_paused = true)]
async fn dpi_shift_restores_stage() {
    let h = Harness::new(bindings(vec![(6, ButtonAction::Dpi(DpiAction::Shift))]));
    h.press(&[6]);
    h.at(1).await;
    assert_eq!(h.dpi.take(), [400]);
    h.press(&[]);
    h.at(2).await;
    assert_eq!(h.dpi.take(), [1600]);
}

/// The battery button asks for the charge on the DPI lights and gives the current stage to go back to.
#[tokio::test(start_paused = true)]
async fn battery_button_keeps_the_stage_to_restore() {
    let h = Harness::new(bindings(vec![
        (1, ButtonAction::Dpi(DpiAction::Next)),
        (9, ButtonAction::Battery),
    ]));
    h.click(1);
    h.click(9);
    h.at(1).await;
    // 3200 is stage 2 (from 0); 10_000 marks the battery call, which gets that stage back
    assert_eq!(h.dpi.take(), [3200, 10_000 + 2]);
}

#[tokio::test(start_paused = true)]
async fn dpi_next_previous_cycle() {
    let b = bindings(vec![
        (1, ButtonAction::Dpi(DpiAction::Next)),
        (2, ButtonAction::Dpi(DpiAction::Previous)),
        (3, ButtonAction::Dpi(DpiAction::Cycle)),
        (7, ButtonAction::Dpi(DpiAction::Default)),
    ]);
    let h = Harness::new(b.clone());
    for button in [1, 1, 2, 2, 2, 3, 3, 3] {
        h.click(button);
    }
    h.at(1).await;
    assert_eq!(h.dpi.take(), [3200, 3200, 1600, 800, 800, 1600, 3200, 800]);
    h.click(7);
    h.at(2).await;
    assert_eq!(h.dpi.take(), [1600]);
    h.click(2);
    // New bindings start again from the default stage.
    h.engine.set_bindings(mouse(), Some(b));
    h.click(1);
    h.at(3).await;
    assert_eq!(h.dpi.take(), [800, 3200]);
}

#[tokio::test(start_paused = true)]
async fn tilt_repeats_while_held() {
    let h = Harness::new(bindings(vec![
        (10, ButtonAction::Tilt(Tilt::Left)),
        (11, ButtonAction::Tilt(Tilt::Right)),
    ]));
    h.press(&[10]);
    h.at(120).await;
    h.press(&[]);
    h.at(300).await;
    assert_eq!(h.typed(), vec![Input::HWheel(-120); 3]);
    h.click(11);
    h.at(400).await;
    assert_eq!(h.typed(), [Input::HWheel(120)]);
}

#[tokio::test(start_paused = true)]
async fn profile_buttons_reach_the_channel() {
    let cs2 = ProfileAction::Select(ProfileId::new("cs2").unwrap());
    let mut h = Harness::new(bindings(vec![
        (7, ButtonAction::Profile(ProfileAction::Cycle)),
        (8, ButtonAction::Profile(cs2.clone())),
    ]));
    h.click(7);
    h.click(8);
    h.at(1).await;
    assert_eq!(h.profiles.try_recv(), Ok(ProfileAction::Cycle));
    assert_eq!(h.profiles.try_recv(), Ok(cs2));
    assert!(h.profiles.try_recv().is_err());
}

#[tokio::test(start_paused = true)]
async fn stop_releases_everything() {
    let mut b = bindings(vec![
        (4, ButtonAction::Key(combo("ctrl+c"))),
        (5, ButtonAction::Mouse(MouseButton::Back)),
        (6, ButtonAction::Macro("run".into())),
    ]);
    b.macros
        .insert("run".into(), MacroDef::Toggle { steps: hold_w() });
    let h = Harness::new(b);
    h.press(&[4, 5, 6]);
    h.at(10).await;
    assert_eq!(h.typed().len(), 4);
    h.engine.stop().await;
    let released = h.typed();
    for up in [
        key(C, false),
        key(CTRL, false),
        Input::Mouse {
            button: MouseButton::Back,
            down: false,
        },
        key(W, false),
    ] {
        assert!(released.contains(&up), "{up:?} not in {released:?}");
    }
    assert_eq!(released.len(), 4, "{released:?}");
    h.press(&[4]);
    h.at(2000).await;
    assert_eq!(h.typed(), []);
}

#[tokio::test(start_paused = true)]
async fn macro_events_start_and_stop() {
    let mut b = macro_on_g4(
        "gg",
        MacroDef::Once {
            steps: vec![Step::Tap(combo("a"))],
        },
    );
    b.normal.insert(5, ButtonAction::Macro("run".into()));
    b.macros
        .insert("run".into(), MacroDef::Toggle { steps: hold_w() });
    let mut h = Harness::new(b);
    h.click(4);
    h.at(100).await;
    assert_eq!(
        h.macro_events(),
        [("gg".to_owned(), true), ("gg".to_owned(), false)]
    );
    h.click(5);
    h.at(200).await;
    assert_eq!(h.macro_events(), [("run".to_owned(), true)]);
    h.click(5);
    h.at(201).await;
    assert_eq!(h.macro_events(), [("run".to_owned(), false)]);
}
