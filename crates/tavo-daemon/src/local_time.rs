//! Times for people, in local time, formatted with jiff. Each function has an `_in` twin that
//! takes the zone, which is what the tests call.

use std::time::SystemTime;

use jiff::Timestamp;
use jiff::tz::TimeZone;

/// `30 Nov 14:25`. A time jiff can't hold shows as 1970.
pub fn short_in(t: SystemTime, zone: &TimeZone) -> String {
    let stamp = Timestamp::try_from(t).unwrap_or(Timestamp::UNIX_EPOCH);
    zone.to_datetime(stamp).strftime("%-d %b %H:%M").to_string()
}

/// `30 Nov 14:25` in the computer's time zone.
pub fn short(t: SystemTime) -> String {
    short_in(t, &TimeZone::system())
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, UNIX_EPOCH};

    use super::*;

    #[test]
    fn formats_in_a_given_zone() {
        // 2026-11-30 14:25:01.123 UTC.
        let t = UNIX_EPOCH + Duration::from_millis(1_796_048_701_123);
        assert_eq!(short_in(t, &TimeZone::UTC), "30 Nov 14:25");
    }
}
