//! Which profile is active, what it writes to each mouse, and what's wrong with the profiles.

mod apply;
mod choose;
mod engine;
mod problems;
mod routes;

pub use apply::*;
pub use choose::*;
pub use engine::*;
pub use problems::*;
pub use routes::*;

#[cfg(test)]
mod apply_tests;
#[cfg(test)]
mod choose_tests;
#[cfg(test)]
mod engine_tests;
#[cfg(test)]
mod routes_tests;
