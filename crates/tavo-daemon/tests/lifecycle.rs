//! End-to-end daemon lifecycle over the real binary. Every test uses its own non-default
//! instance (which never opens devices; direct runs also pass `--no-hid`), stops its daemon and
//! removes the instance directory, even on failure.

use std::path::PathBuf;
use std::process::Stdio;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use tavo_ipc::lifecycle::{
    EXIT_ALREADY_RUNNING, StartOptions, StopError, StopOutcome, connect_or_start,
    ensure_compatible, force_stop, stop_daemon,
};
use tavo_ipc::lock::{self, LockState};
use tavo_ipc::{ConnectError, Instance, TavoApiClient, Paths, Topic, connect};

/// Generous bound for anything that waits on a process.
const WAIT: Duration = Duration::from_secs(10);

static NEXT: AtomicU32 = AtomicU32::new(0);

fn daemon_exe() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_tavod"))
}

fn opts() -> StartOptions {
    StartOptions {
        daemon_exe: Some(daemon_exe()),
    }
}

/// A unique non-default instance; on drop, kills any daemon still holding it and removes its
/// directory.
struct TestInstance(Instance);

impl TestInstance {
    fn new() -> TestInstance {
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("t-{}-{n}", std::process::id());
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
        // A just-exited daemon may still hold its log file for a moment.
        for _ in 0..50 {
            if std::fs::remove_dir_all(&paths.instance_dir).is_ok() || !paths.instance_dir.exists()
            {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

#[tokio::test]
async fn start_info_subscribe_shutdown() {
    let inst = TestInstance::new();
    let client = connect_or_start(&inst.0, &opts()).await.unwrap();
    let info = ensure_compatible(&client).await.unwrap();
    assert!(info.pid > 0);
    let devices = client.devices_list().await.unwrap();
    assert!(devices.devices.is_empty()); // non-default instance: no devices
    let _sub = client
        .subscribe_events(vec![Topic::Devices, Topic::Buttons])
        .await
        .unwrap();
    assert_eq!(client.discover().await.unwrap()["openrpc"], "1.4.1");

    let logs: Vec<_> = std::fs::read_dir(inst.paths().log_dir)
        .expect("log dir exists")
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().starts_with("tavod.log"))
        .collect();
    assert!(!logs.is_empty(), "no tavod.log* file in the log dir");

    assert!(matches!(
        stop_daemon(&inst.0).await.unwrap(),
        StopOutcome::Stopped
    ));
    assert!(matches!(
        connect(&inst.0).await,
        Err(ConnectError::NotRunning)
    ));
}

#[tokio::test]
async fn second_daemon_on_same_instance_exits_already_running() {
    let inst = TestInstance::new();
    let client = connect_or_start(&inst.0, &opts()).await.unwrap();
    let first = client.daemon_info().await.unwrap();

    let second = tokio::process::Command::new(daemon_exe())
        .arg("--instance")
        .arg(inst.0.name())
        .arg("--no-hid")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .output();
    let output = tokio::time::timeout(Duration::from_secs(5), second)
        .await
        .expect("second daemon did not exit within 5 s")
        .unwrap();
    assert_eq!(output.status.code(), Some(EXIT_ALREADY_RUNNING));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains(&format!("tavod is already running (pid {})", first.pid)),
        "stderr: {stderr}"
    );

    assert_eq!(client.daemon_info().await.unwrap().pid, first.pid);
    assert_eq!(stop_daemon(&inst.0).await.unwrap(), StopOutcome::Stopped);
}

#[tokio::test]
async fn concurrent_connect_or_start_yields_one_daemon() {
    let inst = TestInstance::new();
    let (opts_a, opts_b) = (opts(), opts());
    let (a, b) = tokio::join!(
        connect_or_start(&inst.0, &opts_a),
        connect_or_start(&inst.0, &opts_b)
    );
    let (a, b) = (a.unwrap(), b.unwrap());
    let pa = a.daemon_info().await.unwrap().pid;
    let pb = b.daemon_info().await.unwrap().pid;
    assert_eq!(pa, pb);
    drop((a, b));
    assert_eq!(stop_daemon(&inst.0).await.unwrap(), StopOutcome::Stopped);
}

#[tokio::test]
async fn force_stop_kills_a_running_daemon() {
    let inst = TestInstance::new();
    let client = connect_or_start(&inst.0, &opts()).await.unwrap();
    client.daemon_info().await.unwrap();
    drop(client);
    assert_eq!(force_stop(&inst.0).unwrap(), StopOutcome::Stopped);
    assert_eq!(lock::probe(&inst.paths()).unwrap(), LockState::Free);
}

/// The lock is held, but the PID file names an unrelated process (as after a PID reuse):
/// `--force` must refuse instead of killing it.
#[tokio::test]
async fn force_stop_never_kills_a_process_that_is_not_the_daemon() {
    let inst = TestInstance::new();
    let client = connect_or_start(&inst.0, &opts()).await.unwrap();
    let daemon_pid = client.daemon_info().await.unwrap().pid;
    let mut bystander = std::process::Command::new("ping")
        .args(["-n", "30", "127.0.0.1"])
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let pid_file = inst.paths().pid_file;
    std::fs::write(&pid_file, bystander.id().to_string()).unwrap();

    let result = force_stop(&inst.0);
    let bystander_alive = bystander.try_wait().unwrap().is_none();
    let _ = bystander.kill();
    let _ = bystander.wait();
    assert!(
        matches!(result, Err(StopError::UnverifiedPid { pid }) if pid == bystander.id()),
        "{result:?}"
    );
    assert!(bystander_alive, "force_stop killed an unrelated process");
    assert_eq!(client.daemon_info().await.unwrap().pid, daemon_pid);

    std::fs::write(&pid_file, daemon_pid.to_string()).unwrap();
    drop(client);
    assert_eq!(stop_daemon(&inst.0).await.unwrap(), StopOutcome::Stopped);
}

#[tokio::test]
async fn direct_run_exits_zero_after_shutdown() {
    let inst = TestInstance::new();
    let mut child = tokio::process::Command::new(daemon_exe())
        .arg("--instance")
        .arg(inst.0.name())
        .arg("--no-hid")
        .arg("--log-level")
        .arg("debug")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let client = tokio::time::timeout(WAIT, async {
        loop {
            if let Ok(c) = connect(&inst.0).await {
                break c;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("daemon did not come up");
    client.daemon_shutdown().await.unwrap();
    let status = tokio::time::timeout(WAIT, child.wait())
        .await
        .expect("daemon did not exit after daemon.shutdown")
        .unwrap();
    assert_eq!(status.code(), Some(0));
    assert_eq!(lock::probe(&inst.paths()).unwrap(), LockState::Free);
}
