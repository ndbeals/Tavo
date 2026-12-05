//! The dev screens (`--screen <id>`): each sets the fake daemon up to match one approved design.
//! The task that builds a screen adds its entry.

#[allow(unused_imports)] // until the first screen, Task 6
pub use crate::model::{Opening, Overlay, View};

use super::FakeDaemon;

pub struct Screen {
    pub id: &'static str,
    /// The window's size.
    pub size: (f32, f32),
    /// Changes the seeded daemon, and says what the window opens on.
    pub setup: fn(&mut FakeDaemon) -> Opening,
}

const SCREENS: &[Screen] = &[];

pub fn find(id: &str) -> Option<&'static Screen> {
    SCREENS.iter().find(|screen| screen.id == id)
}
