//! Pure output formatting and input parsing for the CLI.

use std::collections::BTreeSet;
use tavo_core::PRODUCT_NAME;
use tavo_core::config::{
    ActiveProfile, ActiveReason, ProfileId, ProfileProblem, Route, action_text,
};
use tavo_core::{
    Battery, Binding, Capabilities, ChargeStatus, DeviceId, DeviceInfo, LightingEffect, Link,
    OnboardProfile, ProfileSlot, ZoneLocation,
};
use tavo_core::{DeviceKind, Lighting, Presence};
use tavo_ipc::{
    ConfigSeverity, ConfigStatus, DaemonInfo, DeviceEntry, DevicesReply, ErrorCode, OnboardState,
    ProfileReply, ProfileSummary, ProfilesReply, SaveReply,
};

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
    if !r.devices.iter().any(is_mouse) && !r.ghub_running {
        out.push_str(NO_DEVICES);
        out.push('\n');
    }
    for d in &r.devices {
        let state = match d.presence {
            Presence::Connected => "",
            Presence::Asleep => "  asleep",
            Presence::Offline { .. } => "  offline",
        };
        match d.kind {
            DeviceKind::Mouse => {
                let text = render_device(&d.info);
                let (head, rest) = text.split_once('\n').unwrap_or((&text, ""));
                out.push_str(&format!("{head}{state}\n{rest}"));
            }
            kind => out.push_str(&format!(
                "{}  {}  ({kind:?}, left alone){state}\n",
                d.info.id.0, d.info.name
            )),
        }
    }
    out
}

/// A mouse that can still be asked things.
pub fn is_mouse(d: &DeviceEntry) -> bool {
    d.kind == DeviceKind::Mouse && !matches!(d.presence, Presence::Offline { .. })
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
            .find(|d| d.info.id.0 == w)
            .map(|d| d.info.id.clone())
            .ok_or_else(|| format!("no device {w}; see `tavo devices`"));
    }
    let mice: Vec<&DeviceId> = (r.devices.iter())
        .filter(|d| is_mouse(d))
        .map(|d| &d.info.id)
        .collect();
    match mice.as_slice() {
        [id] => Ok((*id).clone()),
        [] => Err(NO_DEVICES.to_owned()),
        [first, second, ..] => Err(format!(
            "more than one device ({}, {}, ...): pick one with --device ID",
            first.0, second.0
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

fn reason_text(r: ActiveReason) -> &'static str {
    match r {
        ActiveReason::Pinned => "pinned",
        ActiveReason::Manual => "manual",
        ActiveReason::App => "app",
        ActiveReason::Default => "default",
    }
}

/// What `tavo profile use` prints: the profile now active and why, so a pin that wins shows.
pub fn render_active(a: &ActiveProfile) -> String {
    let hint = match a.reason {
        ActiveReason::Pinned => "; `tavo profile unpin` to switch",
        _ => "",
    };
    format!("active profile: {} ({}{hint})", a.id, reason_text(a.reason))
}

/// The app link `tavo profile link` and `unlink` send for `path`. A trailing `"` is what Windows
/// PowerShell 5.1 and cmd make of a quoted folder's `\"`, so it goes back to `\`; an existing
/// folder (by `is_dir`) gets its `\`; a relative path is refused, as links match an exe name or a
/// full path.
pub fn app_link(path: &str, is_dir: impl Fn(&str) -> bool) -> Result<String, String> {
    let mut link = match path.strip_suffix('"') {
        Some(p) => format!("{p}\\"),
        None => path.to_owned(),
    };
    if !link.contains(['\\', '/']) {
        return Ok(link);
    }
    let b = link.as_bytes();
    let drive =
        b.len() > 2 && b[0].is_ascii_alphabetic() && b[1] == b':' && matches!(b[2], b'\\' | b'/');
    if !drive && !link.starts_with(r"\\") {
        return Err(format!(
            "{path} is a relative path: give the full path (C:\\...) or just the exe name"
        ));
    }
    if !link.ends_with(['\\', '/']) && is_dir(&link) {
        link.push('\\');
    }
    Ok(link)
}

/// The links `tavo profile unlink` tries, in order: `path` as `app_link` makes it, then as given,
/// for links saved before the CLI fixed paths up (a trailing `"`, a folder without its `\`).
pub fn unlink_candidates(path: &str, is_dir: impl Fn(&str) -> bool) -> Vec<String> {
    let mut out: Vec<String> = app_link(path, is_dir).into_iter().collect();
    if !out.iter().any(|l| l == path) {
        out.push(path.to_owned());
    }
    out
}

/// A profile's parent as the tree sees it: `default` when none is set or the parent doesn't exist,
/// none for `default` and for a standalone profile (a root of its own).
fn tree_parent<'a>(reply: &'a ProfilesReply, p: &'a ProfileSummary) -> Option<&'a ProfileId> {
    let default = ProfileId::default_id();
    if p.id == default || p.standalone {
        return None;
    }
    p.parent
        .as_ref()
        .filter(|id| **id != p.id && reply.profiles.iter().any(|q| q.id == **id))
        .or_else(|| {
            reply
                .profiles
                .iter()
                .find(|q| q.id == default)
                .map(|q| &q.id)
        })
}

/// The profiles as a tree from `default` (and from each standalone profile), two spaces per level, `*` before the active one.
/// `filter` keeps profiles whose id, name or an app contains it (ignoring case), and their parents.
pub fn render_profile_tree(reply: &ProfilesReply, filter: Option<&str>) -> String {
    let needle = filter.map(str::to_lowercase);
    let matches = |p: &ProfileSummary| {
        needle.as_ref().is_none_or(|n| {
            p.id.as_str().contains(n.as_str())
                || p.name.to_lowercase().contains(n.as_str())
                || (p.apps.iter().chain(&p.running_apps))
                    .any(|a| a.to_lowercase().contains(n.as_str()))
        })
    };
    let mut keep: BTreeSet<&ProfileId> = BTreeSet::new();
    for p in reply.profiles.iter().filter(|p| matches(p)) {
        let mut cur = Some(p);
        while let Some(c) = cur.filter(|c| keep.insert(&c.id)) {
            cur = tree_parent(reply, c).and_then(|id| reply.profiles.iter().find(|q| q.id == *id));
        }
    }
    let mut out = String::new();
    let mut seen: BTreeSet<&ProfileId> = BTreeSet::new();
    // Profiles in a parent cycle have no path from `default`; they are listed as extra roots.
    let roots = reply
        .profiles
        .iter()
        .filter(|p| tree_parent(reply, p).is_none());
    let cyclic = reply
        .profiles
        .iter()
        .filter(|p| tree_parent(reply, p).is_some());
    for root in roots.chain(cyclic) {
        write_subtree(reply, root, 0, &keep, &mut seen, &mut out);
    }
    out
}

fn write_subtree<'a>(
    reply: &'a ProfilesReply,
    p: &'a ProfileSummary,
    depth: usize,
    keep: &BTreeSet<&ProfileId>,
    seen: &mut BTreeSet<&'a ProfileId>,
    out: &mut String,
) {
    if !keep.contains(&p.id) || !seen.insert(&p.id) {
        return;
    }
    let marker = if reply.active.id == p.id {
        format!("* ({}) ", reason_text(reply.active.reason))
    } else {
        String::new()
    };
    let running = p.running_apps.iter().map(|a| format!("{a} (running)"));
    let links: Vec<_> = p.apps.iter().cloned().chain(running).collect();
    let apps = if links.is_empty() {
        String::new()
    } else {
        format!("  [{}]", links.join(", "))
    };
    let slot = match p.onboard {
        Some(s) if s.state == OnboardState::OutOfDate => {
            format!("  [slot {}, out of date]", s.slot)
        }
        Some(s) => format!("  [slot {}]", s.slot),
        None => String::new(),
    };
    out.push_str(&format!(
        "{}{marker}{}  {}{slot}{apps}\n",
        "  ".repeat(depth),
        p.id,
        p.name
    ));
    for child in reply
        .profiles
        .iter()
        .filter(|c| tree_parent(reply, c) == Some(&p.id))
    {
        write_subtree(reply, child, depth + 1, keep, seen, out);
    }
}

/// What `tavo profile save` prints: the sectors written, their backups, then the warnings.
pub fn render_save(r: &SaveReply) -> String {
    let sectors: Vec<String> = r.sectors.iter().map(u16::to_string).collect();
    let mut out = format!("wrote sectors {}\n", sectors.join(", "));
    for b in &r.backups {
        out.push_str(&format!("backup: {b}\n"));
    }
    for w in &r.warnings {
        out.push_str(&format!("warning: {w}\n"));
    }
    out
}

/// What a slot holds against what saving would write, one indented line each. Nothing for a slot
/// that matches: the slot line says it is saved.
fn render_diff(d: &tavo_core::OnboardDiff) -> String {
    let mut out = String::new();
    if let Some(why) = &d.cannot_compare {
        out.push_str(&format!("  can't compare with the mouse: {why}\n"));
    }
    for r in &d.rows {
        let (setting, profile, mouse) = (&r.setting, &r.profile, &r.mouse);
        out.push_str(&format!(
            "  {setting}: {profile} (profile) / {mouse} (mouse)\n"
        ));
    }
    if !d.rows.is_empty() && d.matching > 0 {
        let (n, noun) = match d.matching {
            1 => (1, "setting matches"),
            n => (n, "settings match"),
        };
        out.push_str(&format!("  {n} more {noun}\n"));
    }
    if d.unread_bytes_differ && d.cannot_compare.is_none() && d.rows.is_empty() {
        out.push_str(&format!("  differs in bytes {PRODUCT_NAME} doesn't read\n"));
    }
    for line in &d.not_stored {
        out.push_str(&format!("  not stored: {line}\n"));
    }
    out
}

/// A profile's settings per mouse model, after its on-board slot if it has one. Inherited values
/// end in `(from ID)` (dimmed when `color`); buttons end in how they run: `(native)`,
/// `(software)` or `(not on-board)`.
pub fn render_resolved(reply: &ProfileReply, color: bool) -> String {
    let r = &reply.resolved;
    let inherits: Vec<&str> = r.chain.iter().skip(1).map(ProfileId::as_str).collect();
    let inherits = match inherits.is_empty() {
        true => "nothing".to_owned(),
        false => inherits.join(" > "),
    };
    let mut out = format!("profile {} (inherits: {inherits})\n", r.profile);
    if let Some(s) = reply.onboard {
        let state = match s.state {
            OnboardState::Saved => " (saved on the mouse)",
            OnboardState::OutOfDate => " (out of date on the mouse)",
            OnboardState::Unknown => "",
        };
        out.push_str(&format!("on-board slot {}{state}\n", s.slot));
        if let Some(diff) = &reply.onboard_diff {
            out.push_str(&render_diff(diff));
        }
    }
    let line = |out: &mut String, text: String, from: &ProfileId, tail: &str| {
        let mut s = format!("  {text}");
        let inherited = *from != r.profile;
        if inherited {
            s.push_str(&format!(" (from {from})"));
        }
        s.push_str(tail);
        if inherited && color {
            s = format!("\x1b[2m{s}\x1b[0m");
        }
        out.push_str(&s);
        out.push('\n');
    };
    for (model, m) in &r.mice {
        out.push_str(&format!("{model}:\n"));
        for (n, s) in &m.stages {
            line(&mut out, format!("  stage {n}: {}", s.value), &s.from, "");
        }
        if let Some(s) = &m.default_stage {
            line(
                &mut out,
                format!("  default stage: {}", s.value),
                &s.from,
                "",
            );
        }
        if let Some(s) = &m.shift {
            line(&mut out, format!("  shift: {}", s.value), &s.from, "");
        }
        if let Some(s) = &m.report_rate {
            line(&mut out, format!("  report rate: {}", s.value), &s.from, "");
        }
        if let Some(s) = &m.lighting_off {
            let v = if s.value { "disabled" } else { "enabled" };
            line(&mut out, format!("  lighting: {v}"), &s.from, "");
        }
        for (zone, s) in &m.lighting {
            let v = match &s.value {
                Lighting::Off => "off".to_owned(),
                Lighting::Fixed {
                    rgb,
                    brightness: 100,
                } => to_hex(rgb),
                Lighting::Fixed { rgb, brightness } => format!("{} {brightness}%", to_hex(rgb)),
                Lighting::Cycle {
                    period_ms,
                    brightness,
                } => format!("cycle {period_ms} ms {brightness}%"),
                Lighting::Breathing {
                    rgb,
                    period_ms,
                    brightness,
                } => format!("breathing {} {period_ms} ms {brightness}%", to_hex(rgb)),
            };
            line(&mut out, format!("  lighting {zone}: {v}"), &s.from, "");
        }
        let routes = reply.routes.get(model);
        for (set, prefix, label) in [
            (&m.buttons, "", "button"),
            (&m.gshift, "gshift.", "G-Shift button"),
        ] {
            for (button, s) in set {
                let route = match routes.and_then(|r| r.get(&format!("{prefix}{button}"))) {
                    Some(Route::Native) => " (native)",
                    Some(Route::Software) => " (software)",
                    Some(Route::NotOnboard) => " (not on-board)",
                    None => "",
                };
                line(
                    &mut out,
                    format!("  {label} {button}: {}", action_text(&s.value)),
                    &s.from,
                    route,
                );
            }
        }
    }
    for p in &r.problems {
        out.push_str(&format!("problem: {}\n", problem_text(p)));
    }
    out
}

fn problem_text(p: &ProfileProblem) -> String {
    match p {
        ProfileProblem::MissingParent { profile, parent } => {
            format!("parent '{parent}' of {profile} is missing")
        }
        ProfileProblem::Cycle { profile } => {
            format!("the parent of {profile} closes a parent cycle")
        }
        ProfileProblem::MissingDefault => "the default profile is missing".to_owned(),
        ProfileProblem::DuplicateLink { profile, app } => {
            format!("{profile} repeats the app link {app}, which another profile has first")
        }
        ProfileProblem::MissingPinned { profile } => {
            format!("pinned profile '{profile}' is missing")
        }
        ProfileProblem::MissingLightingLock { profile } => {
            format!("lighting lock profile '{profile}' is missing")
        }
        ProfileProblem::UnsupportedZone {
            profile,
            mouse,
            zone,
        } => {
            format!("{profile} sets lighting zone {zone}, which {mouse} doesn't have")
        }
        ProfileProblem::UnsupportedEffect {
            profile,
            mouse,
            zone,
            effect,
        } => {
            format!("{profile} sets {effect:?} on zone {zone}, which can't be sent to {mouse}")
        }
        ProfileProblem::UnsupportedDpi {
            profile,
            mouse,
            dpi,
        } => {
            format!("{profile} sets {dpi} DPI, which {mouse} can't take")
        }
        ProfileProblem::StagesNotAscending { profile, mouse } => {
            format!("{profile}'s DPI stages for {mouse} don't rise with their number")
        }
        ProfileProblem::MissingMacro {
            profile,
            button,
            name,
            ..
        } => format!("{profile} binds {button} to macro {name}, which doesn't exist"),
        ProfileProblem::GShiftInGShift {
            profile, button, ..
        } => format!("{profile} binds {button} to G-Shift while G-Shift is held"),
        ProfileProblem::NoLeftClick { profile, .. } => format!(
            "none of G1 to G5 would be left click in {profile}, so its buttons are its parent's"
        ),
        ProfileProblem::DuplicateSlot { profile, slot } => {
            format!("{profile} has onboard slot {slot}, which another profile has first")
        }
        ProfileProblem::OnboardOnDefault => {
            "default is the host-mode profile and has no onboard slot".to_owned()
        }
        ProfileProblem::ToggleWithoutStop { profile, name } => {
            format!("no button stops the toggle macro {name} in {profile}")
        }
        ProfileProblem::NotOnboard {
            profile,
            button,
            why,
            ..
        } => format!("{profile}: {button} can't be saved on the mouse: {why}"),
        ProfileProblem::FirmwareMacroButton { button, .. } => {
            format!(
                "{button} runs a macro stored in the mouse, which {PRODUCT_NAME} doesn't manage"
            )
        }
    }
}

/// The `daemon status` line, plus the admin hint when the daemon isn't elevated.
pub fn render_daemon_info(i: &DaemonInfo) -> String {
    let mut out = format!(
        "tavod {} running (pid {}, up {}s, protocol {})\nadmin: {}\n",
        i.version,
        i.pid,
        i.uptime_secs,
        i.protocol_version,
        if i.elevated { "yes" } else { "no" }
    );
    if !i.elevated {
        out.push_str(NOT_ADMIN_HINT);
    }
    out
}

pub const NOT_ADMIN_HINT: &str =
    "typing won't reach apps running as admin; run `tavo daemon autostart on`\n";

/// `file:line:column: severity: message` per diagnostic, and the problems with no position first.
pub fn render_problems(s: &ConfigStatus) -> String {
    let mut out = String::new();
    for p in &s.problems {
        out.push_str(&format!("{}: {p}\n", s.config_dir));
    }
    for f in &s.files {
        for d in &f.diagnostics {
            let sev = match d.severity {
                ConfigSeverity::Error => "error",
                ConfigSeverity::Warning => "warning",
            };
            out.push_str(&format!(
                "{}:{}:{}: {sev}: {}\n",
                f.path, d.line, d.column, d.message
            ));
        }
    }
    out
}

/// Whether anything is an error: a problem with no position, or an error diagnostic.
pub fn has_errors(s: &ConfigStatus) -> bool {
    !s.problems.is_empty()
        || (s.files.iter()).any(|f| {
            f.diagnostics
                .iter()
                .any(|d| d.severity == ConfigSeverity::Error)
        })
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
    use tavo_core::config::ActiveProfile;
    use tavo_core::{ButtonBinding, DeviceId};
    use tavo_ipc::{ConfigDiagnostic, ConfigFileStatus};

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
            ghub_restarted: false,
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
            ghub_restarted: false,
            devices: vec![mouse(d)],
        });
        assert!(text.starts_with("046d:c539/1  G502"), "{text}");
        assert!(text.contains("report rates: 125, 1000 Hz"));
    }

    fn mouse(info: DeviceInfo) -> DeviceEntry {
        DeviceEntry {
            info,
            kind: DeviceKind::Mouse,
            presence: Presence::Connected,
        }
    }

    fn reply(ghub_running: bool, ids: &[&str]) -> DevicesReply {
        DevicesReply {
            ghub_running,
            ghub_restarted: false,
            devices: ids
                .iter()
                .map(|id| {
                    mouse(DeviceInfo {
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

    fn summary(id: &str, parent: Option<&str>, apps: &[&str]) -> ProfileSummary {
        ProfileSummary {
            id: ProfileId::new(id).unwrap(),
            name: id.to_uppercase(),
            parent: parent.map(|p| ProfileId::new(p).unwrap()),
            standalone: false,
            apps: apps.iter().map(|a| a.to_string()).collect(),
            running_apps: Vec::new(),
            auto_switch: true,
            onboard: None,
        }
    }

    fn profiles() -> ProfilesReply {
        ProfilesReply {
            profiles: vec![
                summary("cs2", Some("fps"), &["cs2.exe"]),
                summary("default", None, &[]),
                summary("fps", None, &[]),
                summary("other", None, &["notepad.exe"]),
            ],
            active: ActiveProfile {
                id: ProfileId::new("cs2").unwrap(),
                reason: ActiveReason::App,
            },
            settings: Default::default(),
            history: Default::default(),
        }
    }

    #[test]
    fn tree_marks_active_and_indents() {
        assert_eq!(
            render_profile_tree(&profiles(), None),
            "default  DEFAULT\n  fps  FPS\n    * (app) cs2  CS2  [cs2.exe]\n  other  OTHER  [notepad.exe]\n"
        );
    }

    #[test]
    fn a_standalone_profile_is_a_root_of_its_own() {
        let mut reply = profiles();
        for p in &mut reply.profiles {
            p.standalone = p.id.as_str() == "fps";
        }
        let tree = render_profile_tree(&reply, None);
        let lines: Vec<_> = tree
            .lines()
            .map(|l| l.trim_start_matches(['*', ' ']))
            .collect();
        let indent = |name: &str| {
            let line = tree.lines().find(|l| l.contains(name)).unwrap();
            line.len() - line.trim_start().len()
        };
        assert_eq!(indent("FPS"), 0, "{lines:?}");
        assert_eq!(indent("CS2"), 2, "{lines:?}");
    }

    #[test]
    fn tree_marks_onboard_slots() {
        let mut reply = profiles();
        let status = |slot, state| {
            let saved_at = None;
            Some(tavo_ipc::OnboardStatus {
                slot,
                state,
                saved_at,
            })
        };
        reply.profiles[1].onboard = status(1, OnboardState::Unknown);
        reply.profiles[2].onboard = status(3, OnboardState::OutOfDate);
        let text = render_profile_tree(&reply, None);
        assert!(text.starts_with("default  DEFAULT  [slot 1]\n"), "{text}");
        assert!(
            text.contains("  fps  FPS  [slot 3, out of date]\n"),
            "{text}"
        );
    }

    #[test]
    fn save_text() {
        let reply = SaveReply {
            sectors: vec![7, 2, 0],
            backups: vec!["C:/b/7.hex".into()],
            warnings: vec!["g9 runs a macro".into()],
        };
        assert_eq!(
            render_save(&reply),
            "wrote sectors 7, 2, 0\nbackup: C:/b/7.hex\nwarning: g9 runs a macro\n"
        );
    }

    #[test]
    fn filter_keeps_ancestors() {
        let text = render_profile_tree(&profiles(), Some("CS2.EXE"));
        let ids: Vec<&str> = text
            .lines()
            .map(|l| l.split_whitespace().next().unwrap())
            .collect();
        assert_eq!(ids, ["default", "fps", "*"], "{text}");
        assert!(!text.contains("other"));
    }

    fn sourced<T>(value: T, from: &str) -> tavo_core::config::Sourced<T> {
        tavo_core::config::Sourced {
            value,
            from: ProfileId::new(from).unwrap(),
        }
    }

    #[test]
    fn resolved_marks_inherited_and_routes() {
        let mut m = tavo_core::config::ResolvedMouse::default();
        m.stages.insert(1, sourced(400, "default"));
        m.stages.insert(2, sourced(800, "default"));
        m.default_stage = Some(sourced(2, "fps"));
        m.report_rate = Some(sourced(1000, "fps"));
        let copy = tavo_core::config::parse_combo("ctrl+c").unwrap();
        m.buttons.insert(
            "g4".to_owned(),
            sourced(tavo_core::config::ButtonAction::Key(copy), "fps"),
        );
        let paste = tavo_core::config::parse_combo("ctrl+v").unwrap();
        m.gshift.insert(
            "g4".to_owned(),
            sourced(tavo_core::config::ButtonAction::Key(paste), "fps"),
        );
        let resolved = tavo_core::config::Resolved {
            profile: ProfileId::new("fps").unwrap(),
            chain: vec![ProfileId::new("fps").unwrap(), ProfileId::default_id()],
            mice: [("g502-lightspeed".to_owned(), m)].into(),
            macros: Default::default(),
            onboard: None,
            problems: vec![],
        };
        let routes = [
            ("g4".to_owned(), Route::Software),
            ("gshift.g4".to_owned(), Route::Software),
        ]
        .into();
        let r = ProfileReply {
            resolved,
            routes: [("g502-lightspeed".to_owned(), routes)].into(),
            onboard: None,
            mouse_defaults: Default::default(),
            factory_defaults: Default::default(),
            unlocked_lighting: Default::default(),
            onboard_diff: None,
        };
        let plain = render_resolved(&r, false);
        assert!(plain.contains("stage 1: 400 (from default)\n"), "{plain}");
        assert!(plain.contains("report rate: 1000\n"), "{plain}");
        assert!(
            plain.contains("button g4: key = \"ctrl+c\" (software)\n"),
            "{plain}"
        );
        assert!(
            plain.contains(
                "button g4: key = \"ctrl+c\" (software)\n    G-Shift button g4: key = \"ctrl+v\" (software)\n"
            ),
            "{plain}"
        );
        assert!(!plain.contains("not applied"), "{plain}");
        assert!(!plain.contains("on-board slot"), "{plain}");
        assert!(!plain.contains('\x1b'));
        assert!(render_resolved(&r, true).contains("\x1b[2m"));
        let mut onboard = r.clone();
        onboard.onboard = Some(tavo_ipc::OnboardStatus {
            slot: 3,
            state: OnboardState::OutOfDate,
            saved_at: None,
        });
        let routes = onboard.routes.get_mut("g502-lightspeed").unwrap();
        routes.insert("g4".to_owned(), Route::NotOnboard);
        let text = render_resolved(&onboard, false);
        assert!(
            text.contains("\non-board slot 3 (out of date on the mouse)\n"),
            "{text}"
        );
        assert!(text.contains("(not on-board)\n"), "{text}");
        let mut bad = r.clone();
        bad.resolved.problems = vec![ProfileProblem::MissingParent {
            profile: ProfileId::new("cs2").unwrap(),
            parent: ProfileId::new("gone").unwrap(),
        }];
        assert!(
            render_resolved(&bad, false).ends_with("problem: parent 'gone' of cs2 is missing\n")
        );
        bad.resolved.problems = vec![ProfileProblem::MissingMacro {
            profile: ProfileId::new("cs2").unwrap(),
            mouse: "g502-lightspeed".to_owned(),
            button: "g4".to_owned(),
            gshift: false,
            name: "spam".to_owned(),
        }];
        assert!(
            render_resolved(&bad, false)
                .ends_with("problem: cs2 binds g4 to macro spam, which doesn't exist\n")
        );
    }

    #[test]
    fn active_text_shows_the_reason() {
        let a = |id: &str, reason| ActiveProfile {
            id: ProfileId::new(id).unwrap(),
            reason,
        };
        assert_eq!(
            render_active(&a("cs2", ActiveReason::Manual)),
            "active profile: cs2 (manual)"
        );
        let pinned = render_active(&a("chill", ActiveReason::Pinned));
        assert!(
            pinned.starts_with("active profile: chill (pinned"),
            "{pinned}"
        );
        assert!(pinned.contains("unpin"), "{pinned}");
    }

    #[test]
    fn app_links() {
        let no_dir = |_: &str| false;
        let ok = |path: &str, is_dir: bool| app_link(path, |_| is_dir).unwrap();
        // PowerShell 5.1 turns "C:\Games\Offensive\" into C:\Games\Offensive"
        assert_eq!(ok(r#"C:\Games\Offensive""#, false), r"C:\Games\Offensive\");
        assert_eq!(ok(r"C:\Games\Steam", true), r"C:\Games\Steam\");
        assert_eq!(ok(r"C:\Games\Steam\", true), r"C:\Games\Steam\");
        assert_eq!(ok(r"C:\Games\cs2.exe", false), r"C:\Games\cs2.exe");
        assert_eq!(ok(r"\\nas\games\x.exe", false), r"\\nas\games\x.exe");
        assert_eq!(ok("cs2.exe", false), "cs2.exe");
        for relative in [
            r"games\cs2.exe",
            r"\games\cs2.exe",
            "./cs2.exe",
            r"C:games\x.exe",
        ] {
            assert!(app_link(relative, no_dir).is_err(), "{relative}");
        }
    }

    #[test]
    fn unlink_tries_the_path_as_given_too() {
        let tries = |path: &str, is_dir: bool| unlink_candidates(path, |_| is_dir);
        assert_eq!(
            tries(r#"C:\Games\Offensive""#, false),
            [r"C:\Games\Offensive\", r#"C:\Games\Offensive""#]
        );
        assert_eq!(
            tries(r"C:\Games\Steam", true),
            [r"C:\Games\Steam\", r"C:\Games\Steam"]
        );
        assert_eq!(tries("cs2.exe", false), ["cs2.exe"]);
        assert_eq!(tries(r"games\cs2.exe", false), [r"games\cs2.exe"]);
    }

    #[test]
    fn daemon_info_shows_admin_and_hint() {
        let mut i = DaemonInfo {
            version: "1".into(),
            protocol_version: "0.1".into(),
            pid: 7,
            uptime_secs: 3,
            elevated: false,
        };
        let text = render_daemon_info(&i);
        assert!(text.contains("admin: no\n"), "{text}");
        assert!(text.ends_with(NOT_ADMIN_HINT), "{text}");
        i.elevated = true;
        let text = render_daemon_info(&i);
        assert!(
            text.contains("admin: yes\n") && !text.contains("typing"),
            "{text}"
        );
    }

    #[test]
    fn has_errors_counts_unlocated_problems() {
        let mut s = ConfigStatus {
            config_dir: "C:/cfg".into(),
            problems: vec![],
            files: vec![],
        };
        assert!(!has_errors(&s));
        s.problems.push("missing folder".into());
        assert!(has_errors(&s));
    }

    #[test]
    fn problems_format() {
        let s = ConfigStatus {
            config_dir: "C:/cfg".into(),
            problems: vec!["missing folder".into()],
            files: vec![ConfigFileStatus {
                path: "C:/cfg/settings.toml".into(),
                diagnostics: vec![ConfigDiagnostic {
                    severity: ConfigSeverity::Error,
                    line: 3,
                    column: 7,
                    path: String::new(),
                    message: "bad".into(),
                }],
                edits_refused: true,
                unsaved_changes: false,
            }],
        };
        assert_eq!(
            render_problems(&s),
            "C:/cfg: missing folder\nC:/cfg/settings.toml:3:7: error: bad\n"
        );
        assert!(has_errors(&s));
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

    /// A reply for slot 3, out of date, with `diff`.
    fn slot_reply(diff: Option<tavo_core::OnboardDiff>) -> ProfileReply {
        let resolved = tavo_core::config::Resolved {
            profile: ProfileId::new("fps").unwrap(),
            chain: vec![ProfileId::new("fps").unwrap(), ProfileId::default_id()],
            mice: Default::default(),
            macros: Default::default(),
            onboard: None,
            problems: vec![],
        };
        ProfileReply {
            resolved,
            routes: Default::default(),
            onboard: Some(tavo_ipc::OnboardStatus {
                slot: 3,
                state: OnboardState::OutOfDate,
                saved_at: None,
            }),
            mouse_defaults: Default::default(),
            factory_defaults: Default::default(),
            unlocked_lighting: Default::default(),
            onboard_diff: diff,
        }
    }

    fn row(setting: &str, profile: &str, mouse: &str) -> tavo_core::DiffRow {
        tavo_core::DiffRow {
            setting: setting.into(),
            profile: profile.into(),
            mouse: mouse.into(),
        }
    }

    #[test]
    fn show_prints_the_diff_rows() {
        let diff = tavo_core::OnboardDiff {
            rows: vec![
                row("DPI stage 3", "1600", "1200"),
                row("G6 button", "Ctrl+V", "unset"),
            ],
            matching: 22,
            not_stored: vec!["G5: it would switch slots".into()],
            ..Default::default()
        };
        let text = render_resolved(&slot_reply(Some(diff)), false);
        let want = "on-board slot 3 (out of date on the mouse)\n  DPI stage 3: 1600 (profile) / 1200 (mouse)\n  G6 button: Ctrl+V (profile) / unset (mouse)\n  22 more settings match\n  not stored: G5: it would switch slots\n";
        assert!(text.contains(want), "{text}");
    }

    #[test]
    fn show_says_cannot_compare() {
        let diff = tavo_core::OnboardDiff {
            cannot_compare: Some("macro sector 6 failed its checksum".into()),
            ..Default::default()
        };
        let text = render_resolved(&slot_reply(Some(diff)), false);
        let want = "(out of date on the mouse)\n  can't compare with the mouse: macro sector 6 failed its checksum\n";
        assert!(text.contains(want), "{text}");
        assert!(!text.contains("matches"), "{text}");
    }

    #[test]
    fn show_says_unread_bytes() {
        let diff = tavo_core::OnboardDiff {
            unread_bytes_differ: true,
            matching: 24,
            ..Default::default()
        };
        let text = render_resolved(&slot_reply(Some(diff)), false);
        assert!(
            text.contains("\n  differs in bytes Tavo doesn't read\n"),
            "{text}"
        );
        assert!(!text.contains("matches"), "{text}");
    }

    #[test]
    fn show_says_one_more_setting_matches() {
        let diff = tavo_core::OnboardDiff {
            rows: vec![row("Report rate", "1000 Hz", "500 Hz")],
            matching: 1,
            ..Default::default()
        };
        let text = render_resolved(&slot_reply(Some(diff)), false);
        assert!(text.contains("\n  1 more setting matches\n"), "{text}");
    }

    #[test]
    fn show_prints_nothing_new_without_a_diff() {
        let text = render_resolved(&slot_reply(None), false);
        assert!(text.ends_with("(out of date on the mouse)\n"), "{text}");
    }
}
