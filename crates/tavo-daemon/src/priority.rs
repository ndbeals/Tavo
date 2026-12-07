//! Keeps the daemon quick when the system is busy (a game, a build). Windows only for now.
// shortcut: no-ops off Windows; add Linux (nice, SCHED_FIFO via rtkit) and macOS (QoS classes) here.

#[cfg(windows)]
#[path = "priority_win.rs"]
mod imp;
#[cfg(not(windows))]
mod imp {
    pub fn raise_process() {}
    pub fn make_thread_urgent(_name: &str) {}
}

pub use imp::{make_thread_urgent, raise_process};
