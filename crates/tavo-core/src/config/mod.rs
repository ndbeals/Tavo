//! Profile and app settings types, as stored in config files and sent over IPC.

mod edit;
mod ids;
mod profile;
mod resolve;

pub use edit::*;
pub use ids::*;
pub use profile::*;
pub use resolve::*;

#[cfg(test)]
mod resolve_tests;
#[cfg(test)]
mod tests;
