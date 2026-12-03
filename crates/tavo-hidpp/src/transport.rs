//! Frame I/O traits and their async-hid implementation.

use std::future::Future;

use async_hid::{AsyncHidRead, AsyncHidWrite, Device, DeviceReader, DeviceWriter, HidBackend};
use futures_lite::StreamExt;

use crate::HidppError;

pub trait FrameRead: Send + 'static {
    fn read(&mut self, buf: &mut [u8]) -> impl Future<Output = Result<usize, HidppError>> + Send;
}

pub trait FrameWrite: Send + 'static {
    fn write(&mut self, frame: &[u8]) -> impl Future<Output = Result<(), HidppError>> + Send;
}

impl FrameRead for DeviceReader {
    async fn read(&mut self, buf: &mut [u8]) -> Result<usize, HidppError> {
        Ok(self.read_input_report(buf).await?)
    }
}

impl FrameWrite for DeviceWriter {
    async fn write(&mut self, frame: &[u8]) -> Result<(), HidppError> {
        Ok(self.write_output_report(frame).await?)
    }
}

const VENDOR_USAGE_PAGE: u16 = 0xFF00;
const SHORT_USAGE: u16 = 0x0001;
const LONG_USAGE: u16 = 0x0002;

/// Opens the receiver's HID++ collections: (long reader, short reader, long writer).
pub async fn open_receiver(
    backend: &HidBackend,
    vid: u16,
    pid: u16,
) -> Result<(impl FrameRead, impl FrameRead, impl FrameWrite), HidppError> {
    let devices: Vec<Device> = backend.enumerate().await?.collect().await;
    let find = |usage| {
        devices
            .iter()
            .find(|d| d.matches(VENDOR_USAGE_PAGE, usage, vid, pid))
            .ok_or_else(|| {
                HidppError::Io(format!(
                    "no HID++ collection {usage:#06x} on {vid:04x}:{pid:04x}"
                ))
            })
    };
    let (long_read, write) = find(LONG_USAGE)?.open().await?;
    let short_read = find(SHORT_USAGE)?.open_readable().await?;
    Ok((long_read, short_read, write))
}
