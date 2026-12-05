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

/// `schtasks` arguments registering the task described in the file `xml`.
pub fn create_task_args(xml: &Path) -> Vec<String> {
    let xml = xml.display().to_string();
    ["/create", "/tn", TASK_NAME, "/xml", &xml, "/f"]
        .map(String::from)
        .to_vec()
}

/// The task: `"<exe>" --instance default` (explicit, so a `TAVO_INSTANCE` in the login
/// environment can't turn it into a test instance) at `user`'s logon, with the highest
/// privileges, in their session. Unlike `schtasks`' defaults it never times out (72 h) and starts
/// and keeps running on battery.
pub fn task_xml(exe: &Path, user: &str) -> String {
    let esc = |s: &str| {
        s.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
    };
    let (exe, user) = (esc(&format!("\"{}\"", exe.display())), esc(user));
    let instance = Instance::default_instance();
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <Triggers>
    <LogonTrigger>
      <Enabled>true</Enabled>
      <UserId>{user}</UserId>
    </LogonTrigger>
  </Triggers>
  <Principals>
    <Principal id="Author">
      <UserId>{user}</UserId>
      <LogonType>InteractiveToken</LogonType>
      <RunLevel>HighestAvailable</RunLevel>
    </Principal>
  </Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Enabled>true</Enabled>
  </Settings>
  <Actions Context="Author">
    <Exec>
      <Command>{exe}</Command>
      <Arguments>--instance {}</Arguments>
    </Exec>
  </Actions>
</Task>
"#,
        instance.name()
    )
}

/// The user running this, as `DOMAIN\name`, for the task's trigger and principal.
fn current_user() -> io::Result<String> {
    match (std::env::var("USERDOMAIN"), std::env::var("USERNAME")) {
        (Ok(domain), Ok(name)) => Ok(format!("{domain}\\{name}")),
        _ => Err(io::Error::other("USERDOMAIN or USERNAME is not set")),
    }
}

/// Writes `xml` to a temporary file as UTF-16 with a BOM, as `schtasks /xml` reads it.
fn write_task_file(xml: &str) -> io::Result<std::path::PathBuf> {
    let path = std::env::temp_dir().join(format!("tavo-task-{}.xml", std::process::id()));
    let bytes: Vec<u8> = [0xFEFF_u16]
        .into_iter()
        .chain(xml.encode_utf16())
        .flat_map(u16::to_le_bytes)
        .collect();
    std::fs::write(&path, bytes)?;
    Ok(path)
}

/// Enables or disables autostart of `exe`; either way asks Windows for permission (UAC) to
/// change the task, and removes the old Run-key value. Enabling requires `exe` to be an absolute
/// path to an existing file: a bare name would depend on the login `PATH`.
pub fn set_autostart(enabled: bool, exe: &Path) -> io::Result<()> {
    let mut task_file = None;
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
        let path = write_task_file(&task_xml(exe, &current_user()?))?;
        let args = create_task_args(&path);
        task_file = Some(path);
        args
    } else {
        ["/delete", "/tn", TASK_NAME, "/f"]
            .map(String::from)
            .to_vec()
    };
    let code = crate::win32::run_elevated("schtasks", &args);
    if let Some(path) = task_file {
        let _ = std::fs::remove_file(path);
    }
    let code = code?;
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
            create_task_args(Path::new(r"C:\t\task.xml")),
            ["/create", "/tn", "tavo", "/xml", r"C:\t\task.xml", "/f"]
        );
    }

    #[test]
    fn task_xml_settings() {
        let xml = task_xml(Path::new(r"C:\A & B\tavod.exe"), r"PC\user");
        for want in [
            r#"<Command>"C:\A &amp; B\tavod.exe"</Command>"#,
            "<Arguments>--instance default</Arguments>",
            r"<UserId>PC\user</UserId>",
            "<LogonType>InteractiveToken</LogonType>",
            "<RunLevel>HighestAvailable</RunLevel>",
            "<ExecutionTimeLimit>PT0S</ExecutionTimeLimit>",
            "<DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>",
            "<StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>",
            "<MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>",
        ] {
            assert!(xml.contains(want), "{want} missing from {xml}");
        }
        assert_eq!(xml.matches("<UserId>").count(), 2, "trigger and principal");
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
