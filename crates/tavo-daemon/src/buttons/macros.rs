//! Running a macro's steps, and the keys and buttons held down that a stop must let go of.

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tavo_core::config::{KeyCombo, MacroDef, Step, modifier_usages};
use tokio::sync::watch;
use tokio::time::{Instant, sleep, sleep_until};

use crate::input::{Input, Typer};

/// How long a `tap` holds its key down.
const TAP: Duration = Duration::from_millis(20);
/// The shortest time one pass of a repeating macro takes.
const MIN_PASS: Duration = Duration::from_millis(10);

/// What is held down on one mouse, by owner: a pressed binding or a running macro. A released owner
/// can't send anymore, so a task stopped between two steps can't press a key again.
#[derive(Default)]
pub(super) struct HeldSet {
    next: u64,
    live: BTreeSet<u64>,
    /// The input that lets go of each thing held down, with its owner, in press order.
    down: Vec<(u64, Input)>,
}

impl HeldSet {
    pub fn owner(&mut self) -> u64 {
        self.next += 1;
        self.live.insert(self.next);
        self.next
    }

    fn send(&mut self, typer: &dyn Typer, owner: u64, input: Input) {
        if !self.live.contains(&owner) {
            return;
        }
        match release_of(&input) {
            Some(up) if !self.down.contains(&(owner, up.clone())) => self.down.push((owner, up)),
            Some(_) => {}
            None => self.down.retain(|(o, up)| (*o, up) != (owner, &input)),
        }
        typer.send(input);
    }

    /// Ends `owner` and lets go of what it holds, last pressed first, except what another owner
    /// still holds. Returns whether it was live.
    fn release(&mut self, typer: &dyn Typer, owner: u64) -> bool {
        let (mine, rest) = std::mem::take(&mut self.down)
            .into_iter()
            .partition::<Vec<_>, _>(|(o, _)| *o == owner);
        self.down = rest;
        for (_, up) in mine.into_iter().rev() {
            if !self.down.iter().any(|(_, other)| *other == up) {
                typer.send(up);
            }
        }
        self.live.remove(&owner)
    }

    pub fn release_all(&mut self, typer: &dyn Typer) {
        for owner in std::mem::take(&mut self.live).into_iter().rev() {
            self.release(typer, owner);
        }
    }
}

/// The up that undoes a down, if `input` is one.
fn release_of(input: &Input) -> Option<Input> {
    match *input {
        Input::Key { usage, down: true } => Some(Input::Key { usage, down: false }),
        Input::Mouse { button, down: true } => Some(Input::Mouse {
            button,
            down: false,
        }),
        Input::Media { media, down: true } => Some(Input::Media { media, down: false }),
        _ => None,
    }
}

/// Sends input as one owner of a mouse's [`HeldSet`].
#[derive(Clone)]
pub(super) struct Holder {
    pub typer: Arc<dyn Typer>,
    pub held: Arc<Mutex<HeldSet>>,
    pub owner: u64,
}

impl Holder {
    pub fn send(&self, input: Input) {
        (self.held.lock().unwrap()).send(&*self.typer, self.owner, input);
    }

    /// Modifiers down then the key; up in reverse.
    pub fn combo(&self, combo: KeyCombo, down: bool) {
        let mut usages = modifier_usages(combo.mods);
        if combo.key != 0 {
            usages.push(combo.key);
        }
        if !down {
            usages.reverse();
        }
        for usage in usages {
            self.send(Input::Key { usage, down });
        }
    }

    /// See [`HeldSet::release`].
    pub fn release(&self) -> bool {
        (self.held.lock().unwrap()).release(&*self.typer, self.owner)
    }

    pub fn is_live(&self) -> bool {
        self.held.lock().unwrap().live.contains(&self.owner)
    }
}

/// Runs one start of a macro until it ends by itself. `held` turns false when its button is let
/// go; `hold` is what a sequence's `hold` steps send as, so cutting them short lets go of only those.
pub(super) async fn run(
    def: MacroDef,
    out: &Holder,
    hold: &Holder,
    mut held: watch::Receiver<bool>,
) {
    match def {
        MacroDef::Once { steps } => run_steps(&steps, out).await,
        MacroDef::WhileHeld { steps } => loop {
            repeat_pass(&steps, out).await;
            if !*held.borrow() {
                break;
            }
        },
        MacroDef::Toggle { steps } => loop {
            repeat_pass(&steps, out).await;
        },
        MacroDef::Sequence {
            press,
            hold: hold_steps,
            release,
        } => {
            run_steps(&press, out).await;
            tokio::select! {
                biased;
                _ = held.wait_for(|held| !held) => {}
                () = async { loop { repeat_pass(&hold_steps, hold).await } } => {}
            }
            hold.release();
            run_steps(&release, out).await;
        }
    }
}

/// One pass of a repeating macro.
async fn repeat_pass(steps: &[Step], out: &Holder) {
    let start = Instant::now();
    run_steps(steps, out).await;
    // Safety bound: a pass without waits would otherwise flood the typer and pin a worker.
    sleep_until(start + MIN_PASS).await;
    // A pass that already took MIN_PASS may never have yielded; it must, to stay abortable.
    tokio::task::yield_now().await;
}

async fn run_steps(steps: &[Step], out: &Holder) {
    for step in steps {
        match step {
            Step::Tap(combo) => {
                out.combo(*combo, true);
                sleep(TAP).await;
                out.combo(*combo, false);
            }
            Step::Down(combo) => out.combo(*combo, true),
            Step::Up(combo) => out.combo(*combo, false),
            Step::Wait(ms) => sleep(Duration::from_millis(u64::from(*ms))).await,
            Step::Text(text) => out.send(Input::Text(text.clone())),
            Step::Click(button) => {
                for down in [true, false] {
                    out.send(Input::Mouse {
                        button: *button,
                        down,
                    });
                }
            }
            Step::Media(media) => {
                for down in [true, false] {
                    out.send(Input::Media {
                        media: *media,
                        down,
                    });
                }
            }
        }
    }
}
