//! The tray's one connection to the daemon. It ends when the daemon goes away, for any reason.

use std::future::Future;
use std::time::Duration;

pub use tavo_ipc::lifecycle::STOP_TIMEOUT;
use tavo_ipc::{Client, Instance, TavoApiClient, connect};
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::time::Instant;
use tracing::{info, warn};

/// What the icon asks of the connection.
pub enum Request {
    Quit,
}

/// How long the tray keeps trying to reach a daemon that has just started it.
pub const CONNECT_RETRY: Duration = Duration::from_secs(5);

/// Connects to the instance's daemon, retrying every 250 ms for up to `limit`.
pub async fn connect_with_retry(instance: &Instance, limit: Duration) -> Option<Client> {
    let deadline = Instant::now() + limit;
    loop {
        match connect(instance).await {
            Ok(client) => return Some(client),
            Err(e) if Instant::now() >= deadline => {
                warn!(error = %e, "could not connect to tavod");
                return None;
            }
            Err(_) => tokio::time::sleep(Duration::from_millis(250)).await,
        }
    }
}

/// Asks the daemon to stop and waits for its connection to end, all within `limit`: Quit always
/// closes the tray, even if the daemon hangs.
pub async fn quit(
    shutdown: impl Future<Output = ()>,
    disconnected: impl Future<Output = ()>,
    limit: Duration,
) {
    let stop = async {
        shutdown.await;
        disconnected.await;
    };
    if tokio::time::timeout(limit, stop).await.is_err() {
        warn!("tavod didn't stop within {limit:?}; closing the tray anyway");
    }
}

/// Holds the connection until the daemon goes away or Quit is chosen.
pub async fn run(client: Client, mut requests: UnboundedReceiver<Request>) {
    tokio::select! {
        reason = client.on_disconnect() => info!(%reason, "tavod went away"),
        Some(Request::Quit) = requests.recv() => {
            info!("Quit chosen; stopping tavod");
            let shutdown = async {
                if let Err(e) = client.daemon_shutdown().await {
                    warn!(error = %e, "daemon.shutdown failed");
                }
            };
            let disconnected = async {
                client.on_disconnect().await;
            };
            quit(shutdown, disconnected, STOP_TIMEOUT).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::future::pending;
    use std::time::Duration;

    #[tokio::test(start_paused = true)]
    async fn quit_is_bounded() {
        let start = tokio::time::Instant::now();
        quit(pending(), pending(), STOP_TIMEOUT).await;
        assert!(start.elapsed() <= STOP_TIMEOUT + Duration::from_millis(10));
    }

    #[tokio::test(start_paused = true)]
    async fn quit_waits_for_disconnect() {
        let start = tokio::time::Instant::now();
        let disconnected = tokio::time::sleep(Duration::from_secs(1));
        quit(async {}, disconnected, STOP_TIMEOUT).await;
        let took = start.elapsed();
        assert!(took >= Duration::from_secs(1), "{took:?}");
        assert!(took < Duration::from_secs(2), "{took:?}");
    }
}
