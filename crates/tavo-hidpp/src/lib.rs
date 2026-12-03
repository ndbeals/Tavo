//! HID++ 2.0: pure frame building and decoding, plus the async transport and connection.

pub mod battery_curve;
pub mod connection;
pub mod decode;
pub mod error;
#[cfg(any(test, feature = "fake"))]
pub mod fake;
pub mod feature_ids;
pub mod frame;
pub mod transport;

pub use connection::Connection;
pub use error::HidppError;
