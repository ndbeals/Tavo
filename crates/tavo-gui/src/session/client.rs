//! The window's end of a connection: sending requests and matching replies to them.

use std::collections::HashMap;

use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};
use tokio::sync::oneshot;

use crate::protocol::{Envelope, Inbound, Reply, Request, RequestError};

/// What a request that never got a reply fails with.
const LOST: &str = concat!(
    "Lost connection to the ",
    tavo_core::product_name!(),
    " daemon"
);

/// The channel ends the session owns; the other ends belong to the fake daemon or the IPC
/// connector.
pub struct Connection {
    pub outbound: UnboundedSender<Envelope>,
    pub inbound: UnboundedReceiver<Inbound>,
}

impl Connection {
    /// Connected to nothing: the session stays Connecting and every request fails.
    #[cfg(test)]
    pub fn none() -> Connection {
        let (outbound, _) = tokio::sync::mpsc::unbounded_channel();
        let (replies, inbound) = tokio::sync::mpsc::unbounded_channel();
        // Left open for good: a closed channel reads as the daemon stopping.
        std::mem::forget(replies);
        Connection { outbound, inbound }
    }
}

type Waiter = oneshot::Sender<Result<Reply, RequestError>>;

pub(super) struct Client {
    outbound: UnboundedSender<Envelope>,
    next_id: u64,
    /// `None` once the connection has closed: nothing more gets a reply. The flag marks a call
    /// whose failure the session tells.
    pending: Option<HashMap<u64, (Waiter, bool)>>,
}

impl Client {
    pub(super) fn new(outbound: UnboundedSender<Envelope>) -> Client {
        Client {
            outbound,
            next_id: 0,
            pending: Some(HashMap::new()),
        }
    }

    /// Sends `request` now (dropping the future doesn't take it back) and resolves with its reply.
    pub(super) fn call(
        &mut self,
        request: Request,
        told: bool,
    ) -> impl Future<Output = Result<Reply, RequestError>> + 'static {
        self.next_id += 1;
        let id = self.next_id;
        let (waiter, reply) = oneshot::channel();
        // A waiter that isn't stored is dropped here, which resolves the call as lost.
        if let Some(pending) = &mut self.pending
            && self.outbound.send(Envelope { id, request }).is_ok()
        {
            pending.insert(id, (waiter, told));
        }
        async move {
            reply.await.unwrap_or_else(|_| {
                Err(RequestError {
                    message: LOST.into(),
                    code: None,
                })
            })
        }
    }

    pub(super) fn resolve(&mut self, id: u64, result: Result<Reply, RequestError>) {
        if let Some((waiter, _)) = self.pending.as_mut().and_then(|p| p.remove(&id)) {
            // Fails only if nobody waits for it any more.
            let _ = waiter.send(result);
        }
    }

    /// Whether a call the session tells the failure of still waits.
    pub(super) fn waiting(&self) -> bool {
        (self.pending.iter().flat_map(|p| p.values())).any(|(_, told)| *told)
    }

    /// Fails every call waiting for a reply, and every later one.
    pub(super) fn close(&mut self) {
        self.pending = None;
    }
}
