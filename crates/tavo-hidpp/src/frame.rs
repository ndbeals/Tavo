//! HID++ frame layout, request building and reply matching.

pub const SHORT: u8 = 0x10;
pub const LONG: u8 = 0x11;
/// Not G HUB's, so our frames stand out in captures.
pub const SW_ID: u8 = 0x0B;

pub fn request(device: u8, feature_index: u8, function: u8, params: &[u8]) -> [u8; 20] {
    // a function over 15 would wrap into another function's bits (16 → 0, 0x16 → 6)
    debug_assert!(params.len() <= 16 && function <= 15);
    let mut f = [0u8; 20];
    f[..4].copy_from_slice(&[LONG, device, feature_index, (function << 4) | SW_ID]);
    f[4..4 + params.len()].copy_from_slice(params);
    f
}

#[derive(Debug, Clone, PartialEq)]
pub enum Reply {
    Ok([u8; 16]),
    /// HID++ 2.0 error code.
    Error(u8),
    /// HID++ 1.0 error code from a short 0x8F frame (e.g. 0x09: device offline).
    Offline(u8),
}

/// The reply to `req` in `frame`, or None for anything else (notifications, other programs' replies).
pub fn match_reply(req: &[u8; 20], frame: &[u8]) -> Option<Reply> {
    if frame.len() >= 7 && frame[0] == SHORT {
        return (frame[1] == req[1]
            && frame[2] == 0x8F
            && frame[3] == req[2]
            && frame[4] == req[3])
            .then(|| Reply::Offline(frame[5]));
    }
    if frame.len() < 20 || frame[0] != LONG || frame[1] != req[1] {
        return None;
    }
    if frame[2] == 0xFF && frame[3] == req[2] && frame[4] == req[3] {
        return Some(Reply::Error(frame[5]));
    }
    (frame[2] == req[2] && frame[3] == req[3]).then(|| Reply::Ok(frame[4..20].try_into().unwrap()))
}

#[derive(Debug, Clone, PartialEq)]
pub struct Notification {
    pub device: u8,
    pub feature_index: u8,
    pub event: u8,
    pub payload: [u8; 16],
}

/// Long frames with sw_id 0 are unsolicited events.
pub fn as_notification(frame: &[u8]) -> Option<Notification> {
    (frame.len() >= 20 && frame[0] == LONG && frame[3] & 0x0F == 0).then(|| Notification {
        device: frame[1],
        feature_index: frame[2],
        event: frame[3] >> 4,
        payload: frame[4..20].try_into().unwrap(),
    })
}

/// The receiver's HID++ 1.0 device-connection report (`10 IDX 41 PP FF ..`, PP the protocol):
/// the device index and whether its link is up (bit 6 of FF clear, as in Linux's
/// hid-logitech-dj and Solaar). Not yet seen from the G502's receiver: a hardware check.
pub fn as_link_change(frame: &[u8]) -> Option<(u8, bool)> {
    (frame.len() >= 7 && frame[0] == SHORT && frame[2] == 0x41)
        .then(|| (frame[1], frame[4] & 0x40 == 0))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn padded(head: &[u8]) -> [u8; 20] {
        let mut f = [0u8; 20];
        f[..head.len()].copy_from_slice(head);
        f
    }

    #[test]
    fn request_layout() {
        let r = request(1, 0x05, 1, &[0xAA, 0xBB]);
        assert_eq!(&r[..6], &[0x11, 0x01, 0x05, 0x1B, 0xAA, 0xBB]);
        assert!(r[6..].iter().all(|&b| b == 0));
    }

    #[test]
    #[cfg(debug_assertions)]
    #[should_panic]
    fn function_over_15_panics_in_debug() {
        request(1, 0x09, 0x16, &[]); // would wrap to function 6
    }

    #[test]
    fn replies() {
        let req = request(1, 0x05, 1, &[]);
        let mut ok = req;
        ok[4] = 0x42;
        match match_reply(&req, &ok) {
            Some(Reply::Ok(p)) => assert_eq!(p[0], 0x42),
            other => panic!("{other:?}"),
        }
        let err = padded(&[0x11, 0x01, 0xFF, 0x05, 0x1B, 0x02]);
        assert_eq!(match_reply(&req, &err), Some(Reply::Error(0x02)));
        // the battery notification seen in the smoke capture: sw_id 0, so not ours
        let note = padded(&[0x11, 0x01, 0x07, 0x00, 0x01, 0x0F, 0xA6]);
        assert_eq!(match_reply(&req, &note), None);
        assert_eq!(match_reply(&req, &ok[..7]), None);
    }

    #[test]
    fn short_offline_error() {
        let req = request(1, 0x05, 1, &[]);
        let f = [0x10, 0x01, 0x8F, 0x05, 0x1B, 0x09, 0x00];
        assert_eq!(match_reply(&req, &f), Some(Reply::Offline(0x09)));
    }

    #[test]
    fn other_sw_id_ignored() {
        let req = request(1, 0x05, 1, &[]);
        let mut f = req;
        f[3] = 0x1A;
        assert_eq!(match_reply(&req, &f), None);
    }

    #[test]
    fn notification_detected() {
        let f = padded(&[0x11, 0x01, 0x0A, 0x00, 0x00, 0x40]);
        let n = as_notification(&f).unwrap();
        assert_eq!(
            (n.device, n.feature_index, n.event, n.payload[1]),
            (1, 0x0A, 0, 0x40)
        );
        assert_eq!(as_notification(&padded(&[0x11, 0x01, 0x0A, 0x0B])), None);
    }

    #[test]
    fn link_change_detected() {
        let up = [0x10, 0x01, 0x41, 0x10, 0x02, 0x8A, 0x40];
        assert_eq!(as_link_change(&up), Some((1, true)));
        let down = [0x10, 0x02, 0x41, 0x10, 0x42, 0x8A, 0x40];
        assert_eq!(as_link_change(&down), Some((2, false)));
        assert_eq!(
            as_link_change(&[0x10, 0x01, 0x8F, 0x05, 0x1B, 0x09, 0x00]),
            None
        );
    }
}
