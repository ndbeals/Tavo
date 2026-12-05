//! Daemon instances: names, per-instance paths, the config folder and the IPC endpoint name.

use std::ffi::OsStr;
use std::io;
use std::path::{Component, Path, PathBuf};

/// Environment variable selecting a non-default instance.
pub const INSTANCE_ENV: &str = "TAVO_INSTANCE";

/// Environment variable that moves the default instance's config folder (`--config-dir` wins).
pub const CONFIG_DIR_ENV: &str = "TAVO_CONFIG_DIR";

/// A named daemon instance (1-32 chars of `[a-z0-9-]`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Instance(String);

/// The instance name is empty, too long or has disallowed characters.
#[derive(Debug, thiserror::Error)]
#[error("invalid instance name {0:?}: expected 1-32 characters of [a-z0-9-]")]
pub struct InvalidInstance(pub String);

impl Instance {
    /// Validates and wraps an instance name.
    pub fn new(name: &str) -> Result<Instance, InvalidInstance> {
        let ok = (1..=32).contains(&name.len())
            && name
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
        if ok {
            Ok(Instance(name.to_owned()))
        } else {
            Err(InvalidInstance(name.to_owned()))
        }
    }

    /// The default instance (name `default`).
    pub fn default_instance() -> Instance {
        Instance("default".to_owned())
    }

    /// `INSTANCE_ENV` if set, else the default instance.
    pub fn from_env() -> Result<Instance, InvalidInstance> {
        Self::from_env_value(std::env::var(INSTANCE_ENV).ok().as_deref())
    }

    fn from_env_value(value: Option<&str>) -> Result<Instance, InvalidInstance> {
        value.map_or_else(|| Ok(Self::default_instance()), Instance::new)
    }

    /// Whether this is the default instance.
    pub fn is_default(&self) -> bool {
        self.0 == "default"
    }

    /// The instance name.
    pub fn name(&self) -> &str {
        &self.0
    }
}

/// The current OS user's id: on Windows the user SID string (`S-1-5-21-…`), which is unique per
/// account (domain and local accounts included), the same elevated or not, and can't be
/// overridden from the environment. Looked up once per process.
#[cfg(windows)]
pub(crate) fn user_id() -> io::Result<&'static str> {
    static SID: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    if let Some(sid) = SID.get() {
        return Ok(sid);
    }
    let sid = crate::win32::current_user_sid()?;
    Ok(SID.get_or_init(|| sid))
}

/// The current OS user's SID string (`S-1-5-21-…`), for building permissions that admit only
/// this user.
#[cfg(windows)]
pub fn user_sid() -> io::Result<String> {
    user_id().map(str::to_owned)
}

/// Namespaced IPC endpoint name: `tavo-{user SID}-{instance}`, e.g.
/// `tavo-S-1-5-21-1111111111-2222222222-3333333333-1001-default` (on Windows the pipe
/// `\\.\pipe\` + that). Scripts can build it from
/// `[Security.Principal.WindowsIdentity]::GetCurrent().User.Value`.
#[cfg(windows)]
pub fn endpoint_name(instance: &Instance) -> io::Result<String> {
    Ok(format!("tavo-{}-{}", user_id()?, instance.name()))
}

/// Per-instance filesystem locations.
#[derive(Debug, Clone)]
pub struct Paths {
    pub instance_dir: PathBuf,
    pub log_dir: PathBuf,
    /// Saved problem reports.
    pub report_dir: PathBuf,
    pub lock_file: PathBuf,
    pub pid_file: PathBuf,
    /// The tray's single-instance lock, separate from the daemon's.
    pub tray_lock_file: PathBuf,
    pub tray_pid_file: PathBuf,
    /// The window's single-instance lock.
    pub gui_lock_file: PathBuf,
    pub gui_pid_file: PathBuf,
    /// Passwords and tokens (`secrets.toml`). Never in the config folder, so never in git.
    pub secrets_file: PathBuf,
    /// Each panel's active profile (`state.toml`); never edited by hand.
    pub state_file: PathBuf,
    /// Rolling backups and kept-aside copies of config files.
    pub backup_dir: PathBuf,
}

impl Paths {
    /// Resolves (and creates) the instance directory under the user's local data dir.
    pub fn for_instance(instance: &Instance) -> io::Result<Paths> {
        let dirs = directories::ProjectDirs::from("", "", "tavo")
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no home directory found"))?;
        let root = dirs.data_local_dir().to_path_buf();
        let dir = if instance.is_default() {
            root
        } else {
            root.join("instances").join(instance.name())
        };
        std::fs::create_dir_all(&dir)?;
        Ok(Paths::for_dir(dir))
    }

    /// Paths rooted at an explicit directory (tests).
    pub fn for_dir(instance_dir: PathBuf) -> Paths {
        Paths {
            log_dir: instance_dir.join("logs"),
            report_dir: instance_dir.join("reports"),
            lock_file: instance_dir.join("tavod.lock"),
            pid_file: instance_dir.join("tavod.pid"),
            tray_lock_file: instance_dir.join("tavo-tray.lock"),
            tray_pid_file: instance_dir.join("tavo-tray.pid"),
            gui_lock_file: instance_dir.join("tavo-gui.lock"),
            gui_pid_file: instance_dir.join("tavo-gui.pid"),
            secrets_file: instance_dir.join("secrets.toml"),
            state_file: instance_dir.join("state.toml"),
            backup_dir: instance_dir.join("backups"),
            instance_dir,
        }
    }
}

/// The config folder a daemon uses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigDir {
    pub path: PathBuf,
    /// Chosen by the user (`--config-dir` or [`CONFIG_DIR_ENV`]). A custom folder that's missing
    /// at startup isn't created; the instance's own and the default folder are.
    pub custom: bool,
}

/// Why no config folder could be chosen.
#[derive(Debug, thiserror::Error)]
pub enum ConfigDirError {
    #[error("no home directory found; use --config-dir or TAVO_CONFIG_DIR")]
    NoHome,
    #[error(
        "{} is, or would use, the real config folder or its devices folder, which a non-default \
         instance must not touch",
        .0.display()
    )]
    ProtectedDir(PathBuf),
    #[error("could not check the config folder: {0}")]
    Io(#[from] io::Error),
}

/// Picks the config folder, without creating it.
///
/// The default instance uses `flag`, else [`CONFIG_DIR_ENV`] (when not empty), else the user's
/// config folder. Any other instance uses `config` inside its own instance folder and ignores
/// the variable, so a test daemon can't reach the real config through an inherited variable. It
/// accepts an explicit `flag`, unless that's the real folder (see `choose_config_dir`). An explicit
/// `flag` is made absolute.
pub fn config_dir(
    instance: &Instance,
    paths: &Paths,
    flag: Option<&Path>,
) -> Result<ConfigDir, ConfigDirError> {
    let default_dir = directories::ProjectDirs::from("", "", "tavo")
        .map(|dirs| dirs.config_dir().to_path_buf());
    let env = std::env::var_os(CONFIG_DIR_ENV);
    choose_config_dir(
        instance,
        &paths.instance_dir,
        default_dir.as_deref(),
        env.as_deref(),
        flag,
    )
}

/// [`config_dir`] with its inputs passed in: the instance folder, the user's default config
/// folder (`None` if there's no home) and the variable's value.
///
/// A non-default instance refuses an explicit folder if it, or its `devices` folder, is the default
/// folder or the variable's, or either one's `devices` folder: the instance would read and write
/// the real files. A parent or child of the real folders is fine. Folders are compared after
/// resolving symlinks and `..`, ignoring case, and also when the last parts don't exist yet.
fn choose_config_dir(
    instance: &Instance,
    instance_dir: &Path,
    default_dir: Option<&Path>,
    env: Option<&OsStr>,
    flag: Option<&Path>,
) -> Result<ConfigDir, ConfigDirError> {
    if let Some(flag) = flag
        && flag.as_os_str().is_empty()
    {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "--config-dir is empty").into());
    }
    // A variable that's set but empty counts as not set.
    let env = env.filter(|value| !value.is_empty()).map(Path::new);
    if instance.is_default() {
        return match (flag, env, default_dir) {
            (Some(path), ..) => Ok(custom(&std::path::absolute(path)?)),
            (None, Some(path), _) => Ok(custom(path)),
            (None, None, Some(path)) => Ok(ConfigDir {
                path: path.to_path_buf(),
                custom: false,
            }),
            (None, None, None) => Err(ConfigDirError::NoHome),
        };
    }
    let Some(flag) = flag else {
        return Ok(ConfigDir {
            path: instance_dir.join("config"),
            custom: false,
        });
    };
    let wanted = [resolve(flag)?, resolve(&flag.join(DEVICES))?];
    for protected in default_dir.into_iter().chain(env) {
        let real = [resolve(protected)?, resolve(&protected.join(DEVICES))?];
        let clash = wanted
            .iter()
            .any(|wanted| real.iter().any(|real| same_folder(wanted, real)));
        if clash {
            return Err(ConfigDirError::ProtectedDir(flag.to_path_buf()));
        }
    }
    Ok(custom(&std::path::absolute(flag)?))
}

/// The folder of panel files inside a config folder.
const DEVICES: &str = "devices";

fn custom(path: &Path) -> ConfigDir {
    ConfigDir {
        path: path.to_path_buf(),
        custom: true,
    }
}

/// How many links [`resolve`] follows by hand before giving up (the OS follows existing ones).
const MAX_LINKS: u32 = 40;

/// Where `path` really is, whether or not its last parts exist. The existing part is fully
/// resolved (symlinks, short names, letter case); the rest keeps its names. `..` is handled the
/// way the OS does when it opens the path.
fn resolve(path: &Path) -> io::Result<PathBuf> {
    resolve_from(&std::path::absolute(path)?, 0)
}

fn resolve_from(path: &Path, links: u32) -> io::Result<PathBuf> {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            Component::Prefix(_) | Component::RootDir => out.push(part),
            Component::Normal(name) => {
                out.push(name);
                match std::fs::symlink_metadata(&out) {
                    Ok(_) => match std::fs::canonicalize(&out) {
                        Ok(real) => out = real,
                        // A link to something that doesn't exist: follow it by hand.
                        Err(e) if e.kind() == io::ErrorKind::NotFound => {
                            if links >= MAX_LINKS {
                                return Err(io::Error::other("too many levels of symbolic links"));
                            }
                            let target = std::fs::read_link(&out)?;
                            let base = out.parent().unwrap_or(Path::new("")).join(target);
                            out = resolve_from(&base, links + 1)?;
                        }
                        Err(e) => return Err(e),
                    },
                    Err(e)
                        if matches!(
                            e.kind(),
                            io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
                        ) => {}
                    Err(e) => return Err(e),
                }
            }
        }
    }
    Ok(out)
}

/// Whether two resolved folders are the same one, ignoring case and the `\\?\` prefix that
/// resolving adds.
fn same_folder(a: &Path, b: &Path) -> bool {
    fn key(path: &Path) -> String {
        let text = path.to_string_lossy();
        let text = match text.strip_prefix(r"\\?\UNC\") {
            Some(rest) => format!(r"\\{rest}"),
            None => text.strip_prefix(r"\\?\").unwrap_or(&text).to_owned(),
        };
        text.to_lowercase()
    }
    key(a) == key(b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn instance_names() {
        assert!(Instance::new("test-1").is_ok());
        assert!(Instance::new("").is_err());
        assert!(Instance::new("Bad Name").is_err());
        assert!(Instance::new(&"a".repeat(33)).is_err());
        assert!(Instance::default_instance().is_default());
    }

    #[cfg(windows)]
    #[test]
    fn endpoint_name_is_sid_and_instance() {
        let sid = crate::win32::current_user_sid().unwrap();
        let default = endpoint_name(&Instance::default_instance()).unwrap();
        assert_eq!(default, format!("tavo-{sid}-default"));
        assert_ne!(
            endpoint_name(&Instance::new("a").unwrap()).unwrap(),
            endpoint_name(&Instance::new("b").unwrap()).unwrap()
        );
    }

    /// The README's PowerShell one-liner computes the same name.
    #[cfg(windows)]
    #[test]
    fn readme_powershell_name_matches() {
        let out = std::process::Command::new("powershell")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                "\"tavo-$([Security.Principal.WindowsIdentity]::GetCurrent().User.Value)-default\"",
            ])
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        let from_ps = String::from_utf8_lossy(&out.stdout).trim().to_owned();
        assert_eq!(
            from_ps,
            endpoint_name(&Instance::default_instance()).unwrap()
        );
        let readme = include_str!("../../../schema/README.md");
        assert!(
            readme.contains(
                "tavo-$([Security.Principal.WindowsIdentity]::GetCurrent().User.Value)-default"
            ),
            "README.md no longer shows the PowerShell name expression tested here"
        );
    }

    #[test]
    fn env_value() {
        assert!(Instance::from_env_value(None).unwrap().is_default());
        assert_eq!(Instance::from_env_value(Some("dev")).unwrap().name(), "dev");
        assert!(Instance::from_env_value(Some("Bad")).is_err());
    }

    #[test]
    fn paths_layout() {
        let p = Paths::for_dir(PathBuf::from("x"));
        assert_eq!(p.log_dir, PathBuf::from("x").join("logs"));
        assert_eq!(p.report_dir, PathBuf::from("x").join("reports"));
        assert_eq!(p.pid_file, PathBuf::from("x").join("tavod.pid"));
        assert_eq!(p.gui_lock_file, PathBuf::from("x").join("tavo-gui.lock"));
        assert_eq!(p.gui_pid_file, PathBuf::from("x").join("tavo-gui.pid"));
        assert_eq!(p.secrets_file, PathBuf::from("x").join("secrets.toml"));
        assert_eq!(p.state_file, PathBuf::from("x").join("state.toml"));
        assert_eq!(p.backup_dir, PathBuf::from("x").join("backups"));
    }

    fn choose(
        instance: &Instance,
        root: &Path,
        default_dir: Option<&Path>,
        env: Option<&Path>,
        flag: Option<&Path>,
    ) -> Result<ConfigDir, ConfigDirError> {
        choose_config_dir(
            instance,
            &root.join("instance"),
            default_dir,
            env.map(Path::as_os_str),
            flag,
        )
    }

    fn is_protected(result: &Result<ConfigDir, ConfigDirError>) -> bool {
        matches!(result, Err(ConfigDirError::ProtectedDir(_)))
    }

    #[test]
    fn the_default_instance_takes_flag_then_variable_then_default() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let (default, env, flag) = (root.join("default"), root.join("env"), root.join("flag"));
        let me = Instance::default_instance();

        let got = choose(&me, root, Some(&default), Some(&env), Some(&flag)).unwrap();
        assert_eq!(
            got,
            ConfigDir {
                path: flag.clone(),
                custom: true
            }
        );
        let got = choose(&me, root, Some(&default), Some(&env), None).unwrap();
        assert_eq!(
            got,
            ConfigDir {
                path: env,
                custom: true
            }
        );
        // Set but empty counts as not set.
        let got = choose(&me, root, Some(&default), Some(Path::new("")), None).unwrap();
        assert_eq!(
            got,
            ConfigDir {
                path: default.clone(),
                custom: false
            }
        );
        let got = choose(&me, root, Some(&default), None, None).unwrap();
        assert_eq!(
            got,
            ConfigDir {
                path: default,
                custom: false
            }
        );

        // The default instance may name the real folder itself: only others are refused.
        assert!(choose(&me, root, Some(&flag), None, Some(&flag)).is_ok());
        assert!(matches!(
            choose(&me, root, None, Some(Path::new("")), None),
            Err(ConfigDirError::NoHome)
        ));
        assert!(choose(&me, root, None, None, Some(&flag)).is_ok());
        let empty = choose(&me, root, Some(&flag), None, Some(Path::new("")));
        assert!(matches!(empty, Err(ConfigDirError::Io(_))), "{empty:?}");
    }

    #[test]
    fn other_instances_use_their_own_folder_and_ignore_the_variable() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let (default, env, flag) = (root.join("default"), root.join("env"), root.join("flag"));
        let other = Instance::new("test-1").unwrap();

        let got = choose(&other, root, Some(&default), Some(&env), None).unwrap();
        assert_eq!(
            got,
            ConfigDir {
                path: root.join("instance").join("config"),
                custom: false
            }
        );
        // No home isn't a problem: the default folder isn't needed.
        assert!(choose(&other, root, None, None, None).is_ok());
        let got = choose(&other, root, Some(&default), Some(&env), Some(&flag)).unwrap();
        assert_eq!(
            got,
            ConfigDir {
                path: flag,
                custom: true
            }
        );
    }

    #[test]
    fn other_instances_refuse_the_real_folders() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let default = root.join("appdata").join("config");
        let env = root.join("env-config");
        std::fs::create_dir(&env).unwrap();
        let other = Instance::new("test-1").unwrap();
        let try_flag = |flag: &Path| choose(&other, root, Some(&default), Some(&env), Some(flag));

        // The default folder doesn't exist yet, and neither does the part before it.
        assert!(is_protected(&try_flag(&default)));
        // Letter case, `.` and `..` (through a folder that exists and one that doesn't).
        assert!(is_protected(&try_flag(
            &root.join("APPDATA").join("Config")
        )));
        assert!(is_protected(&try_flag(&default.join("."))));
        assert!(is_protected(&try_flag(
            &root
                .join("nowhere")
                .join("..")
                .join("appdata")
                .join("config")
        )));
        assert!(is_protected(&try_flag(
            &env.join("..").join("appdata").join("config")
        )));
        // Under a folder that doesn't exist, going back out of it.
        assert!(is_protected(&try_flag(&default.join("missing").join(".."))));
        // The variable's folder, which exists.
        assert!(is_protected(&try_flag(&env)));
        assert!(is_protected(&try_flag(
            &root.join("sub").join("..").join("ENV-CONFIG")
        )));

        // Once the default folder exists, it's still refused.
        std::fs::create_dir_all(&default).unwrap();
        assert!(is_protected(&try_flag(&default)));
        assert!(is_protected(&try_flag(
            &root.join("APPDATA").join("CONFIG")
        )));
        assert!(is_protected(&try_flag(
            &env.join("..").join("appdata").join("..").join("env-config")
        )));

        // The real `devices` folders, which the instance would write panel files into.
        assert!(is_protected(&try_flag(&default.join("devices"))));
        assert!(is_protected(&try_flag(&env.join("DEVICES"))));
        assert!(is_protected(&try_flag(
            &default.join("sub").join("..").join("devices")
        )));
        // A folder whose own `devices` folder is the real config folder.
        let odd = root.join("odd").join("devices");
        let odd_flag = root.join("odd");
        let result = choose(&other, root, Some(&odd), Some(&env), Some(&odd_flag));
        assert!(is_protected(&result), "{result:?}");
        let result = choose(&other, root, Some(&default), Some(&odd), Some(&odd_flag));
        assert!(is_protected(&result), "{result:?}");
        // Without that, `odd` is only a parent.
        assert!(choose(&other, root, Some(&default), Some(&env), Some(&odd_flag)).is_ok());

        // Near misses are fine: a sibling, the parent and folders inside, `devices` ones too.
        for fine in [
            root.join("appdata").join("config-2"),
            root.join("appdata"),
            default.join("sub"),
            default.join("sub").join("devices"),
            default.join("devices").join("sub"),
            root.join("env-config-2"),
        ] {
            let got = try_flag(&fine).unwrap();
            assert_eq!(
                got,
                ConfigDir {
                    path: fine,
                    custom: true
                }
            );
        }
        // An explicit folder is made absolute.
        let got = try_flag(Path::new("relative-config")).unwrap();
        assert!(got.custom && got.path.is_absolute(), "{got:?}");
        assert_eq!(got.path, std::path::absolute("relative-config").unwrap());
        // The variable only protects when it's set.
        let got = choose(
            &other,
            root,
            Some(&default),
            Some(Path::new("")),
            Some(&env),
        )
        .unwrap();
        assert!(got.custom);
    }
}
