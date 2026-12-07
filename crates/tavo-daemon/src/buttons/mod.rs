//! The button engine: turns the buttons held down on each mouse into actions, runs macros on their
//! own tasks and types through a [`Typer`](crate::input::Typer).

use std::collections::BTreeMap;

use tavo_core::DeviceId;
use tavo_core::config::{ButtonAction, MacroDef};

mod engine;
mod macros;

pub use engine::*;

#[cfg(test)]
mod engine_tests;

/// A mouse's DPI stages as the engine steps through them.
#[derive(Debug, Clone, PartialEq)]
pub struct DpiStages {
    pub stages: Vec<u16>,
    pub default_index: usize,
    /// The DPI while a `dpi = "shift"` button is held.
    pub shift: Option<u16>,
    /// New bindings stay on the stage the mouse is on instead of going to the default one.
    pub keep: bool,
}

/// What the daemon runs for one mouse: only the buttons it runs, by G number.
#[derive(Debug, Clone, PartialEq)]
pub struct Bindings {
    pub normal: BTreeMap<u8, ButtonAction>,
    /// Laid over `normal` while a G-Shift button is held.
    pub gshift: BTreeMap<u8, ButtonAction>,
    pub macros: BTreeMap<String, MacroDef>,
    pub dpi: DpiStages,
}

/// Sets a mouse's DPI without blocking the caller. `stage` is the stage's index when the DPI is one
/// of the profile's, for the DPI lights.
pub trait DpiSink: Send + Sync + 'static {
    fn set_dpi(&self, id: &DeviceId, dpi: u16, stage: Option<usize>);

    /// The battery button: shows the charge on the DPI lights for a moment, then shows stage
    /// `stage` (from 0) again.
    fn show_battery(&self, id: &DeviceId, stage: usize);
}
