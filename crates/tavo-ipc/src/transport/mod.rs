//! The local-socket transport: one compact JSON-RPC message per `\n`-terminated line over a
//! per-user, per-instance named pipe, served by a jsonrpsee [`RpcModule`](jsonrpsee::RpcModule).

mod client;
mod framing;
mod listener;
mod server;

pub use client::{CONNECT_TIMEOUT, Client, ConnectError, connect};
pub use framing::{MAX_MESSAGE_BYTES, line_codec};
#[cfg(test)]
pub(crate) use listener::socket_name;
pub use listener::{bind, bind_gui, connect_gui};
pub use server::{Peer, SUBSCRIPTION_BUFFER, serve};
