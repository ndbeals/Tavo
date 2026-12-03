//! Needs the real receiver, with G HUB quit. Never run in CI:
//! `mise exec -- cargo nextest run -p tavo-hidpp async_hid_opens_receiver --run-ignored only`

use std::time::Duration;

use async_hid::HidBackend;
use tavo_hidpp::frame::{Reply, match_reply, request};
use tavo_hidpp::transport::{FrameRead, FrameWrite, open_receiver};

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
