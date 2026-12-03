//! Scripted in-memory transport for tests.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

use crate::HidppError;
use crate::transport::{FrameRead, FrameWrite};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Collection {
    Long,
    Short,
}

type Frames = Vec<(Collection, Vec<u8>)>;
type Inbox = UnboundedSender<Result<Vec<u8>, HidppError>>;

struct Script {
    exchanges: VecDeque<(Vec<u8>, Frames)>,
    writes: Vec<Vec<u8>>,
    long: Inbox,
    short: Inbox,
}

impl Script {
    fn deliver(&self, collection: Collection, frame: Result<Vec<u8>, HidppError>) {
        let inbox = match collection {
            Collection::Long => &self.long,
            Collection::Short => &self.short,
        };
        let _ = inbox.send(frame);
    }
}

pub struct FakeRead(UnboundedReceiver<Result<Vec<u8>, HidppError>>);
pub struct FakeWrite(Arc<Mutex<Script>>);
#[derive(Clone)]
pub struct FakeControl(Arc<Mutex<Script>>);

/// Each write that starts with the next exchange's prefix gets that exchange's frames back;
/// any other write gets nothing.
pub fn scripted(exchanges: Vec<(Vec<u8>, Frames)>) -> (FakeRead, FakeRead, FakeWrite, FakeControl) {
    let (long, long_rx) = unbounded_channel();
    let (short, short_rx) = unbounded_channel();
    let script = Arc::new(Mutex::new(Script {
        exchanges: exchanges.into(),
        writes: Vec::new(),
        long,
        short,
    }));
    (
        FakeRead(long_rx),
        FakeRead(short_rx),
        FakeWrite(script.clone()),
        FakeControl(script),
    )
}

impl FrameRead for FakeRead {
    async fn read(&mut self, buf: &mut [u8]) -> Result<usize, HidppError> {
        let frame = self
            .0
            .recv()
            .await
            .unwrap_or(Err(HidppError::Disconnected))?;
        buf[..frame.len()].copy_from_slice(&frame);
        Ok(frame.len())
    }
}

impl FrameWrite for FakeWrite {
    async fn write(&mut self, frame: &[u8]) -> Result<(), HidppError> {
        let mut s = self.0.lock().unwrap();
        s.writes.push(frame.to_vec());
        if s.exchanges
            .front()
            .is_some_and(|(prefix, _)| frame.starts_with(prefix))
        {
            let (_, frames) = s.exchanges.pop_front().unwrap();
            for (collection, f) in frames {
                s.deliver(collection, Ok(f));
            }
        }
        Ok(())
    }
}

impl FakeControl {
    /// An unsolicited frame, as if the device sent it.
    pub fn push(&self, collection: Collection, frame: Vec<u8>) {
        self.0.lock().unwrap().deliver(collection, Ok(frame));
    }

    pub fn unplug(&self) {
        let s = self.0.lock().unwrap();
        s.deliver(Collection::Long, Err(HidppError::Disconnected));
        s.deliver(Collection::Short, Err(HidppError::Disconnected));
    }

    /// True once both FakeReads are gone (the connection closed its handles).
    pub fn readers_dropped(&self) -> bool {
        let s = self.0.lock().unwrap();
        s.long.is_closed() && s.short.is_closed()
    }

    pub fn writes(&self) -> Vec<Vec<u8>> {
        self.0.lock().unwrap().writes.clone()
    }
}
