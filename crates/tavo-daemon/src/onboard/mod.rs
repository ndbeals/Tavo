//! On-board memory: profiles compiled to the mouse's flash sectors.

mod compile;
mod save;

pub use compile::*;
pub use save::*;

#[cfg(test)]
mod compile_tests;
