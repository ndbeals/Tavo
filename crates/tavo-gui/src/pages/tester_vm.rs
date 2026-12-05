//! The button tester's pure parts: the log of presses and its words.

use std::time::SystemTime;

use jiff::Timestamp;
use jiff::tz::TimeZone;

/// The presses the log keeps.
const KEPT: usize = 50;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Press {
    /// The G number.
    pub button: u8,
    pub down: bool,
    pub at: SystemTime,
}

/// What was pressed and let go, newest first, and what is held now.
#[derive(Default)]
pub struct PressLog {
    entries: Vec<Press>,
    held: Vec<u8>,
}

impl PressLog {
    /// Takes the buttons held now and logs what changed since the last call.
    pub fn observe(&mut self, pressed: &[u8], at: SystemTime) {
        let mut now = pressed.to_vec();
        now.sort_unstable();
        let up = self.held.iter().filter(|b| !now.contains(b));
        let down = now.iter().filter(|b| !self.held.contains(b));
        let changed = up.map(|&b| (b, false)).chain(down.map(|&b| (b, true)));
        for (button, down) in changed {
            self.entries.insert(0, Press { button, down, at });
        }
        self.entries.truncate(KEPT);
        self.held = now;
    }

    pub fn entries(&self) -> &[Press] {
        &self.entries
    }

    /// The buttons down now, lowest first.
    pub fn held(&self) -> &[u8] {
        &self.held
    }

    /// Empties the log. What is held stays held.
    pub fn clear(&mut self) {
        self.entries.clear();
    }

    /// Whether entry `ix` is the press that still holds its button down.
    pub fn holds(&self, ix: usize) -> bool {
        let Some(press) = self.entries.get(ix) else {
            return false;
        };
        // A held button's newest entry is its press.
        self.held.contains(&press.button)
            && self.entries[..ix].iter().all(|e| e.button != press.button)
    }
}

/// `14:02:11.204` in the computer's time zone. A time jiff can't hold shows as 1970.
pub fn clock(t: SystemTime) -> String {
    let at = Timestamp::try_from(t).unwrap_or(Timestamp::UNIX_EPOCH);
    let at = TimeZone::system().to_datetime(at);
    at.strftime("%H:%M:%S%.3f").to_string()
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, SystemTime};

    use jiff::civil::date;
    use jiff::tz::TimeZone;

    use super::{PressLog, clock};

    fn at(ms: u64) -> SystemTime {
        SystemTime::UNIX_EPOCH + Duration::from_millis(ms)
    }

    /// (button, down), newest first.
    fn log(log: &PressLog) -> Vec<(u8, bool)> {
        log.entries().iter().map(|p| (p.button, p.down)).collect()
    }

    #[test]
    fn diffs_masks_into_down_and_up() {
        let mut presses = PressLog::default();
        presses.observe(&[4], at(1));
        assert_eq!(log(&presses), [(4, true)]);
        presses.observe(&[4, 6], at(2));
        assert_eq!(log(&presses), [(6, true), (4, true)]);
        presses.observe(&[6], at(3));
        assert_eq!(log(&presses), [(4, false), (6, true), (4, true)]);
        assert_eq!(presses.held(), [6]);
        assert_eq!(presses.entries()[0].at, at(3));
        // The same buttons again change nothing.
        presses.observe(&[6], at(4));
        assert_eq!(presses.entries().len(), 3);
    }

    #[test]
    fn log_keeps_fifty() {
        let mut presses = PressLog::default();
        for ms in 0..60 {
            let held: &[u8] = if ms % 2 == 0 { &[4] } else { &[] };
            presses.observe(held, at(ms));
        }
        assert_eq!(presses.entries().len(), 50);
        assert_eq!(presses.entries()[0].at, at(59));
        assert_eq!(presses.entries()[49].at, at(10));
    }

    /// Screen 19: G6's newest press and G4's stand out, G6's earlier one doesn't.
    #[test]
    fn only_the_press_still_down_stands_out() {
        let mut presses = PressLog::default();
        for (held, ms) in [(&[4][..], 1), (&[6, 4], 2), (&[4], 3), (&[4, 6], 4)] {
            presses.observe(held, at(ms));
        }
        assert_eq!(presses.held(), [4, 6]);
        let held: Vec<bool> = (0..4).map(|ix| presses.holds(ix)).collect();
        assert_eq!(held, [true, false, false, true]);
        presses.clear();
        assert!(presses.entries().is_empty());
        assert_eq!(presses.held(), [4, 6]);
    }

    #[test]
    fn clock_shows_milliseconds() {
        let local = date(2026, 12, 4).at(14, 2, 11, 204_000_000);
        let t = TimeZone::system().to_timestamp(local).unwrap();
        assert_eq!(clock(t.try_into().unwrap()), "14:02:11.204");
    }
}
