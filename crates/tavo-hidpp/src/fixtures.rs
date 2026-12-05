//! The G502 LIGHTSPEED as the fake transport plays it: the feature table from docs/g502-features.md and
//! replies seen on the real mouse (captures 002/003/005 and the probe). Device index 1 on the receiver.

use std::sync::Arc;

use crate::decode::sector_with_crc;
use crate::fake::{Collection, FakeControl, FakeRead, FakeWrite, scripted};
use crate::{Connection, Device, frame};

/// A request prefix and the frames the fake answers it with.
pub type Exchange = (Vec<u8>, Vec<(Collection, Vec<u8>)>);

/// Receiver slot the fixture mouse answers on.
pub const DEVICE: u8 = 1;

/// (feature ID, type flags, version) for feature indexes 0x01..=0x1D.
const FEATURES: [(u16, u8, u8); 29] = [
    (0x0001, 0x00, 1),
    (0x0003, 0x00, 2),
    (0x0005, 0x00, 0),
    (0x1D4B, 0x00, 0),
    (0x0020, 0x00, 0),
    (0x1001, 0x00, 2),
    (0x8070, 0x00, 4),
    (0x1300, 0x00, 0),
    (0x8100, 0x00, 0),
    (0x8110, 0x00, 0),
    (0x8060, 0x00, 0),
    (0x2201, 0x00, 1),
    (0x1802, 0x60, 0),
    (0x1803, 0x60, 0),
    (0x1805, 0x60, 0),
    (0x1806, 0x60, 4),
    (0x1811, 0x60, 0),
    (0x1830, 0x60, 0),
    (0x1890, 0x60, 4),
    (0x1891, 0x60, 4),
    (0x18A1, 0x60, 0),
    (0x1801, 0x60, 0),
    (0x18B1, 0x60, 0),
    (0x1DF3, 0x60, 0),
    (0x1E00, 0x40, 0),
    (0x1EB0, 0x60, 0),
    (0x1863, 0x60, 0),
    (0x1E22, 0x60, 0),
    (0x2121, 0x00, 0),
];

/// Made up: the real mouse's name was never read.
const NAME: &str = "G502 LIGHTSPEED";

/// getZoneEffectInfo bytes 2..8 per effect index, `[id u16][caps u16][period u16]`, the same for both zones.
const EFFECTS: [&str; 4] = [
    "000000000000",
    "000100000000",
    "0003c00503e8",
    "000ac105003c",
];

/// Sector 1 as G HUB wrote it in captures/003-onboard-profile-save.pcapng.
pub const SECTOR1: &str = "0204009001b0046009280a540bffffffff00ffffffffffffffffffffffffffff80010001800100028001000480010008800100108002006b900500008002006b000600009002000090010000ffffffffffffffffffffffffffffffffffffffff80010001800100028001000480010008800100108002006b900500008002006b000600029000000090000000ffffffffffffffffffffffffffffffffffffffff500052004f00460049004c0045005f004e0041004d0045005f00440045004600410055004c00540000000000000000000300000000001f400a00000300000000003e80280000ffffffffffffffffffffffffffffffffffffffffffff002ed0";

pub const SECTOR_SIZE: usize = 255;

pub fn hex(s: &str) -> Vec<u8> {
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
        .collect()
}

/// Answers the next request starting with these params with `payload`.
pub fn reply(index: u8, function: u8, params: &[u8], payload: &[u8]) -> Exchange {
    let req = frame::request(DEVICE, index, function, params);
    let mut r = req;
    r[4..].fill(0);
    r[4..4 + payload.len()].copy_from_slice(payload);
    (
        req[..4 + params.len()].to_vec(),
        vec![(Collection::Long, r.to_vec())],
    )
}

/// The enumeration `Device::open` does, in its order.
pub fn g502() -> (FakeRead, FakeRead, FakeWrite, FakeControl) {
    g502_then(vec![])
}

/// `g502()` followed by `more`.
pub fn g502_then(more: Vec<Exchange>) -> (FakeRead, FakeRead, FakeWrite, FakeControl) {
    g502_as(MOUSE, more)
}

/// DEVICE_NAME getDeviceType values.
pub const MOUSE: u8 = 3;
pub const KEYBOARD: u8 = 0;

/// `g502_then`, with the device reporting `kind` as its type.
pub fn g502_as(kind: u8, more: Vec<Exchange>) -> (FakeRead, FakeRead, FakeWrite, FakeControl) {
    scripted(g502_script(kind, more))
}

/// The exchanges of `g502_as`.
pub fn g502_script(kind: u8, more: Vec<Exchange>) -> Vec<Exchange> {
    let mut s = vec![
        reply(0, 1, &[0, 0, 0x5A], &[4, 2, 0x5A]),
        reply(0, 0, &[0x00, 0x01], &[0x01, 0x00, 0x01]),
        reply(0x01, 0, &[], &[FEATURES.len() as u8]),
    ];
    for (i, (id, flags, version)) in FEATURES.iter().enumerate() {
        let [hi, lo] = id.to_be_bytes();
        s.push(reply(0x01, 1, &[i as u8 + 1], &[hi, lo, *flags, *version]));
    }
    s.push(reply(0x03, 0, &[], &[NAME.len() as u8]));
    s.push(reply(0x03, 1, &[0], NAME.as_bytes()));
    s.push(reply(0x03, 2, &[], &[kind]));
    // `Device::open` reads no capabilities of anything but a pointing device
    if !(3..=5).contains(&kind) {
        return s;
    }
    // getSensorDpiList was never captured: a made-up list (100, step 50, up to 25600) in libratbag's format
    s.push(reply(0x0C, 1, &[0], &hex("000064e0326400")));
    s.push(reply(0x0B, 0, &[], &[0x8B]));
    s.push(reply(0x07, 0, &[], &hex("0200030004")));
    for zone in 0..2u8 {
        s.push(reply(0x07, 1, &[zone], &[zone, 0, zone + 1, 4]));
        for (i, e) in EFFECTS.iter().enumerate() {
            s.push(reply(
                0x07,
                2,
                &[zone, i as u8],
                &[&[zone, i as u8][..], &hex(e)].concat(),
            ));
        }
    }
    s.push(reply(0x0A, 0, &[], &[0x0B]));
    s.extend(more);
    s
}

/// The fixture mouse opened on a fresh connection, with `more` scripted after the enumeration.
pub async fn open_g502(more: Vec<Exchange>) -> (Device, FakeControl) {
    let (l, s, w, ctl) = g502_then(more);
    let dev = Device::open(Arc::new(Connection::spawn(l, s, w)), DEVICE)
        .await
        .unwrap();
    (dev, ctl)
}

/// ONBOARD_PROFILES getProfilesDescr: sector size big-endian at bytes 7..9, 11 buttons at byte 5
/// (made up: the spy's count, as the real byte was never read); the other bytes are unknown.
pub fn profiles_descr() -> Exchange {
    reply(0x09, 0, &[], &[0, 0, 0, 0, 0, 11, 0, 0x00, 0xFF])
}

/// `profiles_descr` with 16 sectors (byte 6; made up, as the real count was never read).
pub fn profiles_descr16() -> Exchange {
    reply(0x09, 0, &[], &[0, 0, 0, 0, 0, 11, 16, 0x00, 0xFF])
}

/// Sector 0: profiles in sectors 1-5, only sector 1 enabled.
pub fn directory() -> Vec<u8> {
    sector_with_crc(
        &hex("000101ff000200ff000300ff000400ff000500ff"),
        SECTOR_SIZE,
    )
}

/// The memoryReads of one sector, offsets as `Device::read_sector` sends them.
pub fn sector_reads(sector: u16, data: &[u8]) -> Vec<Exchange> {
    let [s0, s1] = sector.to_be_bytes();
    let size = data.len() as u16;
    (0..size)
        .step_by(16)
        .map(|o| {
            let o = o.min(size - 16);
            let [o0, o1] = o.to_be_bytes();
            reply(0x09, 5, &[s0, s1, o0, o1], &data[o as usize..][..16])
        })
        .collect()
}

/// Acks for one sector write: memoryAddrWrite, 16 memoryWrites, memoryWriteEnd.
pub fn sector_write_acks() -> Vec<Exchange> {
    let mut acks = vec![reply(0x09, 6, &[], &[])];
    acks.extend((0..16).map(|_| reply(0x09, 7, &[], &[])));
    acks.push(reply(0x09, 8, &[], &[]));
    acks
}
