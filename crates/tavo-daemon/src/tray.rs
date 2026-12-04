//! Starting the tray (`tavo-tray.exe`) for this daemon's instance. The daemon doesn't track it
//! afterwards: the tray closes by itself when its connection to the daemon ends.

use std::io;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

use tavo_ipc::lifecycle::{TRAY_EXE_ENV, find_exe, spawn_detached};
use tavo_ipc::lock::{self, LockState};
use tavo_ipc::{Instance, Paths};
use tracing::{info, warn};

/// How long an old tray (still closing after a quick stop and start) may hold the lock.
const CLOSING_TRAY_WAIT: Duration = Duration::from_secs(3);
/// Explorer starts that are tried before giving up (Explorer may not be up yet at sign-in).
const EXPLORER_TRIES: u32 = 12;
/// How long after each Explorer start the tray's lock is checked.
const EXPLORER_CHECK: Duration = Duration::from_secs(5);

/// The default instance always gets a tray; any other only with `--tray` (tests start many).
pub fn wants_tray(instance: &Instance, flag: bool) -> bool {
    instance.is_default() || flag
}

/// An elevated daemon starts the default instance's tray through Explorer, which runs it at the
/// signed-in user's normal level. Explorer passes no arguments, so only the default instance.
fn through_explorer(instance: &Instance, elevated: bool) -> bool {
    elevated && instance.is_default()
}

/// The command that starts the tray.
pub fn launch_command(exe: &Path, instance: &Instance, elevated: bool) -> Command {
    let mut cmd = if through_explorer(instance, elevated) {
        let mut cmd = Command::new("explorer.exe");
        cmd.arg(exe);
        cmd
    } else {
        let mut cmd = Command::new(exe);
        cmd.arg("--instance").arg(instance.name());
        cmd
    };
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if let Some(dir) = exe.parent().filter(|d| d.is_dir()) {
        cmd.current_dir(dir);
    }
    cmd
}

/// Waits up to `limit` for `held` to turn false; `true` once it has.
async fn wait_lock_free(held: impl Fn() -> bool, limit: Duration) -> bool {
    let deadline = tokio::time::Instant::now() + limit;
    loop {
        if !held() {
            return true;
        }
        if tokio::time::Instant::now() >= deadline {
            return false;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// Calls `spawn` up to `tries` times, checking `held` `check_after` each one; `true` once
/// it holds. A failed spawn counts as a try.
async fn start_with_retries(
    mut spawn: impl FnMut() -> io::Result<()>,
    held: impl Fn() -> bool,
    tries: u32,
    check_after: Duration,
) -> bool {
    for _ in 0..tries {
        if let Err(e) = spawn() {
            warn!(error = %e, "could not start the tray through Explorer");
        }
        tokio::time::sleep(check_after).await;
        if held() {
            return true;
        }
    }
    false
}

/// Starts the tray unless one already runs for this instance or its exe isn't installed.
pub async fn start_tray(instance: Instance, paths: Paths, elevated: bool) {
    let held = || matches!(lock::probe_tray(&paths), Ok(LockState::Held { .. }));
    if !wait_lock_free(held, CLOSING_TRAY_WAIT).await {
        info!("a tray is already running");
        return;
    }
    let Some(exe) = find_exe(TRAY_EXE_ENV, "tavo-tray.exe") else {
        info!(
            "no tavo-tray.exe next to tavod.exe (or in {TRAY_EXE_ENV}); running without a tray"
        );
        return;
    };
    if through_explorer(&instance, elevated) {
        let spawn = || spawn_detached(&mut launch_command(&exe, &instance, elevated)).map(drop);
        if !start_with_retries(spawn, held, EXPLORER_TRIES, EXPLORER_CHECK).await {
            warn!("the tray didn't start through Explorer; it starts with the next daemon");
        }
    } else if let Err(e) = spawn_detached(&mut launch_command(&exe, &instance, elevated)) {
        warn!(error = %e, exe = %exe.display(), "could not start the tray");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn default_instance_always_wants_tray() {
        assert!(wants_tray(&Instance::default_instance(), false));
        let dev = Instance::new("dev").unwrap();
        assert!(!wants_tray(&dev, false));
        assert!(wants_tray(&dev, true));
    }

    #[test]
    fn elevated_default_goes_through_explorer() {
        let exe = Path::new(r"C:\x\tavo-tray.exe");
        let cmd = launch_command(exe, &Instance::default_instance(), true);
        assert!(cmd.get_program().eq_ignore_ascii_case("explorer.exe"));
        assert_eq!(cmd.get_args().collect::<Vec<_>>(), [exe.as_os_str()]);
    }

    #[test]
    fn otherwise_direct_with_instance() {
        let exe = Path::new(r"C:\x\tavo-tray.exe");
        for (inst, elevated) in [
            (Instance::default_instance(), false),
            (Instance::new("dev").unwrap(), true),
        ] {
            let cmd = launch_command(exe, &inst, elevated);
            assert_eq!(cmd.get_program(), exe.as_os_str());
            assert_eq!(
                cmd.get_args().collect::<Vec<_>>(),
                ["--instance", inst.name()]
            );
        }
    }

    #[tokio::test(start_paused = true)]
    async fn retries_until_tray_holds_lock() {
        let spawns = Cell::new(0);
        let spawn = || {
            spawns.set(spawns.get() + 1);
            Ok(())
        };
        assert!(
            start_with_retries(spawn, || spawns.get() >= 3, EXPLORER_TRIES, EXPLORER_CHECK).await
        );
        assert_eq!(spawns.get(), 3);

        spawns.set(0);
        let spawn = || {
            spawns.set(spawns.get() + 1);
            Ok(())
        };
        assert!(!start_with_retries(spawn, || false, EXPLORER_TRIES, EXPLORER_CHECK).await);
        assert_eq!(spawns.get(), EXPLORER_TRIES);

        let failing = || Err(std::io::Error::other("no explorer"));
        assert!(!start_with_retries(failing, || false, EXPLORER_TRIES, EXPLORER_CHECK).await);
    }

    #[tokio::test(start_paused = true)]
    async fn waits_for_closing_tray() {
        let start = tokio::time::Instant::now();
        let closing = || start.elapsed() < Duration::from_secs(1);
        assert!(wait_lock_free(closing, CLOSING_TRAY_WAIT).await);

        let start = tokio::time::Instant::now();
        assert!(!wait_lock_free(|| true, CLOSING_TRAY_WAIT).await);
        assert!(start.elapsed() >= CLOSING_TRAY_WAIT);
    }
}
