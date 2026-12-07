//! On-board memory: profiles compiled to the mouse's flash sectors.

mod compile;
mod diff;
mod save;

pub use compile::*;
pub use diff::*;
pub use save::*;

#[cfg(test)]
mod compile_tests;
#[cfg(test)]
mod diff_tests;

/// When sector `sector` was last saved, in unix seconds: the newest `saved-sector<N>-<unix>` among
/// `files`, which only a save that worked leaves ([`record_save`]). A sector with none, saved before
/// those existed, falls back to its newest `backup-sector<N>-<unix>.hex`, which every write makes.
pub fn last_written(files: &[String], sector: u16) -> Option<u64> {
    let newest = |prefix: String, suffix: &str| {
        let time = |file: &String| {
            let time = file.strip_prefix(&prefix)?.strip_suffix(suffix)?;
            time.parse::<u64>().ok()
        };
        files.iter().filter_map(time).max()
    };
    newest(format!("saved-sector{sector}-"), "")
        .or_else(|| newest(format!("backup-sector{sector}-"), ".hex"))
}

/// Leaves an empty `saved-sector<N>-<unix>` in `dir` for each sector a save wrote. A failure is
/// logged: the save itself worked.
pub fn record_save(dir: &std::path::Path, sectors: &[u16]) {
    let unix = (std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH))
        .map_or(0, |d| d.as_secs());
    for sector in sectors {
        let path = dir.join(format!("saved-sector{sector}-{unix}"));
        if let Err(error) = std::fs::write(&path, "") {
            tracing::warn!(path = %path.display(), %error, "couldn't record the save");
        }
    }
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
    fn a_recorded_save_beats_newer_backups() {
        // the backup at 300 is a write that failed, or a `debug.bind`
        let files = files(&[
            "backup-sector2-100.hex",
            "saved-sector2-100",
            "backup-sector2-300.hex",
            "saved-sector12-900",
        ]);
        assert_eq!(last_written(&files, 2), Some(100));
    }

    #[test]
    fn record_save_leaves_what_last_written_reads() {
        let dir = tempfile::tempdir().unwrap();
        record_save(dir.path(), &[2, 6]);
        let names: Vec<String> = (std::fs::read_dir(dir.path()).unwrap())
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        assert!(last_written(&names, 2).is_some_and(|t| t > 0));
        assert!(last_written(&names, 6).is_some());
        assert_eq!(last_written(&names, 1), None);
    }

    #[test]
    fn never_saved_gives_none() {
        assert_eq!(last_written(&[], 1), None);
        assert_eq!(last_written(&files(&["backup-sector2-5.hex"]), 1), None);
    }
}
