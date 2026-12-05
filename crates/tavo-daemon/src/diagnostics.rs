//! The report `daemon.diagnostics` gives. People paste it into bug reports, so it's built from an
//! allowlist: counts, switches and what the hardware says about itself. Never a path, a profile's
//! name or id, an app, or any text from a config file.

use std::fmt::Write as _;

use tavo_core::config::ProfileId;
use tavo_core::{Battery, DeviceInfo};
use tavo_ipc::{ConfigSeverity, ConfigStatus, PROTOCOL_VERSION};

use crate::config::Config;

pub struct Report<'a> {
    pub uptime_secs: u64,
    pub elevated: bool,
    pub ghub_running: bool,
    pub devices: &'a [(DeviceInfo, Option<Battery>)],
    pub config: &'a Config,
    pub status: &'a ConfigStatus,
}

pub fn report(r: &Report<'_>) -> String {
    let mut out = format!(
        "tavod {} (protocol {PROTOCOL_VERSION})\n",
        env!("CARGO_PKG_VERSION")
    );
    // writing to a String can't fail
    let _ = writeln!(out, "uptime: {} s", r.uptime_secs);
    let _ = writeln!(out, "administrator: {}", r.elevated);
    let _ = writeln!(out, "G HUB running: {}", r.ghub_running);
    let _ = writeln!(out, "devices: {}", r.devices.len());
    for (info, battery) in r.devices {
        let link = format!("{:?}", info.link);
        let battery = battery.as_ref().map_or_else(
            || "no reading".to_owned(),
            |b| format!("{} mV, {:?}", b.millivolts, b.status),
        );
        let _ = writeln!(out, "  {} ({link}): {battery}", info.name);
    }
    let config = r.config;
    let default = ProfileId::default_id();
    let onboard = (config.profiles.iter())
        .filter(|(id, p)| **id == default || p.onboard.is_some())
        .count();
    let _ = writeln!(
        out,
        "profiles: {} ({onboard} on board)",
        config.profiles.len()
    );
    let diagnostics = || r.status.files.iter().flat_map(|f| &f.diagnostics);
    let errors = diagnostics()
        .filter(|d| d.severity == ConfigSeverity::Error)
        .count();
    let _ = writeln!(
        out,
        "config: {} files, {errors} errors, {} warnings, {} other problems",
        r.status.files.len(),
        diagnostics().count() - errors,
        r.status.problems.len()
    );
    let (app, daemon) = (&config.settings.app, &config.settings.daemon);
    let _ = writeln!(
        out,
        "auto switch: {}, pinned: {}, lighting lock: {}",
        app.auto_switch,
        app.pinned.is_some(),
        app.lighting_lock.is_some()
    );
    let _ = writeln!(
        out,
        "switch delay: {} ms, never switch: {} apps, DPI on switch: {:?}",
        daemon.switch_delay_ms,
        daemon.never_switch_apps.len(),
        daemon.dpi_on_switch
    );
    let _ = writeln!(
        out,
        "battery poll: {} min, backups: every {} min, keep {}, log level: {}",
        daemon.battery_poll_minutes, daemon.backup_minutes, daemon.backup_keep, daemon.log_level
    );
    out
}
