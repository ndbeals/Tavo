//! Types shared by the daemon, CLI and GUI.

pub mod config;

/// The product's name as people read it. A `const` can't build a string from `PRODUCT_NAME`, so `product_name!()`
/// is the same text for `concat!`.
#[macro_export]
macro_rules! product_name {
    () => {
        "Tavo"
    };
}
pub const PRODUCT_NAME: &str = product_name!();
mod device;
mod onboard;
mod settings;

pub use device::*;
pub use onboard::*;
pub use settings::*;

#[cfg(test)]
mod tests;
