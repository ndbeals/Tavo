//! The running processes on Windows: file names from a ToolHelp snapshot, and the apps with a
//! window.
#![allow(unsafe_code)]

use std::collections::BTreeMap;

use tavo_ipc::RunningApp;
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GW_OWNER, GWL_EXSTYLE, GetWindow, GetWindowLongPtrW, GetWindowTextLengthW,
    IsWindowVisible, WS_EX_TOOLWINDOW,
};
use windows::core::BOOL;

use crate::focus_win::{image_path, window_pid};
use crate::profiles::is_own_app;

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

/// The apps with a window the taskbar would show, by file name; ours are left out. A process whose
/// path can't be read isn't listed.
pub fn running_apps() -> Vec<RunningApp> {
    let mut windows: Vec<HWND> = Vec::new();
    // SAFETY: `collect` is called only during this call, with the pointer to `windows` passed here.
    let listed = unsafe { EnumWindows(Some(collect), LPARAM(&raw mut windows as isize)) };
    if listed.is_err() {
        return Vec::new();
    }
    // By lowercased file name, then path: one row for an app with several windows or processes.
    let mut apps = BTreeMap::new();
    for window in windows.into_iter().filter(|w| on_taskbar(*w)) {
        let path = window_pid(window).and_then(image_path);
        let Some(path) = path.filter(|path| !path.is_empty() && !is_own_app(path)) else {
            continue;
        };
        let name = path.rsplit('\\').next().unwrap_or(&path).to_owned();
        let key = (name.to_lowercase(), path.to_lowercase());
        let path = path.into();
        apps.insert(key, RunningApp { name, path });
    }
    apps.into_values().collect()
}

/// `EnumWindows`' callback: adds the window to the `Vec<HWND>` that `list` points to.
unsafe extern "system" fn collect(window: HWND, list: LPARAM) -> BOOL {
    // SAFETY: `list` is the live Vec `running_apps` passed, which nothing else touches meanwhile.
    unsafe { &mut *(list.0 as *mut Vec<HWND>) }.push(window);
    true.into()
}

/// Visible, titled, not owned by another window and not a tool window.
fn on_taskbar(window: HWND) -> bool {
    // SAFETY: plain queries; a window closed since only makes them answer "no".
    unsafe {
        IsWindowVisible(window).as_bool()
            && GetWindow(window, GW_OWNER).map_or(true, |owner| owner.is_invalid())
            && GetWindowTextLengthW(window) > 0
            && GetWindowLongPtrW(window, GWL_EXSTYLE) & WS_EX_TOOLWINDOW.0 as isize == 0
    }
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
