//! Step 1: ask the G502 (through its LIGHTSPEED receiver) which HID++ 2.0 features it has.
//! Read-only: only IRoot (0x0000) and IFeatureSet (0x0001) queries are sent.

use std::error::Error;
use std::time::{Duration, Instant};

use hidapi::{HidApi, HidDevice};

const VID: u16 = 0x046D;
const PID: u16 = 0xC539; // LIGHTSPEED receiver
const DEVICE: u8 = 0x01; // receiver slot the mouse is paired to
const SW_ID: u8 = 0x0B; // not G HUB's, so our frames stand out in captures
const LONG: u8 = 0x11;

fn request(device: u8, feature_index: u8, function: u8, params: &[u8]) -> [u8; 20] {
    let mut f = [0u8; 20];
    f[..4].copy_from_slice(&[LONG, device, feature_index, (function << 4) | SW_ID]);
    f[4..4 + params.len()].copy_from_slice(params);
    f
}

/// Some(Ok(payload)) if `r` answers `req`, Some(Err(code)) for an HID++ 2.0 error, None for anything else
/// (notifications, other programs' replies).
fn match_reply(req: &[u8; 20], r: &[u8]) -> Option<Result<[u8; 16], u8>> {
    if r.len() < 20 || r[0] != LONG || r[1] != req[1] {
        return None;
    }
    if r[2] == 0xFF && r[3] == req[2] && r[4] == req[3] {
        return Some(Err(r[5]));
    }
    (r[2] == req[2] && r[3] == req[3]).then(|| Ok(r[4..20].try_into().unwrap()))
}

fn call(d: &HidDevice, feature_index: u8, function: u8, params: &[u8]) -> Result<[u8; 16], String> {
    let req = request(DEVICE, feature_index, function, params);
    d.write(&req).map_err(|e| e.to_string())?;
    let deadline = Instant::now() + Duration::from_secs(2);
    let mut buf = [0u8; 64];
    while Instant::now() < deadline {
        let n = d.read_timeout(&mut buf, 200).map_err(|e| e.to_string())?;
        match match_reply(&req, &buf[..n]) {
            Some(Ok(p)) => return Ok(p),
            Some(Err(code)) => return Err(format!("HID++ error 0x{code:02X} (feature index 0x{feature_index:02X}, function {function})")),
            None => {}
        }
    }
    // shortcut: a sleeping/off mouse makes the receiver answer with a short 0x10 error on another HID collection
    // we don't open, so it shows up as a timeout. Open the short collection too if this gets confusing.
    Err("no reply in 2 s: is the mouse awake and switched on?".into())
}

/// Labels only, from Solaar's feature table. Unknown IDs print "?".
fn name(id: u16) -> &'static str {
    match id {
        0x0000 => "ROOT",
        0x0001 => "FEATURE_SET",
        0x0002 => "FEATURE_INFO",
        0x0003 => "DEVICE_FW_VERSION",
        0x0005 => "DEVICE_NAME",
        0x0007 => "DEVICE_FRIENDLY_NAME",
        0x0020 => "CONFIG_CHANGE",
        0x00C0..=0x00C3 | 0x00D0 => "DFU (DO NOT USE)",
        0x1000 => "BATTERY_STATUS",
        0x1001 => "BATTERY_VOLTAGE",
        0x1004 => "UNIFIED_BATTERY",
        0x1300 => "LED_CONTROL",
        0x1802 => "DEVICE_RESET",
        0x1805 => "OOBSTATE",
        0x1806 => "CONFIG_DEVICE_PROPS",
        0x1830 => "POWER_MODES",
        0x1E00 => "ENABLE_HIDDEN_FEATURES",
        0x2121 => "HIRES_WHEEL",
        0x1B04 => "REPROG_CONTROLS_V4",
        0x1D4B => "WIRELESS_DEVICE_STATUS",
        0x2201 => "ADJUSTABLE_DPI",
        0x2202 => "EXTENDED_ADJUSTABLE_DPI",
        0x8060 => "REPORT_RATE",
        0x8061 => "EXTENDED_ADJUSTABLE_REPORT_RATE",
        0x8070 => "COLOR_LED_EFFECTS",
        0x8071 => "RGB_EFFECTS",
        0x8090 => "MODE_STATUS",
        0x8100 => "ONBOARD_PROFILES (flash!)",
        0x8110 => "MOUSE_BUTTON_SPY",
        _ => "?",
    }
}

/// IRoot.getFeature: this mouse's index for a feature ID.
fn feature(d: &HidDevice, id: u16) -> Result<u8, String> {
    match call(d, 0x00, 0, &id.to_be_bytes())?[0] {
        0 => Err(format!("mouse has no feature 0x{id:04X}")),
        i => Ok(i),
    }
}

/// REPORT_RATE.getReportRateList: bit n set = (n+1) ms supported. Returned as Hz, fastest first.
fn rates_hz(flags: u8) -> Vec<u16> {
    (0..8).filter(|n| flags & (1 << n) != 0).map(|n| 1000 / (n + 1)).collect()
}

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let api = HidApi::new()?;
    let info = api
        .device_list()
        .find(|d| d.vendor_id() == VID && d.product_id() == PID && d.usage_page() == 0xFF00 && d.usage() == 0x0002)
        .ok_or("receiver's HID++ long-report interface (usage page 0xFF00, usage 2) not found")?;
    let d = info.open_device(&api)?;

    if let [cmd, value] = args.as_slice()
        && cmd == "dpi"
    {
        let dpi: u16 = value.parse().map_err(|_| "DPI must be a number")?;
        if !(100..=25600).contains(&dpi) {
            return Err("DPI must be 100..=25600".into());
        }
        let idx = feature(&d, 0x2201)?;
        let get = |d: &HidDevice| call(d, idx, 2, &[0]).map(|p| u16::from_be_bytes([p[1], p[2]])); // getSensorDpi
        println!("DPI before: {}", get(&d)?);
        let [hi, lo] = dpi.to_be_bytes();
        call(&d, idx, 3, &[0, hi, lo])?; // setSensorDpi: RAM only, no flash write
        println!("DPI after:  {}", get(&d)?);
        return Ok(());
    }

    if let Some(cmd) = args.first()
        && cmd == "rate"
    {
        let idx = feature(&d, 0x8060)?;
        let supported = rates_hz(call(&d, idx, 0, &[])?[0]);
        let get = |d: &HidDevice| call(d, idx, 1, &[]).map(|p| 1000 / p[0].max(1) as u16); // getReportRate, in ms
        println!("supported: {supported:?} Hz\nrate before: {} Hz", get(&d)?);
        // ONBOARD_PROFILES.getOnboardMode (read-only): 1 = onboard, 2 = host. Solaar says rate changes may need host mode.
        let mode = call(&d, feature(&d, 0x8100)?, 2, &[])?[0];
        println!("mode: {}", match mode { 1 => "onboard", 2 => "host", _ => "?" });
        if let Some(value) = args.get(1) {
            let hz: u16 = value.parse().map_err(|_| "rate must be a number in Hz")?;
            if !supported.contains(&hz) {
                return Err(format!("{hz} Hz not supported; pick one of {supported:?}").into());
            }
            call(&d, idx, 2, &[(1000 / hz) as u8])?; // setReportRate(ms)
            println!("rate after:  {} Hz", get(&d)?);
        }
        return Ok(());
    }

    let v = call(&d, 0x00, 1, &[0, 0, 0x5A])?; // IRoot.getProtocolVersion; 0x5A is echoed back
    println!("HID++ {}.{}\n", v[0], v[1]);

    let fs = call(&d, 0x00, 0, &[0x00, 0x01])?[0]; // IRoot.getFeature(FEATURE_SET)
    let count = call(&d, fs, 0, &[])?[0]; // IFeatureSet.getCount, excludes ROOT
    println!("| index | feature | name | type flags | version |\n|---|---|---|---|---|");
    println!("| 0x00 | 0x0000 | ROOT | | |");
    for i in 1..=count {
        let p = call(&d, fs, 1, &[i])?; // IFeatureSet.getFeatureID
        let id = u16::from_be_bytes([p[0], p[1]]);
        println!("| 0x{i:02X} | 0x{id:04X} | {} | 0x{:02X} | {} |", name(id), p[2], p[3]);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_layout() {
        let r = request(1, 0x05, 1, &[0xAA, 0xBB]);
        assert_eq!(&r[..6], &[0x11, 0x01, 0x05, 0x1B, 0xAA, 0xBB]);
        assert!(r[6..].iter().all(|&b| b == 0));
    }

    #[test]
    fn rate_flags() {
        assert_eq!(rates_hz(0b1000_1011), vec![1000, 500, 250, 125]);
        assert_eq!(rates_hz(0), Vec::<u16>::new());
    }

    #[test]
    fn replies() {
        let req = request(1, 0x05, 1, &[]);
        let mut ok = req;
        ok[4] = 0x42;
        assert_eq!(match_reply(&req, &ok).unwrap().unwrap()[0], 0x42);

        let mut err = [0u8; 20];
        err[..6].copy_from_slice(&[0x11, 0x01, 0xFF, 0x05, 0x1B, 0x02]);
        assert_eq!(match_reply(&req, &err), Some(Err(0x02)));

        // the battery notification seen in the smoke capture: sw_id 0, so not ours
        let mut note = [0u8; 20];
        note[..7].copy_from_slice(&[0x11, 0x01, 0x07, 0x00, 0x01, 0x0F, 0xA6]);
        assert_eq!(match_reply(&req, &note), None);
        assert_eq!(match_reply(&req, &ok[..7]), None);
    }
}
