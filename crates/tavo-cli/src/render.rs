//! Pure output formatting and input parsing for the CLI.

use tavo_core::{
    Battery, Binding, Capabilities, ChargeStatus, DeviceId, DeviceInfo, LightingEffect, Link,
    OnboardProfile, ProfileSlot, ZoneLocation,
};
use tavo_ipc::{DevicesReply, ErrorCode};

/// The warning printed after a change that leaves the mouse in host mode.
pub const HOST_MODE_WARNING: &str = "Mouse is in host mode: buttons G6 and up won't work until `tavo mode onboard` or the daemon stops.";

pub const GHUB_RUNNING: &str =
    "G HUB is running: quit it fully (tray icon and lghub_agent.exe) and try again";

const NO_DEVICES: &str = "No devices connected: the mouse may be asleep or switched off; move it to wake it and try again";

pub fn render_battery(b: &Battery) -> String {
    let status = match b.status {
        ChargeStatus::Discharging => "discharging",
        ChargeStatus::Charging => "charging",
        ChargeStatus::Full => "full",
        ChargeStatus::NotCharging => "not charging",
        ChargeStatus::Unknown => "unknown",
    };
    let charge = b
        .percent
        .map_or("unknown (no curve yet)".to_owned(), |p| format!("{p}%"));
    let critical = if b.critical { "critical: yes\n" } else { "" };
    format!(
        "voltage: {} mV\nstatus: {status}\n{critical}charge: {charge}\n",
        b.millivolts
    )
}

fn binding_text(b: &Binding) -> String {
    match b {
        Binding::MouseButton { n } => format!("mouse button {n}"),
        Binding::Key { modifiers, key } => format!("key 0x{key:02x} (modifiers 0x{modifiers:02x})"),
        Binding::Consumer { usage } => format!("consumer usage 0x{usage:04x}"),
        Binding::Special { action } => format!("special {action:?}"),
        Binding::Macro { sector, offset } => format!("macro at sector {sector}, offset {offset}"),
        Binding::StopMacro { sector, offset } => {
            format!("stop macro at sector {sector}, offset {offset}")
        }
        Binding::StopAllMacros => "stop all macros".to_owned(),
        Binding::Disabled => "disabled".to_owned(),
        Binding::Unknown { bytes } => format!("unknown {}", to_hex(bytes)),
    }
}

/// Stage numbers are 0-based on the wire and shown 1-based.
pub fn render_profile(p: &OnboardProfile) -> String {
    let stages: Vec<String> = p.dpi_stages.iter().map(u16::to_string).collect();
    let mut out = format!(
        "sector {}: {:?}{}\nreport rate: {} Hz\nDPI stages: {}\ndefault stage: {}\nshift stage: {}\n",
        p.sector,
        p.name,
        if p.crc_ok { "" } else { " (CRC mismatch)" },
        p.report_rate_hz,
        stages.join(" / "),
        p.default_stage + 1,
        p.shift_stage + 1,
    );
    for b in &p.buttons {
        out.push_str(&format!("G{}: {}\n", b.button, binding_text(&b.binding)));
    }
    out
}

pub fn render_directory(slots: &[ProfileSlot]) -> String {
    let list: Vec<String> = slots
        .iter()
        .map(|s| format!("{}{}", s.sector, if s.enabled { "" } else { " (disabled)" }))
        .collect();
    format!("profile sectors: {}\n", list.join(", "))
}

fn link_text(l: &Link) -> String {
    match l {
        Link::Receiver { pid, index } => format!("receiver {pid:04x}, slot {index}"),
        Link::Wired => "wired".to_owned(),
    }
}

fn effect_text(e: &LightingEffect) -> String {
    match e {
        LightingEffect::Other(n) => format!("other({n})"),
        other => format!("{other:?}").to_lowercase(),
    }
}

fn render_caps(c: &Capabilities) -> String {
    let mut out = String::new();
    match &c.dpi {
        Some(d) => out.push_str(&format!(
            "  DPI: {}-{} ({} values)\n",
            d.values.first().copied().unwrap_or(0),
            d.values.last().copied().unwrap_or(0),
            d.values.len()
        )),
        None => out.push_str("  DPI: not adjustable\n"),
    }
    let rates: Vec<String> = c.report_rates_hz.iter().map(u16::to_string).collect();
    out.push_str(&format!("  report rates: {} Hz\n", rates.join(", ")));
    for z in &c.lighting {
        let location = match &z.location {
            ZoneLocation::Primary => "primary".to_owned(),
            ZoneLocation::Logo => "logo".to_owned(),
            ZoneLocation::Other(n) => format!("other({n})"),
        };
        let effects: Vec<String> = z.effects.iter().map(effect_text).collect();
        out.push_str(&format!(
            "  lighting zone {}: {location} [{}]\n",
            z.index,
            effects.join(", ")
        ));
    }
    let buttons = c.buttons.map_or("unknown".to_owned(), |n| n.to_string());
    out.push_str(&format!(
        "  buttons: {buttons}, onboard profiles: {}, battery: {}\n",
        yes_no(c.onboard_profiles),
        yes_no(c.battery)
    ));
    out
}

fn yes_no(b: bool) -> &'static str {
    if b { "yes" } else { "no" }
}

pub fn render_devices(r: &DevicesReply) -> String {
    let mut out = String::new();
    if r.ghub_running {
        out.push_str(
            "G HUB is running: quit it (tray icon and lghub_agent.exe) before changing settings\n",
        );
    }
    if r.devices.is_empty() && !r.ghub_running {
        out.push_str(NO_DEVICES);
        out.push('\n');
    }
    for d in &r.devices {
        out.push_str(&render_device(d));
    }
    out
}

fn render_device(d: &DeviceInfo) -> String {
    format!(
        "{}  {}  ({}, HID++ {}.{})\n{}",
        d.id.0,
        d.name,
        link_text(&d.link),
        d.protocol.0,
        d.protocol.1,
        render_caps(&d.capabilities)
    )
}

/// `wanted` (from `--device`) when given; otherwise the only connected device.
pub fn pick_device(r: &DevicesReply, wanted: Option<&str>) -> Result<DeviceId, String> {
    if r.ghub_running {
        return Err(GHUB_RUNNING.to_owned());
    }
    if let Some(w) = wanted {
        return (r.devices.iter())
            .find(|d| d.id.0 == w)
            .map(|d| d.id.clone())
            .ok_or_else(|| format!("no device {w}; see `tavo devices`"));
    }
    match r.devices.as_slice() {
        [d] => Ok(d.id.clone()),
        [] => Err(NO_DEVICES.to_owned()),
        [first, second, ..] => Err(format!(
            "more than one device ({}, {}, ...): pick one with --device ID",
            first.id.0, second.id.0
        )),
    }
}

/// A friendly message for a daemon error code; falls back to the daemon's own message.
pub fn friendly_error(code: i32, message: &str) -> String {
    let known = |c: ErrorCode| c.code() == code;
    if known(ErrorCode::DeviceOffline) {
        "mouse is asleep or switched off".to_owned()
    } else if known(ErrorCode::GhubRunning) {
        GHUB_RUNNING.to_owned()
    } else if known(ErrorCode::DeviceNotFound) {
        format!("no such device ({message}); see `tavo devices`")
    } else if known(ErrorCode::Refused) {
        format!("refused: {message}")
    } else if known(ErrorCode::Hidpp) {
        format!("the mouse reported an error: {message}")
    } else {
        message.to_owned()
    }
}

pub fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn parse_hex(s: &str) -> Result<Vec<u8>, String> {
    let s = s.trim_start_matches("0x");
    if !s.len().is_multiple_of(2) || !s.is_ascii() {
        return Err(format!("{s:?} is not an even number of hex digits"));
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).map_err(|_| format!("{s:?} is not hex")))
        .collect()
}

/// `RRGGBB` or `#RRGGBB`.
pub fn parse_color(s: &str) -> Result<[u8; 3], String> {
    match parse_hex(s.trim_start_matches('#'))?.as_slice() {
        &[r, g, b] => Ok([r, g, b]),
        _ => Err(format!("color {s:?} must be RRGGBB")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tavo_core::{ButtonBinding, DeviceId};

    fn battery(percent: Option<u8>) -> Battery {
        Battery {
            millivolts: 4126,
            status: ChargeStatus::Discharging,
            critical: false,
            percent,
        }
    }

    #[test]
    fn battery_text() {
        assert_eq!(
            render_battery(&battery(Some(96))),
            "voltage: 4126 mV\nstatus: discharging\ncharge: 96%\n"
        );
        assert!(render_battery(&battery(None)).ends_with("charge: unknown (no curve yet)\n"));
    }

    #[test]
    fn profile_text() {
        let p = OnboardProfile {
            sector: 1,
            name: "Default".into(),
            report_rate_hz: 1000,
            dpi_stages: vec![400, 1200, 2400, 2600, 2900],
            default_stage: 1,
            shift_stage: 0,
            buttons: vec![ButtonBinding {
                button: 9,
                binding: Binding::Macro {
                    sector: 6,
                    offset: 0,
                },
            }],
            crc_ok: true,
        };
        let text = render_profile(&p);
        assert!(
            text.contains("DPI stages: 400 / 1200 / 2400 / 2600 / 2900"),
            "{text}"
        );
        assert!(text.contains("G9: macro at sector 6, offset 0"), "{text}");
        assert!(text.contains("default stage: 2\n") && text.contains("shift stage: 1\n"));
    }

    #[test]
    fn devices_text() {
        let r = DevicesReply {
            ghub_running: true,
            devices: vec![],
        };
        assert!(render_devices(&r).starts_with("G HUB is running"));
        let d = DeviceInfo {
            id: DeviceId::new(0x046d, 0xc539, 1),
            name: "G502".into(),
            link: Link::Wired,
            protocol: (4, 2),
            capabilities: Capabilities {
                dpi: None,
                report_rates_hz: vec![125, 1000],
                lighting: vec![],
                onboard_profiles: true,
                buttons: Some(11),
                battery: true,
            },
        };
        let text = render_devices(&DevicesReply {
            ghub_running: false,
            devices: vec![d],
        });
        assert!(text.starts_with("046d:c539/1  G502"), "{text}");
        assert!(text.contains("report rates: 125, 1000 Hz"));
    }

    fn reply(ghub_running: bool, ids: &[&str]) -> DevicesReply {
        DevicesReply {
            ghub_running,
            devices: ids
                .iter()
                .map(|id| DeviceInfo {
                    id: DeviceId(id.to_string()),
                    name: "G502".into(),
                    link: Link::Wired,
                    protocol: (4, 2),
                    capabilities: Capabilities {
                        dpi: None,
                        report_rates_hz: vec![],
                        lighting: vec![],
                        onboard_profiles: true,
                        buttons: None,
                        battery: true,
                    },
                })
                .collect(),
        }
    }

    #[test]
    fn device_choice() {
        let a = "046d:c539/1";
        assert_eq!(
            pick_device(&reply(true, &[]), None),
            Err(GHUB_RUNNING.to_owned())
        );
        assert_eq!(
            pick_device(&reply(true, &[a]), Some(a)),
            Err(GHUB_RUNNING.to_owned())
        );
        assert!(
            pick_device(&reply(false, &[]), None)
                .unwrap_err()
                .contains("asleep")
        );
        assert_eq!(
            pick_device(&reply(false, &[a]), None),
            Ok(DeviceId(a.into()))
        );
        assert_eq!(
            pick_device(&reply(false, &[a]), Some(a)),
            Ok(DeviceId(a.into()))
        );
        assert!(
            pick_device(&reply(false, &[a]), Some("x"))
                .unwrap_err()
                .contains("no device x")
        );
        assert!(
            pick_device(&reply(false, &[a, "b"]), None)
                .unwrap_err()
                .contains("--device")
        );
    }

    #[test]
    fn errors_and_parsing() {
        assert_eq!(
            friendly_error(-32007, "x"),
            "mouse is asleep or switched off"
        );
        assert!(friendly_error(-32008, "x").contains("quit it"));
        assert_eq!(friendly_error(-32003, "boom"), "boom");
        assert_eq!(parse_hex("0x80ff").unwrap(), [0x80, 0xff]);
        assert!(parse_hex("abc").is_err());
        assert!(parse_hex("zz").is_err());
        assert_eq!(parse_color("#ff8000").unwrap(), [255, 128, 0]);
        assert!(parse_color("ff80").is_err());
    }
}
