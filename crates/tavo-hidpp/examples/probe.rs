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
            Some(Err(code)) => {
                return Err(format!(
                    "HID++ error 0x{code:02X} (feature index 0x{feature_index:02X}, function {function})"
                ));
            }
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
    (0..8)
        .filter(|n| flags & (1 << n) != 0)
        .map(|n| 1000 / (n + 1))
        .collect()
}

/// CRC-16/CCITT (seed 0xFFFF), as libratbag's hidpp_crc_ccitt. Stored big-endian in a sector's last 2 bytes.
fn crc_ccitt(data: &[u8]) -> u16 {
    data.iter().fold(0xFFFF, |crc: u16, &b| {
        let mut x = (crc >> 8) as u8 ^ b;
        x ^= x >> 4;
        (crc << 8) ^ ((x as u16) << 12) ^ ((x as u16) << 5) ^ x as u16
    })
}

/// ONBOARD_PROFILES.memoryRead (read-only), 16 bytes per call. The mouse rejects offsets past size-16, so the
/// last read starts at size-16 (as G HUB and libratbag do).
fn read_sector(d: &HidDevice, idx: u8, sector: u16, size: u16) -> Result<Vec<u8>, String> {
    let mut data = vec![0u8; size as usize];
    for offset in (0..size).step_by(16) {
        let offset = offset.min(size - 16);
        let [s0, s1] = sector.to_be_bytes();
        let [o0, o1] = offset.to_be_bytes();
        let p = call(d, idx, 5, &[s0, s1, o0, o1])?;
        data[offset as usize..offset as usize + 16].copy_from_slice(&p);
    }
    Ok(data)
}

/// A flash sector holding `body`, padded with FF, CRC in the last 2 bytes (as G HUB writes sectors).
fn sector_with_crc(body: &[u8], size: usize) -> Vec<u8> {
    let mut s = vec![0xFF; size];
    s[..body.len()].copy_from_slice(body);
    let crc = crc_ccitt(&s[..size - 2]);
    s[size - 2..].copy_from_slice(&crc.to_be_bytes());
    s
}

/// One 4-byte button binding from a profile (layout and codes from libratbag's hidpp20.h).
fn binding(b: &[u8]) -> String {
    const SPECIAL: [&str; 18] = [
        "no-op",
        "tilt left",
        "tilt right",
        "next DPI",
        "previous DPI",
        "cycle DPI",
        "default DPI",
        "DPI shift (sniper)",
        "next profile",
        "previous profile",
        "cycle profile",
        "G-shift",
        "battery indicator",
        "enable profile",
        "performance switch",
        "host",
        "scroll down",
        "scroll up",
    ];
    let key = |k: u8| match k {
        0x04..=0x1D => ((b'a' + k - 0x04) as char).to_string(),
        0x1E..=0x26 => (k - 0x1D).to_string(),
        0x27 => "0".into(),
        0x3A..=0x45 => format!("F{}", k - 0x39),
        0x68..=0x73 => format!("F{}", k - 0x68 + 13),
        _ => format!("key 0x{k:02X}"),
    };
    match b[0] {
        0x80 => match b[1] {
            0x01 => format!(
                "mouse button {}",
                u16::from_be_bytes([b[2], b[3]]).trailing_zeros() + 1
            ),
            0x02 => {
                let mods: Vec<&str> = ["Ctrl", "Shift", "Alt", "Win"]
                    .into_iter()
                    .enumerate()
                    .filter(|(i, _)| b[2] & (1 << i) != 0)
                    .map(|(_, m)| m)
                    .collect();
                format!(
                    "key {}{}",
                    mods.iter().map(|m| format!("{m}+")).collect::<String>(),
                    key(b[3])
                )
            }
            0x03 => format!(
                "consumer control 0x{:04X}",
                u16::from_be_bytes([b[2], b[3]])
            ),
            _ => format!("HID no-op {:02X?}", b),
        },
        0x90 => SPECIAL
            .get(b[1] as usize)
            .map_or(format!("special 0x{:02X}", b[1]), |s| s.to_string()),
        // high nibble = behavior (Solaar ButtonBehavior): 0 run macro, 1 stop macro, 2 stop all macros
        0x00..=0x0F => format!(
            "macro at sector {}, offset {}",
            u16::from_be_bytes([b[0] & 0x0F, b[1]]),
            u16::from_be_bytes([b[2], b[3]])
        ),
        0x10..=0x1F => format!(
            "stop macro at sector {}, offset {}",
            u16::from_be_bytes([b[0] & 0x0F, b[1]]),
            u16::from_be_bytes([b[2], b[3]])
        ),
        0x20..=0x2F => "stop all macros".into(),
        0xFF => "disabled".into(),
        _ => format!("unknown {:02X?}", b),
    }
}

/// FLASH WRITE of one whole sector, framed as G HUB does (capture 003): memoryAddrWrite, 16-byte memoryWrites,
/// memoryWriteEnd. Then reads it back. Callers must guard which sectors they touch.
fn write_sector(d: &HidDevice, idx: u8, sector: u16, data: &[u8]) -> Result<bool, String> {
    let [s0, s1] = sector.to_be_bytes();
    let [n0, n1] = (data.len() as u16).to_be_bytes();
    call(d, idx, 6, &[s0, s1, 0, 0, n0, n1])?;
    let mut padded = data.to_vec();
    padded.resize(padded.len().div_ceil(16) * 16, 0xFF);
    for chunk in padded.chunks(16) {
        call(d, idx, 7, chunk)?;
    }
    call(d, idx, 8, &[])?;
    Ok(read_sector(d, idx, sector, data.len() as u16)? == data)
}

/// Profile sector layout from docs/protocol.md (same as libratbag's hidpp20_internal_profile).
fn decode_profile(s: &[u8]) -> String {
    let dpi: Vec<String> = (0..5)
        .map(|i| u16::from_le_bytes([s[3 + 2 * i], s[4 + 2 * i]]).to_string())
        .collect();
    let name: String = char::decode_utf16(
        s[160..208]
            .chunks(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .take_while(|&u| u != 0 && u != 0xFFFF),
    )
    .map(|c| c.unwrap_or('?'))
    .collect();
    let n = s.len();
    let crc_ok = crc_ccitt(&s[..n - 2]) == u16::from_be_bytes([s[n - 2], s[n - 1]]);
    format!(
        "name: {name}\nreport rate: {} Hz\nDPI stages: {}\ndefault stage: {}, DPI-shift stage: {}\nCRC: {}\nbuttons:\n{}",
        1000 / s[0].max(1) as u16,
        dpi.join(" / "),
        s[1] + 1,
        s[2] + 1,
        if crc_ok { "ok" } else { "BAD" },
        // binding n is button G(n+1): matches the factory profile's G6 sniper ... G11 tilt left
        s[32..96]
            .chunks(4)
            .enumerate()
            .filter(|(_, b)| b[0] != 0xFF)
            .map(|(i, b)| format!("  G{}: {}", i + 1, binding(b)))
            .collect::<Vec<_>>()
            .join("\n"),
    )
}

/// G HUB's discharge curve for this mouse: (volts, mWh used so far) rows from its battery.xml.
/// Reads G HUB's installed copy, so the probe shows a percentage only when G HUB is installed; no
/// Logitech curve is shipped (decided 2026-12-06).
fn ghub_discharge_curve() -> Option<Vec<(f32, f32)>> {
    let xml = std::fs::read_dir(r"C:\ProgramData\LGHUB\depots")
        .ok()?
        .flatten()
        .find_map(|e| std::fs::read_to_string(e.path().join(r"g502_wireless\battery.xml")).ok())?;
    let s = &xml[xml.find("<discharge")?..];
    let s = &s[s.find("<![CDATA[")? + 9..s.find("]]>")?];
    let rows: Vec<(f32, f32)> = s
        .lines()
        .filter_map(|l| {
            let mut f = l.trim().split(',').skip(1).map(|x| x.parse::<f32>());
            Some((f.next()?.ok()?, f.next()?.ok()?))
        })
        .collect();
    (!rows.is_empty()).then_some(rows)
}

/// Remaining charge: share of the curve's total energy not yet used at this voltage.
fn battery_percent(curve: &[(f32, f32)], mv: u16) -> u8 {
    let v = mv as f32 / 1000.0;
    let total = curve.last().unwrap().1;
    let used = curve.iter().find(|(cv, _)| *cv <= v).map_or(total, |r| r.1);
    (100.0 * (1.0 - used / total)).round() as u8
}

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let api = HidApi::new()?;
    let info = api
        .device_list()
        .find(|d| {
            d.vendor_id() == VID
                && d.product_id() == PID
                && d.usage_page() == 0xFF00
                && d.usage() == 0x0002
        })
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
        && cmd == "led"
    {
        // COLOR_LED_EFFECTS (0x8070), function numbers from libratbag. Read-only part.
        let idx = feature(&d, 0x8070)?;
        if let [_, zone, color] = args.as_slice() {
            let zone: u8 = zone
                .parse()
                .map_err(|_| "zone must be a number (0 = primary, 1 = logo)")?;
            let (want, rgb) = match color.as_str() {
                "off" => (0x0000, [0, 0, 0]),
                hex if hex.len() == 6 => {
                    let v = u32::from_str_radix(hex, 16)
                        .map_err(|_| "color must be RRGGBB hex or 'off'")?;
                    (0x0001, [(v >> 16) as u8, (v >> 8) as u8, v as u8])
                }
                _ => return Err("color must be RRGGBB hex or 'off'".into()),
            };
            // setZoneEffect takes the effect's index in this zone's list, not its ID (G HUB capture 002)
            let count = call(&d, idx, 1, &[zone])?[3];
            let effect = (0..count)
                .find(|&e| {
                    call(&d, idx, 2, &[zone, e])
                        .is_ok_and(|p| u16::from_be_bytes([p[2], p[3]]) == want)
                })
                .ok_or("zone has no such effect")?;
            // [zone][effect index][r][g][b][02 as G HUB sends] ... byte 12 = 0: RAM only, no flash (libratbag sends 1)
            call(&d, idx, 3, &[zone, effect, rgb[0], rgb[1], rgb[2], 0x02])?;
            println!("zone {zone}: {color}");
            return Ok(());
        }
        let info = call(&d, idx, 0, &[])?; // getInfo
        println!("zones: {}, ext caps 0x{:02X}", info[0], info[1]);
        for zone in 0..info[0] {
            let z = call(&d, idx, 1, &[zone])?; // getZoneInfo
            let loc = u16::from_be_bytes([z[1], z[2]]);
            println!(
                "zone {zone}: location {loc} ({}), {} effects, persistency caps 0x{:02X}",
                ["undefined", "primary", "logo"]
                    .get(loc as usize)
                    .unwrap_or(&"?"),
                z[3],
                z[4]
            );
            for e in 0..z[3] {
                let p = call(&d, idx, 2, &[zone, e])?; // getZoneEffectInfo
                println!(
                    "  effect index {e}: id 0x{:04X}, caps 0x{:04X}, period {}",
                    u16::from_be_bytes([p[2], p[3]]),
                    u16::from_be_bytes([p[4], p[5]]),
                    u16::from_be_bytes([p[6], p[7]])
                );
            }
        }
        return Ok(());
    }

    if let Some(cmd) = args.first()
        && cmd == "spy"
    {
        // MOUSE_BUTTON_SPY (0x8110), functions as G HUB uses them (captures 002/003):
        // 0 = button count, 3 = remap table, 1 = start, 2 = stop
        let secs: u64 = args
            .get(1)
            .map_or(Ok(15), |s| s.parse())
            .map_err(|_| "seconds must be a number")?;
        let idx = feature(&d, 0x8110)?;
        println!(
            "buttons: {}, remap table: {:02X?}",
            call(&d, idx, 0, &[])?[0],
            &call(&d, idx, 3, &[])?[..5]
        );
        // G HUB only spies in host mode; switch like it does and put the mode back afterwards
        let profiles = feature(&d, 0x8100)?;
        let mode = call(&d, profiles, 2, &[])?[0];
        if mode != 2 {
            call(&d, profiles, 1, &[2])?;
            println!("switched to host mode");
        }
        call(&d, idx, 1, &[])?;
        println!("spying for {secs} s: press buttons");
        let start = Instant::now();
        let mut buf = [0u8; 64];
        let result = (|| -> Result<(), String> {
            while start.elapsed() < Duration::from_secs(secs) {
                let n = d.read_timeout(&mut buf, 200).map_err(|e| e.to_string())?;
                if n >= 6
                    && buf[0] == LONG
                    && buf[1] == DEVICE
                    && buf[2] == idx
                    && buf[3] & 0x0F == 0
                {
                    let mask = u16::from_be_bytes([buf[4], buf[5]]);
                    let held: Vec<String> = (0..16)
                        .filter(|b| mask & (1 << b) != 0)
                        .map(|b| format!("G{}", b + 1))
                        .collect();
                    println!(
                        "{:6.2}s  {}",
                        start.elapsed().as_secs_f32(),
                        if held.is_empty() {
                            "released".into()
                        } else {
                            held.join("+")
                        }
                    );
                }
            }
            Ok(())
        })();
        call(&d, idx, 2, &[])?; // always stop, even if reading failed
        println!("spy stopped");
        if mode != 2 {
            call(&d, profiles, 1, &[mode])?;
            println!("back to onboard mode");
        }
        return Ok(result?);
    }

    if let [cmd, sector, hex] = args.as_slice()
        && cmd == "macro-write"
    {
        // FLASH WRITE (CLAUDE.md: once per run, never in a loop). Only for macro sectors, never profiles.
        let idx = feature(&d, 0x8100)?;
        let size = {
            let i = call(&d, idx, 0, &[])?;
            u16::from_be_bytes([i[7], i[8]])
        };
        let sector: u16 = sector.parse().map_err(|_| "sector must be a number")?;
        let dir = read_sector(&d, idx, 0x0000, size)?;
        let profile_sectors: Vec<u16> = dir
            .chunks(4)
            .take_while(|e| e[0] != 0xFF)
            .map(|e| u16::from_be_bytes([e[0], e[1]]))
            .collect();
        if sector == 0 || sector >= 0x100 || profile_sectors.contains(&sector) {
            return Err(format!(
                "refusing sector {sector}: directory, ROM or a profile sector ({profile_sectors:?})"
            )
            .into());
        }
        let body: Vec<u8> = (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(hex.get(i..i + 2).unwrap_or("x"), 16))
            .collect::<Result<_, _>>()
            .map_err(|_| "macro must be hex bytes")?;
        if body.len() > size as usize - 2 || body.last() != Some(&0xFF) {
            return Err("macro must end with FF (END) and fit in the sector".into());
        }
        let ok = write_sector(&d, idx, sector, &sector_with_crc(&body, size as usize))?;
        println!(
            "wrote sector {sector}: {}",
            if ok {
                "read-back matches"
            } else {
                "READ-BACK MISMATCH"
            }
        );
        return Ok(());
    }

    if let [cmd, button, hex] = args.as_slice()
        && cmd == "bind"
    {
        // FLASH WRITE of the enabled profile: changes one 4-byte button binding. Backs up the old sector first.
        let n: usize = button
            .trim_start_matches(['G', 'g'])
            .parse()
            .map_err(|_| "button must be G1..G16")?;
        if !(1..=16).contains(&n) || hex.len() != 8 {
            return Err("usage: bind G<1-16> <8 hex digits>".into());
        }
        let binding_bytes: Vec<u8> = (0..8)
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16))
            .collect::<Result<_, _>>()
            .map_err(|_| "binding must be hex")?;
        let idx = feature(&d, 0x8100)?;
        let size = {
            let i = call(&d, idx, 0, &[])?;
            u16::from_be_bytes([i[7], i[8]])
        };
        let dir = read_sector(&d, idx, 0x0000, size)?;
        let (pos, entry) = dir
            .chunks(4)
            .take_while(|e| e[0] != 0xFF)
            .enumerate()
            .find(|(_, e)| e[2] == 1)
            .ok_or("no enabled profile")?;
        let sector = u16::from_be_bytes([entry[0], entry[1]]);
        let mut s = read_sector(&d, idx, sector, size)?;
        if crc_ccitt(&s[..s.len() - 2]) != u16::from_be_bytes([s[s.len() - 2], s[s.len() - 1]]) {
            return Err(format!("profile sector {sector} has a bad CRC; not touching it").into());
        }
        // the repo's captures/ (gitignored), wherever cargo is run from
        let captures = concat!(env!("CARGO_MANIFEST_DIR"), "/../../captures");
        std::fs::create_dir_all(captures)?;
        let backup = format!(
            "{captures}/backup-sector{sector}-{}.hex",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_secs()
        );
        std::fs::write(
            &backup,
            s.iter().map(|b| format!("{b:02x}")).collect::<String>(),
        )?;
        let at = 32 + 4 * (n - 1);
        println!(
            "G{n}: {} -> {}",
            binding(&s[at..at + 4]),
            binding(&binding_bytes)
        );
        s[at..at + 4].copy_from_slice(&binding_bytes);
        let size = s.len();
        let crc = crc_ccitt(&s[..size - 2]);
        s[size - 2..].copy_from_slice(&crc.to_be_bytes());
        let ok = write_sector(&d, idx, sector, &s)?;
        call(&d, idx, 3, &[0, pos as u8 + 1])?; // setCurrentProfile: reload it (libratbag: [00][profile number])
        println!(
            "wrote profile sector {sector}: {} (backup: {backup})",
            if ok {
                "read-back matches"
            } else {
                "READ-BACK MISMATCH"
            }
        );
        return Ok(());
    }

    if let Some(cmd) = args.first()
        && cmd == "battery"
    {
        let p = call(&d, feature(&d, 0x1001)?, 0, &[])?; // BATTERY_VOLTAGE.getBatteryInfo
        let mv = u16::from_be_bytes([p[0], p[1]]);
        let flags = p[2];
        // flag bits as in the Linux kernel's hidpp20_battery_map_status_voltage
        let status = match (flags & 0x80 != 0, flags & 0x07) {
            (false, _) => "discharging",
            (true, 0) => "charging",
            (true, 1) => "full",
            (true, 2) => "not charging",
            _ => "unknown",
        };
        println!(
            "voltage: {mv} mV\nstatus: {status} (flags 0x{flags:02X}){}",
            if flags & 0x20 != 0 { ", CRITICAL" } else { "" }
        );
        match ghub_discharge_curve() {
            // the discharge curve doesn't apply while charging (G HUB uses a separate charging curve)
            Some(c) if flags & 0x80 == 0 => println!(
                "charge: {}% (G HUB's discharge curve)",
                battery_percent(&c, mv)
            ),
            Some(_) => {}
            None => println!("charge: unknown (G HUB's battery.xml not found)"),
        }
        return Ok(());
    }

    if let Some(cmd) = args.first()
        && cmd == "profile"
    {
        let idx = feature(&d, 0x8100)?;
        let info = call(&d, idx, 0, &[])?; // getProfilesDescr
        let size = u16::from_be_bytes([info[7], info[8]]);
        let dir = read_sector(&d, idx, 0x0000, size)?;
        println!("profiles in flash (sector, enabled):");
        for e in dir.chunks(4).take_while(|e| e[0] != 0xFF) {
            println!(
                "  sector {}: {}",
                u16::from_be_bytes([e[0], e[1]]),
                if e[2] == 1 { "enabled" } else { "disabled" }
            );
        }
        let sector: u16 = match args.get(1) {
            Some(v) => v.parse().map_err(|_| "sector must be a number")?,
            None => 1,
        };
        println!(
            "\n--- sector {sector} ---\n{}",
            decode_profile(&read_sector(&d, idx, sector, size)?)
        );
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
        println!(
            "mode: {}",
            match mode {
                1 => "onboard",
                2 => "host",
                _ => "?",
            }
        );
        if let Some(value) = args.get(1) {
            let hz: u16 = value.parse().map_err(|_| "rate must be a number in Hz")?;
            if !supported.contains(&hz) {
                return Err(format!("{hz} Hz not supported; pick one of {supported:?}").into());
            }
            if mode != 2 {
                // ONBOARD_PROFILES.setOnboardMode(host): a mode switch, not a profile write; G HUB sends it on every start
                call(&d, feature(&d, 0x8100)?, 1, &[2])?;
                println!("switched to host mode");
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
        println!(
            "| 0x{i:02X} | 0x{id:04X} | {} | 0x{:02X} | {} |",
            name(id),
            p[2],
            p[3]
        );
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

    /// Sector 1 as G HUB wrote it in captures/003-onboard-profile-save.pcapng.
    const SECTOR1: &str = "0204009001b0046009280a540bffffffff00ffffffffffffffffffffffffffff80010001800100028001000480010008800100108002006b900500008002006b000600009002000090010000ffffffffffffffffffffffffffffffffffffffff80010001800100028001000480010008800100108002006b900500008002006b000600029000000090000000ffffffffffffffffffffffffffffffffffffffff500052004f00460049004c0045005f004e0041004d0045005f00440045004600410055004c00540000000000000000000300000000001f400a00000300000000003e80280000ffffffffffffffffffffffffffffffffffffffffffff002ed0";

    #[test]
    fn profile_from_capture() {
        let s: Vec<u8> = (0..SECTOR1.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&SECTOR1[i..i + 2], 16).unwrap())
            .collect();
        assert_eq!(crc_ccitt(&s[..253]), 0x2ED0);
        assert_eq!(crc_ccitt(&[0xFF; 253]), 0xB92A); // the all-FF sector 6 in the same capture
        let p = decode_profile(&s);
        assert!(
            p.contains("DPI stages: 400 / 1200 / 2400 / 2600 / 2900"),
            "{p}"
        );
        assert!(
            p.contains("report rate: 500 Hz")
                && p.contains("PROFILE_NAME_DEFAULT")
                && p.contains("CRC: ok"),
            "{p}"
        );
        for line in [
            "G1: mouse button 1",
            "G5: mouse button 5",
            "G6: key F16",
            "G7: cycle DPI",
            "G9: macro at sector 6, offset 0",
            "G11: tilt left",
        ] {
            assert!(p.contains(line), "missing {line:?} in\n{p}");
        }
        assert!(!p.contains("G12"), "{p}");
        assert_eq!(binding(&[0x80, 0x02, 0x03, 0x06]), "key Ctrl+Shift+c");
        // G HUB's all-FF sector 6 from the same capture
        let blank = sector_with_crc(&[0xFF], 255);
        assert_eq!(&blank[253..], &[0xB9, 0x2A]);
    }

    #[test]
    fn battery_curve() {
        let c = [(4.186, 1.0), (4.0, 50.0), (3.8, 90.0), (3.5, 100.0)];
        assert_eq!(battery_percent(&c, 4200), 99);
        assert_eq!(battery_percent(&c, 4000), 50);
        assert_eq!(battery_percent(&c, 3900), 10); // first row at or below 3.9 V is 3.8 V
        assert_eq!(battery_percent(&c, 3000), 0);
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
