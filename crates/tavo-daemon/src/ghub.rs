//! G HUB: the guard (its agent fights over the mouse, so the daemon lets go while it runs), and
//! quitting it.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use tavo_ipc::Instance;
use tokio::time::Instant;
use tracing::{info, warn};

use crate::devices::DeviceManager;

/// G HUB's background agent. Its updater alone doesn't touch the mouse.
const AGENT: &str = "lghub_agent.exe";
/// The updater service's program: never ended.
pub const UPDATER: &str = "lghub_updater.exe";
/// How long G HUB's processes get to be gone.
const QUIT_WAIT: Duration = Duration::from_secs(5);

fn named(procs: &[String], name: &str) -> bool {
    procs.iter().any(|p| p.eq_ignore_ascii_case(name))
}

/// Whether G HUB's agent is among the running processes' file names.
pub fn agent_running(procs: &[String]) -> bool {
    named(procs, AGENT)
}

/// Whether G HUB's updater is among the running processes' file names.
pub fn updater_running(procs: &[String]) -> bool {
    named(procs, UPDATER)
}

/// A running process, as a quit sees it.
#[derive(Debug, Clone)]
pub struct Proc {
    pub pid: u32,
    /// Its file name.
    pub name: String,
    /// Its executable's full path; `None` if it can't be read.
    pub path: Option<PathBuf>,
}

/// What quitting G HUB asks of the system: Windows, or a made-up list in tests.
pub trait Processes: Send + Sync {
    fn list(&self) -> Vec<Proc>;
    /// Ends the process holding `pid`, only if it still runs `path`.
    fn end(&self, pid: u32, path: &Path);
    /// G HUB's install folder; `None` if it can't be found.
    fn install_folder(&self) -> Option<PathBuf>;
}

/// Sees and ends nothing: for instances that may not quit G HUB.
pub struct NoProcesses;

impl Processes for NoProcesses {
    fn list(&self) -> Vec<Proc> {
        Vec::new()
    }

    fn end(&self, _: u32, _: &Path) {}

    fn install_folder(&self) -> Option<PathBuf> {
        None
    }
}

/// A path's components, lowercased.
fn parts(path: &Path) -> Vec<String> {
    let text = path.to_string_lossy().to_lowercase();
    let parts = text.split(['\\', '/']).filter(|p| !p.is_empty());
    parts.map(str::to_owned).collect()
}

fn inside(path: &[String], folder: &[String]) -> bool {
    path.len() > folder.len() && path.starts_with(folder) && !path.iter().any(|p| p == "..")
}

/// The processes to end: those whose executable is inside `folder`, by path alone (our CLI is
/// named like G HUB's window). Never the updater, and nothing in `own`, our programs' folder.
fn targets<'a>(procs: &'a [Proc], folder: &Path, own: Option<&Path>) -> Vec<(&'a Proc, &'a Path)> {
    let (folder, own) = (parts(folder), own.map(parts));
    (procs.iter())
        .filter_map(|proc| Some((proc, proc.path.as_deref()?)))
        .filter(|(_, path)| {
            let path = parts(path);
            inside(&path, &folder)
                && path.last().is_none_or(|name| name != UPDATER)
                && !own.as_ref().is_some_and(|own| inside(&path, own))
        })
        .collect()
}

/// Quits G HUB, for the default instance only.
pub struct Quitter {
    allowed: bool,
    procs: Arc<dyn Processes>,
}

impl Quitter {
    /// An instance that doesn't open the mouse has no business ending G HUB.
    pub fn new(instance: &Instance, no_hid: bool, procs: Arc<dyn Processes>) -> Quitter {
        Quitter {
            allowed: instance.is_default() && !no_hid,
            procs,
        }
    }

    /// Ends G HUB's processes and waits for them to go; `true` if there was one to end. The error
    /// names a process still there after [`QUIT_WAIT`].
    async fn quit(&self) -> Result<bool, String> {
        if !self.allowed {
            return Err("only the default instance quits G HUB".into());
        }
        let folder = self.procs.install_folder();
        let folder = folder.ok_or("couldn't find G HUB's install folder")?;
        // Everything under the folder gets ended, so a relative or broad one is refused.
        let named_logitech =
            (folder.file_name()).is_some_and(|name| name.eq_ignore_ascii_case("LGHUB"));
        if !folder.is_absolute() || !named_logitech {
            return Err(format!(
                "G HUB's install folder '{}' isn't a full path to an LGHUB folder",
                folder.display()
            ));
        }
        let own = std::env::current_exe().ok();
        let own = own.as_deref().and_then(Path::parent);
        let deadline = Instant::now() + QUIT_WAIT;
        let mut ended = BTreeSet::new();
        loop {
            let procs = self.procs.list();
            let left = targets(&procs, &folder, own);
            // An agent whose path can't be read is never ended, but G HUB isn't gone while it runs.
            let agent = (procs.iter()).find(|p| p.name.eq_ignore_ascii_case(AGENT));
            let Some(stays) = agent.or_else(|| left.first().map(|(proc, _)| *proc)) else {
                return Ok(!ended.is_empty());
            };
            if Instant::now() >= deadline {
                return Err(format!("{} didn't exit within 5 s", stays.name));
            }
            for (proc, path) in left {
                if ended.insert(proc.pid) {
                    info!(pid = proc.pid, name = proc.name, "ending a G HUB process");
                    self.procs.end(proc.pid, path);
                }
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }
}

/// Quits G HUB and has the devices look again at once.
pub async fn quit(quitter: &Quitter, devices: &DeviceManager) -> Result<(), String> {
    if quitter.quit().await? {
        devices.ghub_quit();
    }
    Ok(())
}

/// `quit_ghub_on_start`: one try, when the daemon starts.
pub async fn quit_on_start(on: bool, quitter: Arc<Quitter>, devices: DeviceManager) {
    if on && let Err(error) = quit(&quitter, &devices).await {
        warn!(%error, "couldn't quit G HUB at start");
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use tokio::sync::broadcast;

    use super::*;
    use crate::devices::NoDevices;

    /// A made-up install folder.
    const FOLDER: &str = r"X:\Apps\LGHUB";

    /// A made-up process list; ending one removes it.
    #[derive(Default)]
    struct Fake {
        procs: Mutex<Vec<Proc>>,
        ended: Mutex<Vec<u32>>,
        /// Processes that don't go when ended.
        stuck: Vec<u32>,
        /// The install folder, if not [`FOLDER`].
        folder: Option<&'static str>,
    }

    impl Processes for Fake {
        fn list(&self) -> Vec<Proc> {
            self.procs.lock().unwrap().clone()
        }

        fn end(&self, pid: u32, _: &Path) {
            self.ended.lock().unwrap().push(pid);
            if !self.stuck.contains(&pid) {
                self.procs.lock().unwrap().retain(|p| p.pid != pid);
            }
        }

        fn install_folder(&self) -> Option<PathBuf> {
            Some(self.folder.unwrap_or(FOLDER).into())
        }
    }

    /// Processes numbered from 1; a path without a `\` is one that can't be read.
    fn fake(paths: &[&str]) -> Fake {
        let procs = (paths.iter().zip(1..))
            .map(|(path, pid)| Proc {
                pid,
                name: path.rsplit('\\').next().unwrap().to_owned(),
                path: path.contains('\\').then(|| path.into()),
            })
            .collect();
        Fake {
            procs: Mutex::new(procs),
            ..Fake::default()
        }
    }

    async fn run(fake: Fake) -> (Result<bool, String>, Vec<u32>) {
        let fake = Arc::new(fake);
        let quitter = Quitter::new(&Instance::default_instance(), false, fake.clone());
        let result = quitter.quit().await;
        let ended = fake.ended.lock().unwrap().clone();
        (result, ended)
    }

    #[tokio::test(start_paused = true)]
    async fn our_cli_is_never_a_target() {
        let ours = fake(&[
            r"X:\Tools\tavo\tavo.exe",
            r"X:\Tools\tavo\tavod.exe",
            r"X:\Apps\LGHUB\lghub.exe",
        ]);
        assert_eq!(run(ours).await, (Ok(true), vec![3]));
        // Even installed inside G HUB's folder, what sits with the daemon is left alone.
        let own = Path::new(r"X:\Apps\LGHUB\ours");
        let procs = fake(&[r"X:\Apps\LGHUB\ours\tavo.exe"]).list();
        assert!(targets(&procs, Path::new(FOLDER), Some(own)).is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn only_ghub_folder_processes_are_chosen() {
        let mixed = fake(&[
            r"x:\apps\lghub\LGHUB_AGENT.EXE",
            r"X:\Apps\LGHUB\sub\helper.exe",
            r"X:\Apps\LGHUB-other\lghub_agent2.exe",
            r"X:\Apps\LGHUB\..\elsewhere.exe",
            r"X:\Elsewhere\lghub_system_tray.exe",
            "unreadable.exe",
        ]);
        assert_eq!(run(mixed).await, (Ok(true), vec![1, 2]));

        let stuck = Fake {
            stuck: vec![1],
            ..fake(&[r"X:\Apps\LGHUB\lghub_system_tray.exe"])
        };
        let why = "lghub_system_tray.exe didn't exit within 5 s".to_owned();
        assert_eq!(run(stuck).await, (Err(why), vec![1]));

        // An agent that can't be read is not ended, and G HUB isn't gone.
        let why = "lghub_agent.exe didn't exit within 5 s".to_owned();
        assert_eq!(run(fake(&["lghub_agent.exe"])).await, (Err(why), vec![]));
    }

    #[tokio::test(start_paused = true)]
    async fn only_an_absolute_logitech_folder_is_trusted() {
        let in_folder = |folder, paths: &[&str]| Fake {
            folder: Some(folder),
            ..fake(paths)
        };
        let bad: [(&str, &[&str]); 4] = [
            ("", &[r"C:\lghub_agent.exe"]),
            ("LGHUB", &[r"LGHUB\lghub_agent.exe"]),
            (r"C:\", &[r"C:\lghub_agent.exe", r"C:\Windows\explorer.exe"]),
            (
                r"D:\Apps",
                &[r"D:\Apps\lghub_agent.exe", r"D:\Apps\game.exe"],
            ),
        ];
        for (folder, paths) in bad {
            let (result, ended) = run(in_folder(folder, paths)).await;
            let why = format!("G HUB's install folder '{folder}' isn't a full path");
            assert!(result.unwrap_err().starts_with(&why), "{folder}");
            assert!(ended.is_empty(), "{folder}");
        }
        let normal = in_folder(r"x:\apps\lghub", &[r"X:\Apps\LGHUB\lghub_agent.exe"]);
        assert_eq!(run(normal).await, (Ok(true), vec![1]));
    }

    #[tokio::test(start_paused = true)]
    async fn updater_alone_is_left_running() {
        let updater = fake(&[r"X:\Apps\LGHUB\LGHUB_Updater.exe"]);
        assert_eq!(run(updater).await, (Ok(false), vec![]));
    }

    #[tokio::test(start_paused = true)]
    async fn only_the_default_instance_quits() {
        let fake = Arc::new(fake(&[r"X:\Apps\LGHUB\lghub_agent.exe"]));
        let dir = tempfile::tempdir().unwrap();
        let paths = tavo_ipc::Paths::for_dir(dir.path().to_owned());
        let events = broadcast::channel(4).0;
        let devices = DeviceManager::start(Arc::new(NoDevices), events, &paths, |_| None);
        let dev = Instance::new("dev").unwrap();
        let default = Instance::default_instance();
        for (instance, no_hid) in [(&dev, false), (&default, true)] {
            let quitter = Arc::new(Quitter::new(instance, no_hid, fake.clone()));
            let refused = quit(&quitter, &devices).await.unwrap_err();
            assert_eq!(refused, "only the default instance quits G HUB");
            quit_on_start(true, quitter, devices.clone()).await;
        }
        // Off (the default), even the default instance leaves G HUB alone.
        let quitter = Arc::new(Quitter::new(&default, false, fake.clone()));
        quit_on_start(false, quitter, devices).await;
        assert!(fake.ended.lock().unwrap().is_empty());
    }

    #[test]
    fn ghub_guard() {
        assert!(agent_running(&["LGHUB_AGENT.EXE".into()]));
        assert!(!agent_running(&["lghub_updater.exe".into()]));
    }
}
