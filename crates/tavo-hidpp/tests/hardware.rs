//! Need the real receiver, with G HUB quit. Never run in CI. Read-only: no flash writes.
//! `mise exec -- cargo nextest run -p tavo-hidpp --run-ignored only`

use std::sync::Arc;
use std::time::Duration;

use async_hid::HidBackend;
use tavo_core::{DeviceId, Link, Mode};
use tavo_hidpp::frame::{Reply, match_reply, request};
use tavo_hidpp::transport::{FrameRead, FrameWrite, open_receiver};
use tavo_hidpp::{Connection, Device};

const RECEIVER: u16 = 0xC539;

async fn open_g502() -> Device {
    let (long, short, write) = open_receiver(&HidBackend::default(), 0x046D, RECEIVER)
        .await
        .unwrap();
    Device::open(Arc::new(Connection::spawn(long, short, write)), 1)
        .await
        .unwrap()
}

#[tokio::test]
#[ignore = "talks to the real G502 LIGHTSPEED receiver"]
async fn async_hid_opens_receiver() {
    let (mut long, _short, mut write) = open_receiver(&HidBackend::default(), 0x046D, 0xC539)
        .await
        .unwrap();
    // IRoot (index 0) function 1: protocol version, echoing the ping byte.
    let req = request(1, 0, 1, &[0, 0, 0x5A]);
    write.write(&req).await.unwrap();
    let payload = tokio::time::timeout(Duration::from_secs(2), async {
        let mut buf = [0u8; 64];
        loop {
            let n = long.read(&mut buf).await.unwrap();
            if let Some(reply) = match_reply(&req, &buf[..n]) {
                return reply;
            }
        }
    })
    .await
    .expect("no reply within 2 s");
    match payload {
        Reply::Ok(p) => assert_eq!(p[2], 0x5A),
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
#[ignore = "talks to the real G502 LIGHTSPEED receiver"]
async fn device_opens_with_capabilities() {
    let dev = open_g502().await;
    let info = dev.info(
        DeviceId::new(0x046D, RECEIVER, 1),
        Link::Receiver {
            pid: RECEIVER,
            index: 1,
        },
    );
    // the DPI list was never captured: this prints the real one
    eprintln!("{info:#?}");
    let c = info.capabilities;
    assert_eq!(c.report_rates_hz, [1000, 500, 250, 125]);
    assert_eq!(c.lighting.len(), 2);
    assert_eq!(c.buttons, Some(11));
    assert!(c.onboard_profiles && c.battery && c.dpi.is_some());
}

#[tokio::test]
#[ignore = "talks to the real G502 LIGHTSPEED receiver"]
async fn battery_reads() {
    let b = open_g502().await.battery().await.unwrap();
    eprintln!("{b:?}");
    assert!((3000..=4500).contains(&b.millivolts));
}

#[tokio::test]
#[ignore = "talks to the real G502 LIGHTSPEED receiver"]
async fn onboard_profile_crc_ok() {
    let dev = open_g502().await;
    let slots = dev.profile_directory().await.unwrap();
    let enabled = slots
        .iter()
        .find(|s| s.enabled)
        .expect("an enabled profile");
    let p = dev.onboard_profile(enabled.sector).await.unwrap();
    eprintln!("{p:#?}");
    assert!(p.crc_ok);
}

/// Open question from the design: does memoryRead work in host mode? Prints the answer for docs/protocol.md.
#[tokio::test]
#[ignore = "talks to the real G502 LIGHTSPEED receiver"]
async fn read_sector_in_host_mode() {
    let dev = open_g502().await;
    dev.set_mode(Mode::Host).await.unwrap();
    let read = dev.read_sector(0).await;
    dev.set_mode(Mode::Onboard).await.unwrap();
    eprintln!("host-mode memoryRead of sector 0: {read:02x?}");
    assert_eq!(dev.mode().await, Ok(Mode::Onboard));
    read.unwrap();
}
