//! Types shared by the daemon, CLI and GUI.

pub mod config;
mod device;
mod onboard;
mod settings;

pub use device::*;
pub use onboard::*;
pub use settings::*;

#[cfg(test)]
mod tests;
