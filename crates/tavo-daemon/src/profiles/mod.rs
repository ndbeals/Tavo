//! Which profile is active and what it writes to each mouse.

// Nothing starts the engine until Task 7 wires it into main and the RPC server.
#![allow(dead_code)]

mod apply;
mod choose;
mod engine;

pub use apply::*;
pub use choose::*;
#[allow(unused_imports)] // Task 7 starts the engine
pub use engine::*;

#[cfg(test)]
mod apply_tests;
#[cfg(test)]
mod choose_tests;
#[cfg(test)]
mod engine_tests;
