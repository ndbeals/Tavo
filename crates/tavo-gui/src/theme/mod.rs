//! The window's colours: one [`Palette`], from the built-in theme or a theme file.

// Re-exports nothing imports yet: the session (Task 24) does. Remove this once it has.
#![allow(unused_imports)]

mod controller;
mod files;
mod palette;
mod resolve;

#[cfg(test)]
pub use controller::add_for_test;
#[cfg(test)]
use controller::builtin;
pub use controller::{init, problems, select, themes, watch};
pub use files::{FileError, FileTheme, scan};
pub use palette::{ActivePalette, Palette};
pub use resolve::{KeyProblem, resolve};
