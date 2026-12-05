//! Starting, stopping and compatibility-checking the daemon from a client.

use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use crate::autostart::{TASK_NAME, autostart_task_exists};
use crate::lock::{self, LockState};
use crate::protocol_compatible;
use crate::{
    Client, ConnectError, DaemonInfo, Instance, TavoApiClient, PROTOCOL_VERSION, Paths, connect,
};

/// The daemon's exit code when the instance lock is already held.
pub const EXIT_ALREADY_RUNNING: i32 = 3;
/// Environment variable overriding the daemon executable path.
pub const DAEMON_EXE_ENV: &str = "TAVOD_PATH";

const DAEMON_EXE_NAME: &str = "tavod.exe";
const START_TIMEOUT: Duration = Duration::from_secs(5);
/// How long [`stop_daemon`] waits for the daemon to release its lock after `daemon.shutdown`.
/// The daemon keeps its own worst-case shutdown below this.
pub const STOP_TIMEOUT: Duration = Duration::from_secs(10);
/// How long [`stop_daemon`] then waits for the tray to close (it closes when its connection ends).
pub const TRAY_STOP_TIMEOUT: Duration = Duration::from_secs(3);
const FORCE_STOP_TIMEOUT: Duration = Duration::from_secs(5);
/// How long `force_stop` waits for the PID file to name a verifiable daemon (a just-started
/// daemon writes it right after taking the lock).
const FORCE_VERIFY_TIMEOUT: Duration = Duration::from_secs(1);

/// How to start the daemon.
#[derive(Debug, Clone, Default)]
pub struct StartOptions {
    /// Explicit daemon executable; overrides `TAVOD_PATH` and the default lookup.
    pub daemon_exe: Option<PathBuf>,
}

/// Environment variable overriding the tray executable path.
pub const TRAY_EXE_ENV: &str = "TAVO_TRAY_PATH";
/// Environment variable overriding the GUI executable path.
pub const GUI_EXE_ENV: &str = "TAVO_GUI_PATH";

/// Finds a sibling program: `env_var`'s path when set and not empty, else `name` next to the
/// current executable. `None` when that file doesn't exist. An elevated process ignores
/// `env_var`: it is user-writable, and whatever it names would run as admin.
pub fn find_exe(env_var: &str, name: &str) -> Option<PathBuf> {
    let exe = std::env::current_exe().ok();
    find_exe_from(
        std::env::var_os(env_var),
        crate::is_elevated(),
        exe.as_deref().and_then(Path::parent),
        name,
    )
}

fn find_exe_from(
    env_value: Option<OsString>,
    elevated: bool,
    exe_dir: Option<&Path>,
    name: &str,
) -> Option<PathBuf> {
    let path = match env_value.filter(|v| !elevated && !v.is_empty()) {
        Some(v) => PathBuf::from(v),
        None => exe_dir?.join(name),
    };
    path.is_file().then_some(path)
}

/// Resolves the daemon executable: option, then `TAVOD_PATH`, then next to the current
/// executable, then `tavod.exe` on `PATH`.
pub fn daemon_exe(opts: &StartOptions) -> PathBuf {
    if let Some(p) = &opts.daemon_exe {
        return p.clone();
    }
    if let Some(p) = std::env::var_os(DAEMON_EXE_ENV).filter(|p| !p.is_empty()) {
        return PathBuf::from(p);
    }
    if let Some(sibling) = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|d| d.join(DAEMON_EXE_NAME)))
        .filter(|p| p.exists())
    {
        return sibling;
    }
    PathBuf::from(DAEMON_EXE_NAME)
}

/// Why [`connect_or_start`] failed.
#[derive(Debug, thiserror::Error)]
pub enum StartError {
    #[error("could not start the daemon: {0}")]
    Spawn(io::Error),
    #[error("the daemon did not come up within 5 seconds; see the logs in {}", log_dir.display())]
    Timeout { log_dir: PathBuf },
    #[error("the daemon exited at startup ({}); see the logs in {}", exit_description(*code), log_dir.display())]
    Exited { code: Option<i32>, log_dir: PathBuf },
    #[error(transparent)]
    Connect(ConnectError),
}

fn exit_description(code: Option<i32>) -> String {
    code.map_or_else(|| "no exit code".to_owned(), |c| format!("exit code {c}"))
}

/// The daemon command line for exactly `instance` (always passed, so a `TAVO_INSTANCE` in the
/// environment can't redirect it), with stdio to null and a working directory that isn't the
/// client's (the daemon would keep it busy for its whole life).
fn daemon_command(instance: &Instance, exe: &Path) -> std::process::Command {
    use std::process::{Command, Stdio};
    let mut cmd = Command::new(exe);
    cmd.arg("--instance")
        .arg(instance.name())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    match exe.parent().filter(|dir| exe.is_absolute() && dir.is_dir()) {
        Some(dir) => cmd.current_dir(dir),
        None => cmd.current_dir(std::env::temp_dir()),
    };
    cmd
}

/// Spawns the daemon detached, without a console (see [`daemon_command`]).
#[cfg(windows)]
fn spawn_daemon(instance: &Instance, opts: &StartOptions) -> io::Result<std::process::Child> {
    spawn_detached(&mut daemon_command(instance, &daemon_exe(opts)))
}

/// Spawns `cmd` detached: no console, its own process group, and outside a kill-on-close job
/// the caller may run in when the job allows it. The caller sets stdio and working directory.
#[cfg(windows)]
pub fn spawn_detached(cmd: &mut std::process::Command) -> io::Result<std::process::Child> {
    use std::os::windows::process::CommandExt;
    const DETACHED_PROCESS: u32 = 0x0000_0008;
    const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
    // Outlive a kill-on-close job the client may run in (e.g. under `cargo run`).
    const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;
    let flags = DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP;
    match cmd
        .creation_flags(flags | CREATE_BREAKAWAY_FROM_JOB)
        .spawn()
    {
        // The client's job forbids breakaway: start inside it.
        Err(e) if e.kind() == io::ErrorKind::PermissionDenied => cmd.creation_flags(flags).spawn(),
        spawned => spawned,
    }
}

/// Connects to the daemon, spawning it detached first when it is not running.
pub async fn connect_or_start(
    instance: &Instance,
    opts: &StartOptions,
) -> Result<Client, StartError> {
    match connect(instance).await {
        Ok(c) => return Ok(c),
        Err(ConnectError::NotRunning) => {}
        Err(e) => return Err(StartError::Connect(e)),
    }
    // With the autostart task registered the daemon must start through it (elevated); there is
    // no child to watch then.
    let mut child = if *instance == Instance::default_instance() && autostart_task_exists() {
        use std::os::windows::process::CommandExt;
        let status = std::process::Command::new("schtasks")
            .args(["/run", "/tn", TASK_NAME])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
            .status()
            .map_err(StartError::Spawn)?;
        if !status.success() {
            return Err(StartError::Spawn(io::Error::other(format!(
                "schtasks /run exited with {status}"
            ))));
        }
        None
    } else {
        Some(spawn_daemon(instance, opts).map_err(StartError::Spawn)?)
    };
    let log_dir = || {
        Paths::for_instance(instance)
            .map(|p| p.log_dir)
            .unwrap_or_default()
    };
    let deadline = Instant::now() + START_TIMEOUT;
    let mut delay = Duration::from_millis(50);
    loop {
        tokio::time::sleep(delay).await;
        // A just-starting daemon may yield "not found" or "busy"; retry on any error.
        if let Ok(c) = connect(instance).await {
            return Ok(c);
        }
        // Report a daemon that died at startup now rather than at the deadline. Exiting with
        // "already running" means another start won the race: keep connecting to that one.
        if let Some(status) = child.as_mut().and_then(|c| c.try_wait().ok().flatten()) {
            child = None;
            if status.code() != Some(EXIT_ALREADY_RUNNING) {
                return Err(StartError::Exited {
                    code: status.code(),
                    log_dir: log_dir(),
                });
            }
        }
        if Instant::now() >= deadline {
            return Err(StartError::Timeout { log_dir: log_dir() });
        }
        delay = (delay * 2).min(Duration::from_millis(500));
    }
}

/// The daemon speaks an incompatible protocol version.
#[derive(Debug, thiserror::Error)]
#[error("tavod speaks protocol {daemon}, this client expects {ours}; run `tavo daemon restart`")]
pub struct Incompatible {
    pub daemon: String,
    pub ours: &'static str,
}

/// Why [`ensure_compatible`] failed.
#[derive(Debug, thiserror::Error)]
pub enum CompatError {
    #[error("asking the daemon for its info failed: {0}")]
    Rpc(#[from] jsonrpsee::core::ClientError),
    #[error(transparent)]
    Incompatible(#[from] Incompatible),
}

/// Fetches `daemon.info` and checks the protocol version.
pub async fn ensure_compatible(client: &Client) -> Result<DaemonInfo, CompatError> {
    let info = client.daemon_info().await?;
    if protocol_compatible(&info.protocol_version) {
        Ok(info)
    } else {
        Err(Incompatible {
            daemon: info.protocol_version,
            ours: PROTOCOL_VERSION,
        }
        .into())
    }
}

/// What a stop request found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopOutcome {
    Stopped,
    /// The daemon stopped, but the tray still held its lock after [`TRAY_STOP_TIMEOUT`].
    StoppedTrayOpen,
    NotRunning,
}

/// Why stopping failed.
#[derive(Debug, thiserror::Error)]
pub enum StopError {
    #[error(transparent)]
    Connect(ConnectError),
    #[error("asking the daemon to shut down failed: {0}")]
    Rpc(#[from] jsonrpsee::core::ClientError),
    #[error("the daemon did not exit in time")]
    Timeout,
    #[error("the daemon holds the lock but its pid is unknown")]
    UnknownPid,
    #[error(
        "the daemon holds the lock, but pid {pid} from the PID file is not provably it \
         (not tavod.exe, or started after the file was written); not killing it"
    )]
    UnverifiedPid { pid: u32 },
    #[error(transparent)]
    Io(#[from] io::Error),
}

async fn wait_free(paths: &Paths, limit: Duration) -> Result<(), StopError> {
    let deadline = Instant::now() + limit;
    loop {
        if matches!(lock::probe(paths)?, LockState::Free) {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err(StopError::Timeout);
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// Waits up to `limit` for the tray to release its lock; `true` once it's free.
async fn wait_tray_free(paths: &Paths, limit: Duration) -> io::Result<bool> {
    let deadline = Instant::now() + limit;
    loop {
        if matches!(lock::probe_tray(paths)?, LockState::Free) {
            return Ok(true);
        }
        if Instant::now() >= deadline {
            return Ok(false);
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// Asks the daemon to shut down and waits until it releases the instance lock, then gives the tray
/// [`TRAY_STOP_TIMEOUT`] to close, so its exe isn't locked either. A tray that stays open doesn't
/// fail the stop.
pub async fn stop_daemon(instance: &Instance) -> Result<StopOutcome, StopError> {
    let client = match connect(instance).await {
        Ok(c) => c,
        Err(ConnectError::NotRunning) => return Ok(StopOutcome::NotRunning),
        Err(e) => return Err(StopError::Connect(e)),
    };
    client.daemon_shutdown().await?;
    drop(client);
    let paths = Paths::for_instance(instance)?;
    wait_free(&paths, STOP_TIMEOUT).await?;
    if wait_tray_free(&paths, TRAY_STOP_TIMEOUT).await? {
        Ok(StopOutcome::Stopped)
    } else {
        Ok(StopOutcome::StoppedTrayOpen)
    }
}

/// Whether a process is provably the daemon that wrote the PID file: its executable is
/// `tavod.exe`, and it was created no later than the PID file was written (a process created
/// afterwards got a reused PID).
fn is_daemon_process(image: &Path, created: SystemTime, pid_written: SystemTime) -> bool {
    let is_daemon_exe = image
        .file_name()
        .is_some_and(|name| name.eq_ignore_ascii_case(DAEMON_EXE_NAME));
    is_daemon_exe && created <= pid_written
}

/// Opens `pid` if it is provably the lock holder's process (see [`is_daemon_process`]) and the
/// PID file still names it. The returned handle pins the process, so the PID can't be reused
/// before it is terminated.
#[cfg(windows)]
fn open_daemon_process(paths: &Paths, pid: u32) -> Option<crate::win32::Process> {
    let written = std::fs::metadata(&paths.pid_file).ok()?.modified().ok()?;
    let process = crate::win32::Process::open(pid).ok()?;
    let image = process.image_path().ok()?;
    let created = process.creation_time().ok()?;
    let unchanged = lock::read_pid(paths) == Some(pid);
    (unchanged && is_daemon_process(&image, created, written)).then_some(process)
}

/// Kills the daemon process holding the instance lock.
///
/// Kills only a process that is provably the lock holder: the lock must be held, and the PID in
/// the PID file must belong to a `tavod.exe` that started before the file was written. A
/// stale PID (left by a killed daemon, or read while a new daemon has the lock but hasn't
/// written its PID yet) is re-checked for a moment and then refused rather than killed.
#[cfg(windows)]
pub fn force_stop(instance: &Instance) -> Result<StopOutcome, StopError> {
    let paths = Paths::for_instance(instance)?;
    let verify_deadline = Instant::now() + FORCE_VERIFY_TIMEOUT;
    let process = loop {
        let pid = match lock::probe(&paths)? {
            LockState::Free => return Ok(StopOutcome::NotRunning),
            LockState::Held { pid } => pid,
        };
        if let Some(process) = pid.and_then(|pid| open_daemon_process(&paths, pid)) {
            break process;
        }
        if Instant::now() >= verify_deadline {
            return Err(match pid {
                None => StopError::UnknownPid,
                Some(pid) => StopError::UnverifiedPid { pid },
            });
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    if let Err(e) = process.terminate(1) {
        // It may have exited on its own in the meantime.
        if matches!(lock::probe(&paths)?, LockState::Free) {
            return Ok(StopOutcome::Stopped);
        }
        return Err(StopError::Io(e));
    }
    drop(process);
    let deadline = Instant::now() + FORCE_STOP_TIMEOUT;
    while !matches!(lock::probe(&paths)?, LockState::Free) {
        if Instant::now() >= deadline {
            return Err(StopError::Timeout);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Ok(StopOutcome::Stopped)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::unique_instance;

    struct CleanInstance(Instance);
    impl Drop for CleanInstance {
        fn drop(&mut self) {
            if let Ok(p) = Paths::for_instance(&self.0) {
                let _ = std::fs::remove_dir_all(p.instance_dir);
            }
        }
    }

    #[test]
    fn daemon_exe_prefers_explicit_option() {
        let opts = StartOptions {
            daemon_exe: Some(PathBuf::from(r"C:\x\tavod.exe")),
        };
        assert_eq!(daemon_exe(&opts), PathBuf::from(r"C:\x\tavod.exe"));
    }

    /// A temp dir holding empty files with the given names.
    fn exe_dir(names: &[&str]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        for name in names {
            std::fs::write(dir.path().join(name), "").unwrap();
        }
        dir
    }

    #[test]
    fn find_exe_env_wins_when_it_exists() {
        let dir = exe_dir(&["a.exe", "b.exe"]);
        let a = dir.path().join("a.exe");
        let found = find_exe_from(Some(a.clone().into()), false, Some(dir.path()), "b.exe");
        assert_eq!(found, Some(a));
    }

    #[test]
    fn find_exe_missing_env_file_is_none() {
        let dir = exe_dir(&["b.exe"]);
        let missing = dir.path().join("a.exe");
        assert_eq!(
            find_exe_from(Some(missing.into()), false, Some(dir.path()), "b.exe"),
            None
        );
    }

    #[test]
    fn find_exe_sibling() {
        let dir = exe_dir(&["b.exe"]);
        assert_eq!(
            find_exe_from(None, false, Some(dir.path()), "b.exe"),
            Some(dir.path().join("b.exe"))
        );
    }

    #[test]
    fn find_exe_nothing() {
        let dir = exe_dir(&[]);
        assert_eq!(find_exe_from(None, false, Some(dir.path()), "b.exe"), None);
        assert_eq!(find_exe_from(None, false, None, "b.exe"), None);
    }

    #[test]
    fn find_exe_empty_env_is_ignored() {
        let dir = exe_dir(&["b.exe"]);
        assert_eq!(
            find_exe_from(Some("".into()), false, Some(dir.path()), "b.exe"),
            Some(dir.path().join("b.exe"))
        );
    }

    #[test]
    fn find_exe_elevated_ignores_env() {
        let dir = exe_dir(&["a.exe", "b.exe"]);
        let a = dir.path().join("a.exe");
        assert_eq!(
            find_exe_from(Some(a.into()), true, Some(dir.path()), "b.exe"),
            Some(dir.path().join("b.exe"))
        );
    }

    #[tokio::test]
    async fn wait_tray_free_sees_release_and_times_out() {
        let inst = CleanInstance(unique_instance());
        let paths = Paths::for_instance(&inst.0).unwrap();
        assert!(
            wait_tray_free(&paths, Duration::from_millis(300))
                .await
                .unwrap()
        );
        let held = lock::acquire_tray(&paths).unwrap();
        assert!(
            !wait_tray_free(&paths, Duration::from_millis(300))
                .await
                .unwrap()
        );
        let release = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(200));
            drop(held);
        });
        assert!(
            wait_tray_free(&paths, Duration::from_secs(2))
                .await
                .unwrap()
        );
        release.join().unwrap();
    }

    #[test]
    fn incompatible_message() {
        let e = Incompatible {
            daemon: "9.0".into(),
            ours: "1.0",
        };
        assert_eq!(
            e.to_string(),
            "tavod speaks protocol 9.0, this client expects 1.0; run `tavo daemon restart`"
        );
    }

    #[test]
    fn daemon_process_check() {
        let t0 = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000);
        let later = t0 + Duration::from_secs(1);
        let daemon = Path::new(r"C:\x\tavod.exe");
        assert!(is_daemon_process(daemon, t0, later));
        assert!(is_daemon_process(daemon, t0, t0));
        assert!(is_daemon_process(Path::new(r"C:\x\TAVOD.EXE"), t0, later));
        // A process created after the PID file was written has a reused PID.
        assert!(!is_daemon_process(daemon, later, t0));
        assert!(!is_daemon_process(
            Path::new(r"C:\x\notepad.exe"),
            t0,
            later
        ));
    }

    /// A PID file naming some unrelated live process (a reused PID) is never trusted.
    #[cfg(windows)]
    #[test]
    fn open_daemon_process_rejects_other_processes() {
        let inst = CleanInstance(unique_instance());
        let paths = Paths::for_instance(&inst.0).unwrap();
        let mut sleeper = std::process::Command::new("ping")
            .args(["-n", "30", "127.0.0.1"])
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        std::fs::write(&paths.pid_file, sleeper.id().to_string()).unwrap();
        assert!(open_daemon_process(&paths, sleeper.id()).is_none());
        // Our own test binary isn't tavod.exe either.
        std::fs::write(&paths.pid_file, std::process::id().to_string()).unwrap();
        assert!(open_daemon_process(&paths, std::process::id()).is_none());
        sleeper.kill().unwrap();
        sleeper.wait().unwrap();
    }

    #[test]
    fn daemon_command_always_names_the_instance_and_leaves_the_cwd() {
        let exe = std::env::current_exe().unwrap();
        for instance in [Instance::default_instance(), Instance::new("dev").unwrap()] {
            let cmd = daemon_command(&instance, &exe);
            let args: Vec<_> = cmd.get_args().collect();
            assert_eq!(args, ["--instance", instance.name()]);
            assert_eq!(cmd.get_current_dir(), exe.parent());
        }
        let bare = daemon_command(&Instance::default_instance(), Path::new("tavod.exe"));
        assert_eq!(bare.get_current_dir(), Some(std::env::temp_dir().as_path()));
    }

    /// A daemon that exits at once is reported with its exit code, well before the 5 s start
    /// timeout. The stand-in is this test binary, which rejects `--instance` and exits non-zero.
    #[cfg(windows)]
    #[tokio::test]
    async fn early_daemon_exit_is_reported_at_once() {
        let inst = CleanInstance(unique_instance());
        let opts = StartOptions {
            daemon_exe: Some(std::env::current_exe().unwrap()),
        };
        let started = Instant::now();
        let result = connect_or_start(&inst.0, &opts).await;
        match result {
            Err(StartError::Exited {
                code: Some(code), ..
            }) => {
                assert_ne!(code, 0);
                assert_ne!(code, EXIT_ALREADY_RUNNING);
            }
            other => panic!("expected Exited, got {:?}", other.map(drop)),
        }
        assert!(started.elapsed() < START_TIMEOUT, "{:?}", started.elapsed());
    }

    #[tokio::test]
    async fn stop_without_daemon_is_not_running() {
        let inst = CleanInstance(unique_instance());
        assert!(matches!(
            stop_daemon(&inst.0).await.unwrap(),
            StopOutcome::NotRunning
        ));
        assert!(matches!(
            force_stop(&inst.0).unwrap(),
            StopOutcome::NotRunning
        ));
    }
}
