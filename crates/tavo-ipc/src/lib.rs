//! Daemon <-> client contract: wire types and the JSON-RPC API trait.

mod api;
#[cfg(windows)]
pub mod autostart;
mod instance;
pub mod lifecycle;
pub mod lock;
mod schema;
#[cfg(test)]
pub(crate) mod test_util;
pub mod transport;
mod types;
#[cfg(windows)]
mod win32;

pub use api::{TavoApiClient, TavoApiServer};
#[cfg(windows)]
pub use instance::user_sid;
pub use instance::{
    CONFIG_DIR_ENV, ConfigDir, ConfigDirError, INSTANCE_ENV, Instance, InvalidInstance, Paths,
    config_dir, endpoint_name,
};
pub use schema::{json_schema_bundle, method_names, openrpc_document};
pub use transport::{Client, ConnectError, Peer, connect};
pub use types::*;
#[cfg(windows)]
pub use win32::is_elevated;
