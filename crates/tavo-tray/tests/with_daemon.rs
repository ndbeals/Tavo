//! The tray with a real daemon. Each test uses its own non-default instance (which never opens
//! devices; the daemon also gets `--no-hid`) and stops its daemon and removes the instance
//! directory, even on failure. A tray icon shows briefly during each test.
//!
//! Needs `tavod.exe` next to `tavo-tray.exe`: a test can't depend on another crate's binary,
//! so build the workspace first (`mise run build`; `mise run test` builds it too).

use std::path::PathBuf;
use std::process::Stdio;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use tavo_ipc::lifecycle::{EXIT_ALREADY_RUNNING, StopOutcome, force_stop, stop_daemon};
use tavo_ipc::lock::{self, LockState};
use tavo_ipc::{Instance, Paths};

/// Generous bound for anything that waits on a process.
const WAIT: Duration = Duration::from_secs(10);

static NEXT: AtomicU32 = AtomicU32::new(0);

fn tray_exe() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_tavo-tray"))
}

fn daemon_exe() -> PathBuf {
    let exe = tray_exe().with_file_name("tavod.exe");
    assert!(
        exe.is_file(),
        "build the workspace first: mise run build ({} is missing)",
        exe.display()
    );
    exe
}

/// A unique non-default instance; on drop, kills any daemon still holding it (its tray follows)
/// and removes its directory.
struct TestInstance(Instance);

impl TestInstance {
    fn new() -> TestInstance {
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("tray-{}-{n}", std::process::id());
        TestInstance(Instance::new(&name).expect("valid instance name"))
    }

    fn paths(&self) -> Paths {
        Paths::for_instance(&self.0).expect("instance paths")
    }
}

impl Drop for TestInstance {
    fn drop(&mut self) {
        let _ = force_stop(&self.0);
        let Ok(paths) = Paths::for_instance(&self.0) else {
            return;
        };
        // The tray and the daemon may still hold their log files for a moment.
        for _ in 0..50 {
            if std::fs::remove_dir_all(&paths.instance_dir).is_ok() || !paths.instance_dir.exists()
            {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

/// Starts the instance's daemon with a tray, pointed at this build's tray.
fn start_daemon(instance: &Instance) -> tokio::process::Child {
    tokio::process::Command::new(daemon_exe())
        .args(["--instance", instance.name(), "--no-hid", "--tray"])
        .env("TAVO_TRAY_PATH", tray_exe())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .expect("start tavod")
}

/// Waits up to [`WAIT`] for the tray's lock to be held (`held`) or free; whether it got there.
async fn wait_tray(paths: &Paths, held: bool) -> bool {
    let deadline = tokio::time::Instant::now() + WAIT;
    loop {
        let is_held = matches!(lock::probe_tray(paths).unwrap(), LockState::Held { .. });
        if is_held == held {
            return true;
        }
        if tokio::time::Instant::now() >= deadline {
            return false;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

#[tokio::test]
async fn daemon_starts_tray_and_stop_closes_it() {
    let inst = TestInstance::new();
    let paths = inst.paths();
    let _daemon = start_daemon(&inst.0);
    assert!(
        wait_tray(&paths, true).await,
        "the daemon didn't start the tray"
    );

    let second = tokio::process::Command::new(tray_exe())
        .args(["--instance", inst.0.name()])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .status();
    let status = tokio::time::timeout(Duration::from_secs(5), second)
        .await
        .expect("a second tray didn't exit within 5 s")
        .unwrap();
    assert_eq!(status.code(), Some(EXIT_ALREADY_RUNNING));

    assert_eq!(stop_daemon(&inst.0).await.unwrap(), StopOutcome::Stopped);
    assert_eq!(lock::probe_tray(&paths).unwrap(), LockState::Free);
}

#[tokio::test]
async fn tray_exits_when_daemon_killed() {
    let inst = TestInstance::new();
    let paths = inst.paths();
    let _daemon = start_daemon(&inst.0);
    assert!(
        wait_tray(&paths, true).await,
        "the daemon didn't start the tray"
    );

    assert_eq!(force_stop(&inst.0).unwrap(), StopOutcome::Stopped);
    assert!(
        wait_tray(&paths, false).await,
        "the tray outlived its daemon"
    );
}
