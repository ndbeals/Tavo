//! On-board memory: profiles compiled to the mouse's flash sectors.

mod compile;
mod save;

pub use compile::*;
pub use save::*;

#[cfg(test)]
mod compile_tests;

/// When sector `sector` was last saved, in unix seconds: the newest `backup-sector<N>-<unix>.hex`
/// among `files`, which every write of the sector makes first.
// shortcut: a save that failed after its backup counts too (the slot then reads "out of date"), as
// does any other write of the sector (`debug.bind`); keep a record of saves if that misleads.
pub fn last_written(files: &[String], sector: u16) -> Option<u64> {
    let prefix = format!("backup-sector{sector}-");
    let time = |file: &String| {
        let time = file.strip_prefix(&prefix)?.strip_suffix(".hex")?;
        time.parse::<u64>().ok()
    };
    files.iter().filter_map(time).max()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files(names: &[&str]) -> Vec<String> {
        names.iter().map(|n| n.to_string()).collect()
    }

    #[test]
    fn picks_the_newest_backup_of_that_sector() {
        let files = files(&[
            "backup-sector2-1700000000.hex",
            "backup-sector2-1800000000.hex",
            "backup-sector2-999.hex",
        ]);
        assert_eq!(last_written(&files, 2), Some(1_800_000_000));
    }

    #[test]
    fn ignores_other_sectors_and_config_backups() {
        let files = files(&[
            "backup-sector1-100.hex",
            "backup-sector12-900.hex",
            "backup-sector1-x.hex",
            "settings-20261205-101500.toml",
        ]);
        assert_eq!(last_written(&files, 1), Some(100));
    }

    #[test]
    fn never_saved_gives_none() {
        assert_eq!(last_written(&[], 1), None);
        assert_eq!(last_written(&files(&["backup-sector2-5.hex"]), 1), None);
    }
}
