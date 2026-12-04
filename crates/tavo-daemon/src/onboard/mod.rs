//! On-board memory: profiles compiled to the mouse's flash sectors.

mod compile;

pub use compile::*;

#[cfg(test)]
mod compile_tests;
