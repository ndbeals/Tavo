//! Profile logic that needs no device or IPC.

// Nothing calls this until the daemon's profile manager (a later task) does.
#![allow(dead_code, unused_imports)]

mod choose;

pub use choose::*;

#[cfg(test)]
mod choose_tests;
