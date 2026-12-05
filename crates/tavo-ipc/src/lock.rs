//! Single-instance lock. The PID lives in a separate file because Windows file locks are
//! mandatory: other handles cannot read a locked range.

use std::fs::{File, OpenOptions, TryLockError};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::Paths;

/// Holds the instance lock; removes the PID file on drop and releases the lock.
#[derive(Debug)]
pub struct InstanceLock {
    _file: File,
    pid_file: PathBuf,
}

impl Drop for InstanceLock {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.pid_file);
    }
}

/// Why the lock could not be acquired.
#[derive(Debug, thiserror::Error)]
pub enum LockError {
    #[error("another daemon is already running (pid {pid:?})")]
    AlreadyRunning { pid: Option<u32> },
    #[error(transparent)]
    Io(#[from] io::Error),
}

/// Whether some daemon holds the lock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LockState {
    Free,
    Held { pid: Option<u32> },
}

fn open_lock(lock_file: &Path) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(lock_file)
}

pub(crate) fn read_pid(paths: &Paths) -> Option<u32> {
    read_pid_at(&paths.pid_file)
}

fn read_pid_at(pid_file: &Path) -> Option<u32> {
    std::fs::read_to_string(pid_file).ok()?.trim().parse().ok()
}

/// How long [`acquire`] keeps retrying a lock that only [`probe`]s hold.
const ACQUIRE_RETRY: Duration = Duration::from_millis(250);

/// Takes the instance lock and records this process's PID.
///
/// Another daemon's (exclusive) lock fails at once. A lock held only by [`probe`]s (shared, for
/// an instant) is retried for up to [`ACQUIRE_RETRY`]. Retrying a daemon's lock instead would
/// let a losing daemon of a start race take over as soon as the winner is stopped.
pub fn acquire(paths: &Paths) -> Result<InstanceLock, LockError> {
    acquire_at(&paths.lock_file, &paths.pid_file)
}

/// Takes the tray's lock ([`Paths::tray_lock_file`]), the same way [`acquire`] takes the daemon's.
pub fn acquire_tray(paths: &Paths) -> Result<InstanceLock, LockError> {
    acquire_at(&paths.tray_lock_file, &paths.tray_pid_file)
}

/// Takes the window's lock ([`Paths::gui_lock_file`]), the same way [`acquire`] takes the daemon's.
pub fn acquire_gui(paths: &Paths) -> Result<InstanceLock, LockError> {
    acquire_at(&paths.gui_lock_file, &paths.gui_pid_file)
}

fn acquire_at(lock_file: &Path, pid_file: &Path) -> Result<InstanceLock, LockError> {
    let file = open_lock(lock_file)?;
    let deadline = Instant::now() + ACQUIRE_RETRY;
    loop {
        match file.try_lock() {
            Ok(()) => break,
            Err(TryLockError::WouldBlock) => {}
            Err(TryLockError::Error(e)) => return Err(e.into()),
        }
        // A shared lock succeeds next to other shared locks but not next to an exclusive one.
        let only_probes = match file.try_lock_shared() {
            Ok(()) => {
                file.unlock()?;
                true
            }
            Err(TryLockError::WouldBlock) => false,
            Err(TryLockError::Error(e)) => return Err(e.into()),
        };
        if !only_probes || Instant::now() >= deadline {
            return Err(LockError::AlreadyRunning {
                pid: read_pid_at(pid_file),
            });
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    std::fs::write(pid_file, std::process::id().to_string())?;
    Ok(InstanceLock {
        _file: file,
        pid_file: pid_file.to_path_buf(),
    })
}

/// Checks whether the lock is held without keeping it.
///
/// Takes a *shared* lock for an instant: concurrent probes never see each other as a holder,
/// only a daemon's exclusive lock counts.
pub fn probe(paths: &Paths) -> io::Result<LockState> {
    probe_at(&paths.lock_file, &paths.pid_file)
}

/// Checks the tray's lock the way [`probe`] checks the daemon's.
pub fn probe_tray(paths: &Paths) -> io::Result<LockState> {
    probe_at(&paths.tray_lock_file, &paths.tray_pid_file)
}

fn probe_at(lock_file: &Path, pid_file: &Path) -> io::Result<LockState> {
    let file = open_lock(lock_file)?;
    match file.try_lock_shared() {
        Ok(()) => {
            file.unlock()?;
            Ok(LockState::Free)
        }
        Err(TryLockError::WouldBlock) => Ok(LockState::Held {
            pid: read_pid_at(pid_file),
        }),
        Err(TryLockError::Error(e)) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TempDir(PathBuf);
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn temp_dir(name: &str) -> (TempDir, Paths) {
        let dir = std::env::temp_dir().join(format!("tavo-ipc-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        (TempDir(dir.clone()), Paths::for_dir(dir))
    }

    #[test]
    fn second_acquire_reports_running_with_pid() {
        let (_t, paths) = temp_dir("lock-second");
        let _held = acquire(&paths).unwrap();
        match acquire(&paths) {
            Err(LockError::AlreadyRunning { pid }) => assert_eq!(pid, Some(std::process::id())),
            other => panic!("expected AlreadyRunning, got {other:?}"),
        }
        assert!(matches!(
            probe(&paths).unwrap(),
            LockState::Held { pid: Some(_) }
        ));
    }

    #[test]
    fn tray_lock_is_separate_from_daemon_lock() {
        let (_t, paths) = temp_dir("lock-tray");
        let _daemon = acquire(&paths).unwrap();
        let tray = acquire_tray(&paths).unwrap();
        assert!(matches!(
            acquire_tray(&paths),
            Err(LockError::AlreadyRunning { pid: Some(_) })
        ));
        drop(tray);
        assert_eq!(probe_tray(&paths).unwrap(), LockState::Free);
        assert!(matches!(probe(&paths).unwrap(), LockState::Held { .. }));
    }

    #[test]
    fn gui_lock_is_separate_from_daemon_and_tray_locks() {
        let (_t, paths) = temp_dir("lock-gui");
        let _daemon = acquire(&paths).unwrap();
        let _tray = acquire_tray(&paths).unwrap();
        let _gui = acquire_gui(&paths).unwrap();
        assert!(matches!(
            acquire_gui(&paths),
            Err(LockError::AlreadyRunning { pid: Some(_) })
        ));
    }

    #[test]
    fn dropping_the_lock_frees_it() {
        let (_t, paths) = temp_dir("lock-drop");
        drop(acquire(&paths).unwrap());
        assert!(matches!(probe(&paths).unwrap(), LockState::Free));
        assert!(acquire(&paths).is_ok());
    }

    #[test]
    fn stale_pid_file_with_free_lock_probes_free() {
        let (_t, paths) = temp_dir("lock-stale");
        std::fs::write(&paths.pid_file, "4242").unwrap();
        assert!(matches!(probe(&paths).unwrap(), LockState::Free));
        assert!(acquire(&paths).is_ok());
    }

    /// Two probes overlapping while no daemon runs must not see each other as the holder (and
    /// so read a stale PID as "the daemon").
    #[test]
    fn overlapping_probes_both_see_free() {
        let (_t, paths) = temp_dir("lock-probes");
        std::fs::write(&paths.pid_file, "4242").unwrap();
        // The other probe, mid-flight: it holds the shared lock probe() takes.
        let other = open_lock(&paths.lock_file).unwrap();
        other.try_lock_shared().unwrap();
        assert_eq!(probe(&paths).unwrap(), LockState::Free);
        other.unlock().unwrap();
    }

    /// A daemon's lock is not waited out, even when its holder lets go a moment later: the loser
    /// of a start race must exit, not take over once the winner is stopped.
    #[test]
    fn acquire_does_not_wait_out_a_daemon() {
        let (_t, paths) = temp_dir("lock-daemon-acquire");
        let daemon = open_lock(&paths.lock_file).unwrap();
        daemon.try_lock().unwrap();
        let release = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(50));
            daemon.unlock().unwrap();
        });
        let started = Instant::now();
        let lock = acquire(&paths);
        let waited = started.elapsed();
        release.join().unwrap();
        assert!(
            matches!(lock, Err(LockError::AlreadyRunning { .. })),
            "{lock:?}"
        );
        assert!(waited < Duration::from_millis(50), "{waited:?}");
    }

    /// A daemon starting while a probe holds its instant lock still gets the lock.
    #[test]
    fn acquire_waits_out_a_probe() {
        let (_t, paths) = temp_dir("lock-probe-acquire");
        let probe_file = open_lock(&paths.lock_file).unwrap();
        probe_file.try_lock_shared().unwrap();
        let release = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(50));
            probe_file.unlock().unwrap();
        });
        let lock = acquire(&paths);
        release.join().unwrap();
        assert!(lock.is_ok(), "{lock:?}");
    }
}
