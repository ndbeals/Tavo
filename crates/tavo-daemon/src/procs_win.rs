//! The running processes on Windows, by file name, from a ToolHelp snapshot.
#![allow(unsafe_code)]

use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};

/// A snapshot handle, closed on drop.
struct Snapshot(HANDLE);

impl Drop for Snapshot {
    fn drop(&mut self) {
        // SAFETY: `self.0` came from CreateToolhelp32Snapshot, is owned only by this struct and
        // is closed only here.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// The file names of the running processes (e.g. `lghub_agent.exe`); empty if the snapshot fails.
pub fn names() -> Vec<String> {
    // SAFETY: plain call; the handle it returns is owned by `Snapshot`, which closes it.
    let Ok(handle) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else {
        return Vec::new();
    };
    let snapshot = Snapshot(handle);
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    let mut names = Vec::new();
    // SAFETY: the snapshot is open, and `entry` is a live PROCESSENTRY32W with `dwSize` set,
    // which the call fills in.
    let mut more = unsafe { Process32FirstW(snapshot.0, &mut entry) }.is_ok();
    while more {
        let exe = &entry.szExeFile;
        let len = exe.iter().position(|&c| c == 0).unwrap_or(exe.len());
        names.push(String::from_utf16_lossy(&exe[..len]));
        // SAFETY: as for Process32FirstW.
        more = unsafe { Process32NextW(snapshot.0, &mut entry) }.is_ok();
    }
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Reads the process list only; the test runner is a process named like itself.
    #[test]
    fn finds_this_process() {
        let exe = std::env::current_exe().expect("current exe");
        let name = exe
            .file_name()
            .expect("a name")
            .to_string_lossy()
            .into_owned();
        assert!(
            names().iter().any(|n| n.eq_ignore_ascii_case(&name)),
            "{name}"
        );
    }
}
