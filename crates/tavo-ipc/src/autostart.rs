//! Start-at-login via the per-user registry Run key. Always targets the default instance.

use std::io;
use std::path::Path;

use windows_registry::CURRENT_USER;

use crate::Instance;

/// The per-user Run key.
pub const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
/// The value name the daemon is registered under.
pub const RUN_VALUE: &str = "tavo";

/// Enables or disables autostart of `exe`, registered as `"<exe>" --instance default` (explicit,
/// so a `TAVO_INSTANCE` in the login environment can't turn it into a test instance).
/// Enabling requires `exe` to be an absolute path to an existing file: a bare name would depend
/// on the login `PATH`.
pub fn set_autostart(enabled: bool, exe: &Path) -> io::Result<()> {
    set_autostart_at(RUN_KEY, enabled, exe)
}

/// The registered autostart command, if any.
pub fn autostart_command() -> io::Result<Option<String>> {
    autostart_command_at(RUN_KEY)
}

/// The command line registered for `exe`.
fn command_for(exe: &Path) -> String {
    format!(
        "\"{}\" --instance {}",
        exe.display(),
        Instance::default_instance().name()
    )
}

pub(crate) fn set_autostart_at(key: &str, enabled: bool, exe: &Path) -> io::Result<()> {
    if enabled {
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
        let k = CURRENT_USER.create(key)?;
        k.set_string(RUN_VALUE, command_for(exe))?;
        return Ok(());
    }
    let k = match CURRENT_USER.options().write().open(key) {
        Ok(k) => k,
        Err(e) => return ignore_not_found(e.into()),
    };
    match k.remove_value(RUN_VALUE) {
        Ok(()) => Ok(()),
        Err(e) => ignore_not_found(e.into()),
    }
}

pub(crate) fn autostart_command_at(key: &str) -> io::Result<Option<String>> {
    let k = match CURRENT_USER.open(key) {
        Ok(k) => k,
        Err(e) => return ignore_not_found(e.into()).map(|()| None),
    };
    match k.get_string(RUN_VALUE) {
        Ok(s) => Ok(Some(s)),
        Err(e) => ignore_not_found(e.into()).map(|()| None),
    }
}

fn ignore_not_found(e: io::Error) -> io::Result<()> {
    if e.kind() == io::ErrorKind::NotFound {
        Ok(())
    } else {
        Err(e)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A scratch key under HKCU, removed on drop even when an assertion fails.
    struct ScratchKey(String);
    impl Drop for ScratchKey {
        fn drop(&mut self) {
            let _ = CURRENT_USER.remove_tree(&self.0);
        }
    }

    #[test]
    fn autostart_round_trip_on_scratch_key() {
        let key = ScratchKey(format!(r"Software\tavo-test-{}", std::process::id()));
        // Any existing absolute file will do as the "daemon".
        let exe = std::env::current_exe().unwrap();
        assert_eq!(autostart_command_at(&key.0).unwrap(), None);
        set_autostart_at(&key.0, true, &exe).unwrap();
        assert_eq!(
            autostart_command_at(&key.0).unwrap(),
            Some(format!("\"{}\" --instance default", exe.display()))
        );
        set_autostart_at(&key.0, false, &exe).unwrap();
        assert_eq!(autostart_command_at(&key.0).unwrap(), None);
        set_autostart_at(&key.0, false, &exe).unwrap(); // disabling twice is fine
    }

    #[test]
    fn autostart_refuses_a_relative_or_missing_exe() {
        let key = ScratchKey(format!(
            r"Software\tavo-test-missing-{}",
            std::process::id()
        ));
        for exe in [
            Path::new("tavod.exe"),
            Path::new(r"C:\definitely\not\here\tavod.exe"),
        ] {
            let err = set_autostart_at(&key.0, true, exe).unwrap_err();
            assert_eq!(err.kind(), io::ErrorKind::NotFound, "{err}");
        }
        assert_eq!(autostart_command_at(&key.0).unwrap(), None);
    }
}
