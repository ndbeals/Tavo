//! Profile and app settings types, as stored in config files and sent over IPC.

mod buttons;
mod edit;
mod ids;
mod keys;
mod profile;
mod resolve;

pub use buttons::*;
pub use edit::*;
pub use ids::*;
pub use keys::*;
pub use profile::*;
pub use resolve::*;

#[cfg(test)]
mod buttons_tests;
#[cfg(test)]
mod resolve_tests;
#[cfg(test)]
mod tests;
