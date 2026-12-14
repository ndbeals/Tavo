//! A shared HID++ connection: requests matched to replies, everything else broadcast.

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex as SyncMutex};
use std::time::Duration;

use tokio::sync::{Mutex, broadcast, mpsc, oneshot};
use tokio::task::AbortHandle;

use crate::HidppError;
use crate::frame::{self, Notification, Reply};
use crate::transport::{FrameRead, FrameWrite};

const REPLY_TIMEOUT: Duration = Duration::from_secs(2);

type ReplyTx = oneshot::Sender<Result<[u8; 16], HidppError>>;

#[derive(Default)]
struct Pending {
    /// The request in flight per device index, with where its reply goes.
    waiters: HashMap<u8, ([u8; 20], ReplyTx)>,
    closed: bool,
}

/// `FrameWrite` uses `impl Future`, so it can't be a trait object; this boxes its future.
trait DynWrite: Send {
    fn write_boxed<'a>(
        &'a mut self,
        frame: &'a [u8],
    ) -> Pin<Box<dyn Future<Output = Result<(), HidppError>> + Send + 'a>>;
}

impl<W: FrameWrite> DynWrite for W {
    fn write_boxed<'a>(
        &'a mut self,
        frame: &'a [u8],
    ) -> Pin<Box<dyn Future<Output = Result<(), HidppError>> + Send + 'a>> {
        Box::pin(self.write(frame))
    }
}

pub struct Connection {
    writer: Mutex<Box<dyn DynWrite>>,
    turns: [Mutex<()>; 256],
    pending: Arc<SyncMutex<Pending>>,
    notes: broadcast::Sender<Notification>,
    links: broadcast::Sender<(u8, bool)>,
    /// Reader and dispatcher tasks, aborted on drop so the HID handles close.
    tasks: Vec<AbortHandle>,
}

impl Drop for Connection {
    fn drop(&mut self) {
        self.tasks.iter().for_each(AbortHandle::abort);
    }
}

impl Connection {
    /// Must be called inside a tokio runtime.
    pub fn spawn(
        long: impl FrameRead,
        short: impl FrameRead,
        write: impl FrameWrite,
    ) -> Connection {
        let (frames_tx, frames) = mpsc::channel(64);
        let mut tasks = vec![
            spawn_reader(long, frames_tx.clone()),
            spawn_reader(short, frames_tx),
        ];
        let pending = Arc::new(SyncMutex::new(Pending::default()));
        let notes = broadcast::channel(256).0;
        let links = broadcast::channel(16).0;
        let dispatcher = dispatch(
            frames,
            tasks.clone(),
            pending.clone(),
            notes.clone(),
            links.clone(),
        );
        tasks.push(tokio::spawn(dispatcher).abort_handle());
        Connection {
            writer: Mutex::new(Box::new(write)),
            turns: std::array::from_fn(|_| Mutex::new(())),
            pending,
            notes,
            links,
            tasks,
        }
    }

    /// Sends one request and waits up to 2 s for its reply payload. Crate-only: callers outside go
    /// through `Device`, whose gates refuse firmware-update features and flash writes.
    pub(crate) async fn request(
        &self,
        device: u8,
        feature_index: u8,
        function: u8,
        params: &[u8],
    ) -> Result<[u8; 16], HidppError> {
        let _turn = self.turns[device as usize].lock().await;
        let req = frame::request(device, feature_index, function, params);
        let (tx, rx) = oneshot::channel();
        {
            let mut p = self.pending.lock().unwrap();
            if p.closed {
                return Err(HidppError::Disconnected);
            }
            p.waiters.insert(device, (req, tx));
        }
        let exchange = async {
            self.writer.lock().await.write_boxed(&req).await?;
            rx.await.unwrap_or(Err(HidppError::Disconnected))
        };
        let result = tokio::time::timeout(REPLY_TIMEOUT, exchange)
            .await
            .unwrap_or(Err(HidppError::Timeout));
        // Still there after a timeout or write error; we hold the turn, so it's ours.
        self.pending.lock().unwrap().waiters.remove(&device);
        result
    }

    pub fn notifications(&self) -> broadcast::Receiver<Notification> {
        self.notes.subscribe()
    }

    /// The receiver's device-connection reports: (device index, link up).
    pub fn link_changes(&self) -> broadcast::Receiver<(u8, bool)> {
        self.links.subscribe()
    }
}

fn spawn_reader(
    mut reader: impl FrameRead,
    frames: mpsc::Sender<Result<Vec<u8>, HidppError>>,
) -> AbortHandle {
    tokio::spawn(async move {
        let mut buf = [0u8; 64];
        loop {
            let frame = reader.read(&mut buf).await.map(|n| buf[..n].to_vec());
            let failed = frame.is_err();
            if frames.send(frame).await.is_err() || failed {
                break;
            }
        }
    })
    .abort_handle()
}

async fn dispatch(
    mut frames: mpsc::Receiver<Result<Vec<u8>, HidppError>>,
    readers: Vec<AbortHandle>,
    pending: Arc<SyncMutex<Pending>>,
    notes: broadcast::Sender<Notification>,
    links: broadcast::Sender<(u8, bool)>,
) {
    while let Some(Ok(f)) = frames.recv().await {
        if let Some(n) = frame::as_notification(&f) {
            let _ = notes.send(n);
        }
        // Every device-connection report, seen or not: why the daemon sometimes never gets a link-up is unknown.
        if f.get(2) == Some(&0x41) {
            tracing::info!(
                "receiver connection report {:02x?}, link up: {:?}",
                f,
                frame::as_link_change(&f).map(|l| l.1)
            );
        }
        if let Some(l) = frame::as_link_change(&f) {
            let _ = links.send(l);
        }
        let mut p = pending.lock().unwrap();
        let Some(device) = f.get(1).copied() else {
            continue;
        };
        let Some(reply) = p
            .waiters
            .get(&device)
            .and_then(|(req, _)| frame::match_reply(req, &f))
        else {
            continue;
        };
        let (_, tx) = p.waiters.remove(&device).unwrap();
        let _ = tx.send(match reply {
            Reply::Ok(payload) => Ok(payload),
            Reply::Error(code) => Err(HidppError::Protocol(code)),
            Reply::Offline(_) => Err(HidppError::DeviceOffline),
        });
    }
    // One reader failed; stop the other so its handle closes too.
    readers.iter().for_each(AbortHandle::abort);
    let mut p = pending.lock().unwrap();
    p.closed = true;
    for (_, (_, tx)) in p.waiters.drain() {
        let _ = tx.send(Err(HidppError::Disconnected));
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use tokio::time::{Instant, sleep};

    use super::*;
    use crate::fake::{Collection, scripted};

    fn long(head: &[u8]) -> Vec<u8> {
        let mut f = vec![0u8; 20];
        f[..head.len()].copy_from_slice(head);
        f
    }

    const PING: [u8; 4] = [0x11, 0x01, 0x00, 0x1B];

    #[tokio::test]
    async fn request_gets_reply() {
        let (l, s, w, ctl) = scripted(vec![(
            PING.to_vec(),
            vec![(
                Collection::Long,
                long(&[0x11, 0x01, 0x00, 0x1B, 0x04, 0x02]),
            )],
        )]);
        let conn = Connection::spawn(l, s, w);
        let payload = conn.request(1, 0, 1, &[0, 0, 0x5A]).await.unwrap();
        assert_eq!(payload[..2], [4, 2]);
        assert_eq!(
            ctl.writes(),
            vec![frame::request(1, 0, 1, &[0, 0, 0x5A]).to_vec()]
        );
    }

    #[tokio::test]
    async fn notification_between_request_and_reply_is_broadcast() {
        let spy = long(&[0x11, 0x01, 0x0A, 0x00, 0x00, 0x40]);
        let reply = long(&[0x11, 0x01, 0x00, 0x1B, 0x04, 0x02]);
        let (l, s, w, _ctl) = scripted(vec![(
            PING.to_vec(),
            vec![(Collection::Long, spy), (Collection::Long, reply)],
        )]);
        let conn = Connection::spawn(l, s, w);
        let mut notes = conn.notifications();
        let payload = conn.request(1, 0, 1, &[0, 0, 0x5A]).await.unwrap();
        assert_eq!(payload[..2], [4, 2]);
        let n = notes.recv().await.unwrap();
        assert_eq!(
            (n.device, n.feature_index, n.event, n.payload[1]),
            (1, 0x0A, 0, 0x40)
        );
    }

    #[tokio::test(start_paused = true)]
    async fn offline_error_on_short_collection() {
        let offline = vec![0x10, 0x01, 0x8F, 0x00, 0x1B, 0x09, 0];
        let (l, s, w, _ctl) = scripted(vec![(PING.to_vec(), vec![(Collection::Short, offline)])]);
        let conn = Connection::spawn(l, s, w);
        let start = Instant::now();
        assert_eq!(
            conn.request(1, 0, 1, &[0, 0, 0x5A]).await,
            Err(HidppError::DeviceOffline)
        );
        assert!(start.elapsed() < REPLY_TIMEOUT);
    }

    #[tokio::test(start_paused = true)]
    async fn no_reply_times_out() {
        let (l, s, w, _ctl) = scripted(vec![]);
        let conn = Connection::spawn(l, s, w);
        let start = Instant::now();
        assert_eq!(
            conn.request(1, 0, 1, &[0, 0, 0x5A]).await,
            Err(HidppError::Timeout)
        );
        assert!(start.elapsed() >= REPLY_TIMEOUT);
    }

    #[tokio::test(start_paused = true)]
    async fn unplug_fails_pending() {
        let (l, s, w, ctl) = scripted(vec![]);
        let conn = Connection::spawn(l, s, w);
        let start = Instant::now();
        let (res, ()) = tokio::join!(conn.request(1, 0, 1, &[0, 0, 0x5A]), async {
            sleep(Duration::from_millis(10)).await;
            ctl.unplug();
        });
        assert_eq!(res, Err(HidppError::Disconnected));
        assert!(start.elapsed() < REPLY_TIMEOUT);
        // later requests fail at once too
        assert_eq!(
            conn.request(1, 0, 1, &[]).await,
            Err(HidppError::Disconnected)
        );
    }

    #[tokio::test(start_paused = true)]
    async fn drop_closes_readers() {
        let (l, s, w, ctl) = scripted(vec![]);
        drop(Connection::spawn(l, s, w));
        sleep(Duration::from_millis(1)).await;
        assert!(ctl.readers_dropped());
    }
}
