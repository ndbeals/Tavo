//! Battery readings over time, one CSV per device, and the discharge curve learned from them.

use std::io::Write;
use std::path::PathBuf;

use tavo_core::{Battery, ChargeStatus};
use tavo_hidpp::battery_curve::Curve;

/// (unix seconds, millivolts, status, critical).
pub type Sample = (u64, u16, ChargeStatus, bool);

/// A discharge counts as complete once it reaches this voltage, or the mouse says it's critical.
const EMPTY_MV: u16 = 3500;

const STATUSES: [ChargeStatus; 5] = [
    ChargeStatus::Discharging,
    ChargeStatus::Charging,
    ChargeStatus::Full,
    ChargeStatus::NotCharging,
    ChargeStatus::Unknown,
];

/// One device's readings: `unix_secs,millivolts,status,critical` lines (`critical` is `1` or `0`;
/// older lines without it read as `0`), appended to and kept in memory.
pub struct BatteryLog {
    path: PathBuf,
    pub samples: Vec<Sample>,
}

impl BatteryLog {
    /// Reads the samples already in `path`, if any; lines it can't read are skipped.
    pub fn open(path: PathBuf) -> BatteryLog {
        let samples = std::fs::read_to_string(&path)
            .unwrap_or_default()
            .lines()
            .filter_map(parse)
            .collect();
        BatteryLog { path, samples }
    }

    /// Forgets every reading, and with them the learned curve.
    pub fn reset(&mut self) -> std::io::Result<()> {
        match std::fs::remove_file(&self.path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
            _ => self.samples.clear(),
        }
        Ok(())
    }

    /// Adds a reading taken at `at` (unix seconds). A failed write is logged, not fatal.
    pub fn record(&mut self, at: u64, b: &Battery) {
        self.samples
            .push((at, b.millivolts, b.status.clone(), b.critical));
        let line = format!(
            "{at},{},{:?},{}\n",
            b.millivolts,
            b.status,
            u8::from(b.critical)
        );
        let written = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
            .and_then(|mut f| f.write_all(line.as_bytes()));
        if let Err(error) = written {
            tracing::warn!(path = %self.path.display(), %error, "could not log the battery reading");
        }
    }
}

fn parse(line: &str) -> Option<Sample> {
    let mut fields = line.split(',');
    let at = fields.next()?.parse().ok()?;
    let mv = fields.next()?.parse().ok()?;
    let status = fields.next()?;
    let status = STATUSES.iter().find(|s| format!("{s:?}") == status)?;
    let critical = match fields.next() {
        None => false,
        Some(flag) => flag == "1",
    };
    Some((at, mv, status.clone(), critical))
}

/// The curve of the most recent complete discharge: a `Full` sample, then only `Discharging` ones down
/// to [`EMPTY_MV`] or a critical one. Rows are (volts, minutes since full), so `Curve::percent` gives the share of
/// discharge time left.
pub fn learned_curve(samples: &[Sample]) -> Option<Curve> {
    let mut full = None;
    let mut last = None;
    for (i, (_, mv, status, critical)) in samples.iter().enumerate() {
        match status {
            ChargeStatus::Full => full = Some(i),
            ChargeStatus::Discharging => {
                if let Some(start) = full
                    && (*mv <= EMPTY_MV || *critical)
                {
                    last = Some(start..=i);
                    full = None;
                }
            }
            _ => full = None,
        }
    }
    let run = &samples[last?];
    let t0 = run[0].0;
    let rows = run
        .iter()
        .map(|(t, mv, ..)| (f32::from(*mv) / 1000.0, t.saturating_sub(t0) as f32 / 60.0))
        .collect();
    (run[run.len() - 1].0 > t0).then_some(Curve(rows))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ChargeStatus::*;

    #[test]
    fn learned_curve_from_full_discharge() {
        let samples = vec![
            (0, 4186, Full, false),
            (600, 4000, Discharging, false),
            (1200, 3800, Discharging, false),
            (1800, 3500, Discharging, false),
        ];
        let curve = learned_curve(&samples).expect("a complete discharge");
        // the first sample at or below 4.0 V is 10 of 30 minutes in
        assert_eq!(curve.percent(4000), 67);
        assert_eq!(learned_curve(&samples[1..]), None);
    }

    #[test]
    fn a_critical_reading_ends_a_discharge_above_empty() {
        let samples = vec![
            (0, 4186, Full, false),
            (600, 3900, Discharging, false),
            (1200, 3650, Discharging, true),
        ];
        let curve = learned_curve(&samples).expect("ended by the critical flag");
        assert_eq!(curve.percent(3650), 0);
    }

    #[test]
    fn old_lines_without_the_flag_read_as_not_critical() {
        assert_eq!(
            parse("60,4100,Discharging"),
            Some((60, 4100, Discharging, false))
        );
        assert_eq!(
            parse("60,3600,Discharging,1"),
            Some((60, 3600, Discharging, true))
        );
    }

    #[test]
    fn sample_before_full_does_not_panic() {
        // a clock set back between readings
        let samples = vec![
            (1000, 4186, Full, false),
            (500, 4000, Discharging, false),
            (1600, 3500, Discharging, false),
        ];
        assert!(learned_curve(&samples).is_some());
    }

    #[test]
    fn reset_empties_the_learned_curve() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("battery-046d-c539-1.csv");
        let mut log = BatteryLog::open(path.clone());
        for (at, millivolts, status) in [(0, 4186, Full), (1800, 3500, Discharging)] {
            let reading = Battery {
                millivolts,
                status,
                critical: false,
                percent: None,
            };
            log.record(at, &reading);
        }
        assert!(learned_curve(&log.samples).is_some());
        log.reset().unwrap();
        assert_eq!(learned_curve(&log.samples), None);
        assert!(BatteryLog::open(path).samples.is_empty());
        // nothing left to remove
        log.reset().unwrap();
    }

    #[test]
    fn log_survives_reopening() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("battery-046d-c539-1.csv");
        let mut log = BatteryLog::open(path.clone());
        let reading = Battery {
            millivolts: 4100,
            status: Discharging,
            critical: false,
            percent: None,
        };
        log.record(60, &reading);
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "60,4100,Discharging,0\n"
        );
        assert_eq!(
            BatteryLog::open(path).samples,
            vec![(60, 4100, Discharging, false)]
        );
    }
}
