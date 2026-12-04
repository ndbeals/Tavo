//! Start-at-login through a scheduled task that runs the daemon elevated (so its typing reaches
//! admin apps). Always targets the default instance.

use std::io;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};

use windows_registry::CURRENT_USER;

use crate::Instance;

/// The old Run key, whose value is removed whenever autostart is set.
const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_VALUE: &str = "tavo";
/// The scheduled task the daemon is registered under.
pub const TASK_NAME: &str = "tavo";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// `schtasks` arguments registering `exe` as `"<exe>" --instance default` (explicit, so a
/// `TAVO_INSTANCE` in the login environment can't turn it into a test instance) at logon with
/// the highest privileges.
pub fn create_task_args(exe: &Path) -> Vec<String> {
    ["/create", "/tn", TASK_NAME, "/tr"]
        .map(String::from)
        .into_iter()
        .chain([command_for(exe)])
        .chain(["/sc", "onlogon", "/rl", "highest", "/it", "/f"].map(String::from))
        .collect()
}

/// Enables or disables autostart of `exe`; either way asks Windows for permission (UAC) to
/// change the task, and removes the old Run-key value. Enabling requires `exe` to be an absolute
/// path to an existing file: a bare name would depend on the login `PATH`.
pub fn set_autostart(enabled: bool, exe: &Path) -> io::Result<()> {
    let args = if enabled {
        if !exe.is_absolute() || !exe.is_file() {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!(
                    "{} not found; put tavod.exe next to tavo.exe or set TAVOD_PATH \
                     to its full path",
                    exe.display()
                ),
            ));
        }
        create_task_args(exe)
    } else {
        ["/delete", "/tn", TASK_NAME, "/f"]
            .map(String::from)
            .to_vec()
    };
    let code = crate::win32::run_elevated("schtasks", &args)?;
    if code != 0 {
        return Err(io::Error::other(format!(
            "schtasks exited with code {code}"
        )));
    }
    remove_run_value()
}

/// Whether the autostart task is registered.
pub fn autostart_task_exists() -> bool {
    Command::new("schtasks")
        .args(["/query", "/tn", TASK_NAME])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .status()
        .is_ok_and(|s| s.success())
}

/// The command line registered for `exe`.
fn command_for(exe: &Path) -> String {
    format!(
        "\"{}\" --instance {}",
        exe.display(),
        Instance::default_instance().name()
    )
}

fn remove_run_value() -> io::Result<()> {
    let Ok(k) = CURRENT_USER.options().write().open(RUN_KEY) else {
        return Ok(());
    };
    match k.remove_value(RUN_VALUE) {
        Ok(()) => Ok(()),
        Err(e) => {
            let e = io::Error::from(e);
            if e.kind() == io::ErrorKind::NotFound {
                Ok(())
            } else {
                Err(e)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn create_task_args_shape() {
        assert_eq!(
            create_task_args(Path::new(r"C:\x\tavod.exe")),
            [
                "/create",
                "/tn",
                "tavo",
                "/tr",
                r#""C:\x\tavod.exe" --instance default"#,
                "/sc",
                "onlogon",
                "/rl",
                "highest",
                "/it",
                "/f"
            ]
        );
    }

    /// Fails before any `schtasks` call (which would show UAC).
    #[test]
    fn autostart_refuses_a_relative_or_missing_exe() {
        for exe in [
            Path::new("tavod.exe"),
            Path::new(r"C:\definitely\not\here\tavod.exe"),
        ] {
            let err = set_autostart(true, exe).unwrap_err();
            assert_eq!(err.kind(), io::ErrorKind::NotFound, "{err}");
        }
    }
}
