//! The config file format: reading, checking and patching TOML text in memory.
//!
//! Every public function that takes file text [normalises](normalize) it first, and spans are
//! byte offsets in the normalised text.

mod check;
mod diagnostic;
mod file_type;
mod files;
mod merge;
mod node;
mod patch;
mod shape;
mod types;
mod value;

pub use check::*;
pub use diagnostic::*;
pub use file_type::*;
pub use files::*;
pub use merge::*;
pub use node::*;
pub use shape::*;
pub use value::*;
