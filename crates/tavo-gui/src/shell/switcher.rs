//! Which device switcher the shell shows, and how a device looks and reads in it.

use std::time::SystemTime;

use crate::model::{ChargeStatus, ago};
use crate::protocol::{BatteryReading, DeviceKind, DeviceState, DeviceSwitcher, Presence};
use crate::widgets::{BatteryLine, IconName, RailItem, Tone};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Switcher {
    /// The column of device icons left of the sidebar.
    Rail,
    /// The device block opens the list.
    Dropdown,
}

/// `devices` counts the offline ones too.
pub fn switcher_mode(setting: DeviceSwitcher, devices: usize) -> Switcher {
    match setting {
        DeviceSwitcher::Rail => Switcher::Rail,
        DeviceSwitcher::Dropdown => Switcher::Dropdown,
        DeviceSwitcher::Automatic if devices >= 2 => Switcher::Rail,
        DeviceSwitcher::Automatic => Switcher::Dropdown,
    }
}

/// Amber from the warning level down; red once the device says it is critical.
pub fn battery_tone(percent: u8, warn_at: u8, critical: bool) -> Tone {
    if critical {
        Tone::Bad
    } else if percent <= warn_at {
        Tone::Warn
    } else {
        Tone::Ok
    }
}

/// "4.02 V · read 3 min ago · not charging".
pub(super) fn battery_words(reading: &BatteryReading, now: SystemTime) -> String {
    let charge = match reading.battery.status {
        ChargeStatus::Discharging => "discharging",
        ChargeStatus::Charging => "charging",
        ChargeStatus::Full => "full",
        ChargeStatus::NotCharging => "not charging",
        ChargeStatus::Unknown => "charge state unknown",
    };
    format!(
        "{:.2} V · read {} · {charge}",
        f32::from(reading.battery.millivolts) / 1000.,
        ago(reading.read_at, now),
    )
}

/// The battery as last read; an offline device shows none. Dim while it sleeps. With no curve to
/// give a percentage (no G HUB copy, nothing learned yet), the voltage shows instead.
pub(crate) fn battery_line(device: &DeviceState, warn_at: u8) -> Option<BatteryLine> {
    if matches!(device.presence, Presence::Offline { .. }) {
        return None;
    }
    let battery = &device.battery.as_ref()?.battery;
    let line = match battery.percent {
        Some(percent) => {
            BatteryLine::new(percent, battery_tone(percent, warn_at, battery.critical))
        }
        None => {
            let tone = if battery.critical {
                Tone::Bad
            } else {
                Tone::Ok
            };
            BatteryLine::volts(battery.millivolts, tone)
        }
    };
    Some(line.dim(device.presence == Presence::Asleep))
}

pub(super) fn state_words(presence: Presence, now: SystemTime) -> String {
    match presence {
        Presence::Connected => "Connected".into(),
        Presence::Asleep => "Asleep".into(),
        Presence::Offline { last_seen } => format!("Offline · seen {}", ago(last_seen, now)),
    }
}

pub(super) fn kind_icon(kind: DeviceKind) -> IconName {
    match kind {
        DeviceKind::Mouse => IconName::Mouse,
        DeviceKind::Keyboard => IconName::Keyboard,
        DeviceKind::Headset => IconName::Headphones,
        DeviceKind::Other => IconName::Usb,
    }
}

/// One device in the rail or the dropdown.
pub(super) fn item(device: &DeviceState, selected: bool, warn_at: u8) -> RailItem {
    let item = RailItem::new(kind_icon(device.kind), device.info.name.clone())
        .selected(selected)
        .offline(matches!(device.presence, Presence::Offline { .. }))
        .state(state_words(device.presence, SystemTime::now()));
    match battery_line(device, warn_at) {
        Some(battery) => item.battery(battery),
        None => item,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::FakeDaemon;

    #[test]
    fn a_reading_without_a_percentage_shows_the_voltage() {
        let mut device = FakeDaemon::seeded().devices.remove(0);
        let reading = device
            .battery
            .as_mut()
            .expect("the seeded mouse has a reading");
        reading.battery.percent = None;
        reading.battery.millivolts = 3920;
        let line = battery_line(&device, 15).expect("a line");
        assert_eq!(line.label(), "3.92 V");
        reading_percent(&mut device, Some(80));
        assert_eq!(battery_line(&device, 15).expect("a line").label(), "80%");
    }

    fn reading_percent(device: &mut DeviceState, percent: Option<u8>) {
        device.battery.as_mut().unwrap().battery.percent = percent;
    }
}
