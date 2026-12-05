//! The window's colours: one [`Palette`], from the built-in theme or a theme file.

// Re-exports nothing imports yet: the problems popover (Task 19) and the session (Task 24) do.
// Remove this once they have.
#![allow(unused_imports)]

mod controller;
mod files;
mod palette;
mod resolve;

#[cfg(test)]
pub use controller::add_for_test;
#[cfg(test)]
use controller::builtin;
pub use controller::{init, select, themes, watch};
pub use files::{FileError, FileTheme, scan};
pub use palette::{ActivePalette, Palette};
pub use resolve::{KeyProblem, resolve};
