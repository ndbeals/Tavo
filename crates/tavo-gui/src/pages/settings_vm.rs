//! What the Settings page shows, as plain functions.

use std::time::SystemTime;

use jiff::Timestamp;
use jiff::tz::TimeZone;

use crate::protocol::Settings;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Section {
    General,
    Profiles,
    Devices,
    Files,
    Advanced,
}

/// A typed setting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Number {
    Wait,
    BatteryWarn,
    BackupEvery,
    BackupKeep,
}

pub const BATTERY_POLL_MINUTES: [u16; 4] = [1, 5, 15, 30];

pub const LOG_LEVELS: [&str; 6] = ["off", "error", "warn", "info", "debug", "trace"];

impl Section {
    pub fn title(self) -> &'static str {
        match self {
            Section::General => "General",
            Section::Profiles => "Profiles",
            Section::Devices => "Devices",
            Section::Files => "Files",
            Section::Advanced => "Advanced",
        }
    }
}

pub fn sections() -> [Section; 5] {
    [
        Section::General,
        Section::Profiles,
        Section::Devices,
        Section::Files,
        Section::Advanced,
    ]
}

/// A whole number from `min` to `max`; `None` for anything else, which keeps the old value.
pub fn parse_bounded(text: &str, min: u32, max: u32) -> Option<u32> {
    let value = text.trim().parse().ok();
    value.filter(|n| (min..=max).contains(n))
}

impl Number {
    pub const ALL: [Number; 4] = [
        Number::Wait,
        Number::BatteryWarn,
        Number::BackupEvery,
        Number::BackupKeep,
    ];

    pub fn bounds(self) -> (u32, u32) {
        match self {
            Number::Wait => (0, 5000),
            Number::BatteryWarn => (1, 50),
            Number::BackupEvery => (1, 1440),
            Number::BackupKeep => (1, 200),
        }
    }

    pub fn get(self, settings: &Settings) -> u32 {
        let daemon = &settings.daemon;
        match self {
            Number::Wait => daemon.switch_delay_ms,
            Number::BatteryWarn => daemon.battery_warn_percent.into(),
            Number::BackupEvery => daemon.backup_minutes.into(),
            Number::BackupKeep => daemon.backup_keep.into(),
        }
    }

    /// `value` is inside [`Number::bounds`], so it fits its field.
    pub fn set(self, settings: &mut Settings, value: u32) {
        let daemon = &mut settings.daemon;
        match self {
            Number::Wait => daemon.switch_delay_ms = value,
            Number::BatteryWarn => daemon.battery_warn_percent = value as u8,
            Number::BackupEvery => daemon.backup_minutes = value as u16,
            Number::BackupKeep => daemon.backup_keep = value as u16,
        }
    }
}

/// `2026-12-04 14:30`. A time jiff can't hold shows as 1970.
fn stamp_in(t: SystemTime, zone: &TimeZone) -> String {
    let at = Timestamp::try_from(t).unwrap_or(Timestamp::UNIX_EPOCH);
    zone.to_datetime(at).strftime("%Y-%m-%d %H:%M").to_string()
}

/// [`stamp_in`] the computer's time zone.
pub fn stamp(t: SystemTime) -> String {
    stamp_in(t, &TimeZone::system())
}

/// What a backup holds: "settings + 7 profiles".
pub fn holds(settings: bool, profiles: u32) -> String {
    let count = match profiles {
        0 => None,
        1 => Some("1 profile".to_owned()),
        n => Some(format!("{n} profiles")),
    };
    match (settings, count) {
        (true, Some(count)) => format!("settings + {count}"),
        (true, None) => "settings".into(),
        (false, count) => count.unwrap_or_else(|| "nothing".into()),
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, UNIX_EPOCH};

    use jiff::tz::TimeZone;

    use super::*;
    use crate::protocol::Settings;

    #[test]
    fn numbers_are_bounded() {
        assert_eq!(parse_bounded("200", 0, 5000), Some(200));
        assert_eq!(parse_bounded(" 0 ", 0, 5000), Some(0));
        for bad in ["", "  ", "abc", "-1", "1.5", "5001", "99999999999"] {
            assert_eq!(parse_bounded(bad, 0, 5000), None, "{bad:?}");
        }
        let bounds = Number::ALL.map(|n| n.bounds());
        assert_eq!(bounds, [(0, 5000), (1, 50), (1, 1440), (1, 200)]);
        for number in Number::ALL {
            let (min, max) = number.bounds();
            let mut settings = Settings::default();
            for value in [min, max] {
                number.set(&mut settings, value);
                assert_eq!(number.get(&settings), value, "{number:?}");
            }
        }
    }

    #[test]
    fn there_are_five_sections() {
        let titles = sections().map(Section::title);
        assert_eq!(
            titles,
            ["General", "Profiles", "Devices", "Files", "Advanced"]
        );
    }

    #[test]
    fn a_backup_says_when_and_what() {
        // 2026-12-04 14:30:59 UTC.
        let taken = UNIX_EPOCH + Duration::from_secs(1_796_394_659);
        assert_eq!(stamp_in(taken, &TimeZone::UTC), "2026-12-04 14:30");
        assert_eq!(holds(true, 7), "settings + 7 profiles");
        assert_eq!(holds(true, 0), "settings");
        assert_eq!(holds(false, 1), "1 profile");
    }
}
