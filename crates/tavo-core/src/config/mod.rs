//! Profile and app settings types, as stored in config files and sent over IPC.

mod edit;
mod ids;
mod profile;

pub use edit::*;
pub use ids::*;
pub use profile::*;

#[cfg(test)]
mod tests;
