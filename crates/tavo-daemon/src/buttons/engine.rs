//! One task owns every mouse's button state; the handle only sends it commands, so nothing here
//! makes the device reader wait.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tavo_core::DeviceId;
use tavo_core::config::{ButtonAction, DpiAction, MacroDef, ProfileAction, Tilt};
use tavo_ipc::Event;
use tokio::sync::{broadcast, mpsc, oneshot, watch};
use tokio::task::JoinHandle;
use tracing::warn;

use super::macros::{self, HeldSet, Holder};
use super::{Bindings, DpiSink};
use crate::input::{Input, Typer};

/// How often a held tilt scrolls again.
const TILT_REPEAT: Duration = Duration::from_millis(50);
/// One horizontal wheel notch.
const WHEEL_DELTA: i32 = 120;

enum Command {
    Bindings(DeviceId, Option<Bindings>),
    Buttons(DeviceId, Vec<u8>),
    ReleaseAll,
    Stop(oneshot::Sender<()>),
}

/// Turns pressed-button sets into actions. All but [`ButtonEngine::stop`] only queue a command.
pub struct ButtonEngine {
    commands: mpsc::UnboundedSender<Command>,
    /// The DPI stage each mouse it runs is on, as of the last command handled.
    stages: Arc<Mutex<Vec<(DeviceId, usize)>>>,
}

impl ButtonEngine {
    pub fn start(
        typer: Arc<dyn Typer>,
        dpi: Arc<dyn DpiSink>,
        profile: mpsc::UnboundedSender<ProfileAction>,
        events: broadcast::Sender<Event>,
    ) -> ButtonEngine {
        let (commands, mut rx) = mpsc::unbounded_channel();
        let sinks = Sinks {
            typer,
            dpi,
            profile,
            events,
        };
        let stages: Arc<Mutex<Vec<(DeviceId, usize)>>> = Arc::default();
        let shared = stages.clone();
        tokio::spawn(async move {
            let mut mice: Vec<Mouse> = Vec::new();
            while let Some(command) = rx.recv().await {
                match command {
                    Command::Bindings(id, bindings) => {
                        let found = mice.iter().position(|m| m.id == id);
                        if let Some(i) = found {
                            mice[i].stop_all(&sinks);
                        }
                        match (found, bindings) {
                            (Some(i), None) => drop(mice.swap_remove(i)),
                            (Some(i), Some(bindings)) => mice[i].set_bindings(bindings),
                            (None, Some(bindings)) => mice.push(Mouse::new(id, bindings)),
                            (None, None) => {}
                        }
                    }
                    Command::Buttons(id, pressed) => {
                        if let Some(mouse) = mice.iter_mut().find(|m| m.id == id) {
                            mouse.buttons(&sinks, pressed);
                        }
                    }
                    Command::ReleaseAll => mice.iter_mut().for_each(|m| m.stop_all(&sinks)),
                    Command::Stop(done) => {
                        mice.iter_mut().for_each(|m| m.stop_all(&sinks));
                        let _ = done.send(());
                        break;
                    }
                }
                *shared.lock().unwrap() = mice.iter().map(|m| (m.id.clone(), m.stage)).collect();
            }
        });
        ButtonEngine { commands, stages }
    }

    /// The index of the DPI stage `id` is on; `None` when the daemon doesn't run its buttons.
    pub fn stage(&self, id: &DeviceId) -> Option<usize> {
        let stages = self.stages.lock().unwrap();
        stages
            .iter()
            .find(|(m, _)| m == id)
            .map(|(_, stage)| *stage)
    }

    /// `None`: the daemon doesn't run this mouse's buttons now. Either way its macros stop.
    pub fn set_bindings(&self, id: DeviceId, bindings: Option<Bindings>) {
        let _ = self.commands.send(Command::Bindings(id, bindings));
    }

    /// The G numbers held down on `id` now.
    pub fn buttons(&self, id: DeviceId, pressed: Vec<u8>) {
        let _ = self.commands.send(Command::Buttons(id, pressed));
    }

    /// Stops every macro and lets go of everything held down, on every mouse.
    pub fn release_all(&self) {
        let _ = self.commands.send(Command::ReleaseAll);
    }

    /// Like [`ButtonEngine::release_all`], then ends the engine. Returns once every release has
    /// been handed to the typer.
    pub async fn stop(&self) {
        let (done, wait) = oneshot::channel();
        if self.commands.send(Command::Stop(done)).is_ok() {
            let _ = wait.await;
        }
    }
}

/// Where actions go.
struct Sinks {
    typer: Arc<dyn Typer>,
    dpi: Arc<dyn DpiSink>,
    profile: mpsc::UnboundedSender<ProfileAction>,
    events: broadcast::Sender<Event>,
}

/// One mouse's state.
struct Mouse {
    id: DeviceId,
    bindings: Bindings,
    /// Index into `bindings.dpi.stages`.
    stage: usize,
    pressed: BTreeSet<u8>,
    /// What each held button was bound to when pressed: its release goes to the same action.
    active: BTreeMap<u8, Active>,
    held: Arc<Mutex<HeldSet>>,
    macros: BTreeMap<String, Run>,
}

struct Active {
    action: ButtonAction,
    out: Holder,
    tilt: Option<JoinHandle<()>>,
    /// Tells a macro this press started that its button was let go.
    macro_held: Option<watch::Sender<bool>>,
}

/// A started macro.
struct Run {
    task: JoinHandle<()>,
    out: Holder,
    hold: Holder,
}

impl Mouse {
    fn new(id: DeviceId, bindings: Bindings) -> Mouse {
        Mouse {
            id,
            stage: bindings.dpi.default_index,
            bindings,
            pressed: BTreeSet::new(),
            active: BTreeMap::new(),
            held: Arc::default(),
            macros: BTreeMap::new(),
        }
    }

    fn set_bindings(&mut self, bindings: Bindings) {
        self.stage = match bindings.dpi.keep {
            true => self.stage.min(bindings.dpi.stages.len().saturating_sub(1)),
            false => bindings.dpi.default_index,
        };
        self.bindings = bindings;
    }

    fn holder(&self, sinks: &Sinks) -> Holder {
        Holder {
            typer: sinks.typer.clone(),
            held: self.held.clone(),
            owner: self.held.lock().unwrap().owner(),
        }
    }

    fn buttons(&mut self, sinks: &Sinks, pressed: Vec<u8>) {
        let pressed: BTreeSet<u8> = pressed.into_iter().collect();
        let released: Vec<u8> = self.pressed.difference(&pressed).copied().collect();
        let new: Vec<u8> = pressed.difference(&self.pressed).copied().collect();
        self.pressed = pressed;
        for button in released {
            self.release(sinks, button);
        }
        for button in new {
            self.press(sinks, button);
        }
    }

    fn press(&mut self, sinks: &Sinks, button: u8) {
        let shifted = (self.active.values()).any(|a| a.action == ButtonAction::GShift);
        let action = (shifted.then(|| self.bindings.gshift.get(&button)).flatten())
            .or_else(|| self.bindings.normal.get(&button))
            .cloned();
        let Some(action) = action else { return };
        let out = self.holder(sinks);
        let mut tilt = None;
        let mut macro_held = None;
        match &action {
            ButtonAction::Off => {}
            ButtonAction::Mouse(button) => out.send(Input::Mouse {
                button: *button,
                down: true,
            }),
            ButtonAction::Key(combo) => out.combo(*combo, true),
            ButtonAction::Media(media) => out.send(Input::Media {
                media: *media,
                down: true,
            }),
            ButtonAction::Tilt(direction) => {
                let delta = match direction {
                    Tilt::Left => -WHEEL_DELTA,
                    Tilt::Right => WHEEL_DELTA,
                };
                out.send(Input::HWheel(delta));
                let out = out.clone();
                tilt = Some(tokio::spawn(async move {
                    loop {
                        tokio::time::sleep(TILT_REPEAT).await;
                        out.send(Input::HWheel(delta));
                    }
                }));
            }
            ButtonAction::Dpi(dpi) => self.dpi(sinks, *dpi),
            ButtonAction::Profile(profile) => {
                let _ = sinks.profile.send(profile.clone());
            }
            ButtonAction::Macro(name) => macro_held = self.start_macro(sinks, name),
            ButtonAction::Stop(name) => self.stop_macro(sinks, name),
            ButtonAction::GShift => self.stop_all(sinks),
            ButtonAction::Battery => sinks.dpi.show_battery(&self.id, self.stage),
        }
        let active = Active {
            action,
            out,
            tilt,
            macro_held,
        };
        self.active.insert(button, active);
    }

    fn release(&mut self, sinks: &Sinks, button: u8) {
        let Some(active) = self.active.remove(&button) else {
            return;
        };
        if let Some(tilt) = active.tilt {
            tilt.abort();
        }
        // Lets go of the keys and buttons this press holds, in reverse.
        active.out.release();
        match active.action {
            ButtonAction::Dpi(DpiAction::Shift) => self.apply_stage(sinks),
            ButtonAction::Macro(_) => {
                if let Some(held) = active.macro_held {
                    let _ = held.send(false);
                }
            }
            ButtonAction::GShift => self.stop_all(sinks),
            _ => {}
        }
    }

    fn dpi(&mut self, sinks: &Sinks, action: DpiAction) {
        let dpi = &self.bindings.dpi;
        let last = dpi.stages.len().saturating_sub(1);
        self.stage = match action {
            DpiAction::Shift => {
                if let Some(shift) = dpi.shift {
                    sinks.dpi.set_dpi(&self.id, shift, None);
                }
                return;
            }
            DpiAction::Next => (self.stage + 1).min(last),
            DpiAction::Previous => self.stage.saturating_sub(1),
            DpiAction::Cycle if self.stage >= last => 0,
            DpiAction::Cycle => self.stage + 1,
            DpiAction::Default => dpi.default_index,
        };
        self.apply_stage(sinks);
    }

    fn apply_stage(&self, sinks: &Sinks) {
        if let Some(&dpi) = self.bindings.dpi.stages.get(self.stage) {
            sinks.dpi.set_dpi(&self.id, dpi, Some(self.stage));
        }
    }

    fn running(&self, name: &str) -> bool {
        self.macros.get(name).is_some_and(|run| run.out.is_live())
    }

    /// Starts macro `name` for a press, or stops a running toggle. Returns the sender that tells
    /// the new run its button was let go.
    fn start_macro(&mut self, sinks: &Sinks, name: &str) -> Option<watch::Sender<bool>> {
        let Some(def) = self.bindings.macros.get(name).cloned() else {
            warn!(name, "a button runs a macro that doesn't exist");
            return None;
        };
        if self.running(name) {
            if matches!(def, MacroDef::Toggle { .. }) {
                self.stop_macro(sinks, name);
            }
            return None;
        }
        let (held, held_rx) = watch::channel(true);
        let (out, hold) = (self.holder(sinks), self.holder(sinks));
        let event = |running| Event::Macro {
            id: self.id.clone(),
            name: name.to_owned(),
            running,
        };
        let _ = sinks.events.send(event(true));
        let (events, stopped) = (sinks.events.clone(), event(false));
        let task = tokio::spawn({
            let (out, hold) = (out.clone(), hold.clone());
            async move {
                macros::run(def, &out, &hold, held_rx).await;
                hold.release();
                if out.release() {
                    let _ = events.send(stopped);
                }
            }
        });
        self.macros.insert(name.to_owned(), Run { task, out, hold });
        Some(held)
    }

    fn stop_macro(&mut self, sinks: &Sinks, name: &str) {
        if let Some(run) = self.macros.remove(name) {
            self.stop_run(sinks, name, run);
        }
    }

    fn stop_run(&self, sinks: &Sinks, name: &str, run: Run) {
        run.task.abort();
        run.hold.release();
        if run.out.release() {
            let _ = sinks.events.send(Event::Macro {
                id: self.id.clone(),
                name: name.to_owned(),
                running: false,
            });
        }
    }

    /// Stops every macro and lets go of everything held down. Held buttons keep their action, so a
    /// held `dpi = "shift"` still restores the stage on release.
    fn stop_all(&mut self, sinks: &Sinks) {
        for (name, run) in std::mem::take(&mut self.macros) {
            self.stop_run(sinks, &name, run);
        }
        for tilt in self.active.values().filter_map(|a| a.tilt.as_ref()) {
            tilt.abort();
        }
        self.held.lock().unwrap().release_all(&*sinks.typer);
    }
}
