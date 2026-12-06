//! The focused app on Windows: the full path of the foreground window's process.
#![allow(unsafe_code)]

use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
use windows::core::PWSTR;

use crate::focus::Focus;

/// Longest path `QueryFullProcessImageNameW` can return, in UTF-16 units.
const MAX_LONG_PATH: usize = 32_768;

/// Asks Windows for the foreground window each time.
pub struct WindowsFocus;

impl Focus for WindowsFocus {
    fn focused_app(&self) -> Option<String> {
        // SAFETY: takes no arguments; a null handle means no window is in front.
        window_app(unsafe { GetForegroundWindow() })
    }
}

/// The id of the window's process; `None` for a null window or one closed since.
pub(crate) fn window_pid(window: HWND) -> Option<u32> {
    if window.is_invalid() {
        return None;
    }
    let mut pid = 0u32;
    // SAFETY: `pid` is a live u32 the call writes to. A window closed since only makes the call
    // return 0 and leave `pid` at 0.
    unsafe { GetWindowThreadProcessId(window, Some(&mut pid)) };
    (pid != 0).then_some(pid)
}

/// The full path of the window's process, e.g. `"C:\\Games\\cs2.exe"`; `None` for a null window.
/// A process whose path can't be read (protected anti-cheat processes) gives its file name alone,
/// e.g. `"cs2.exe"`, which name links still match.
pub fn window_app(window: HWND) -> Option<String> {
    let pid = window_pid(window)?;
    let path = image_path(pid).filter(|path| !path.is_empty());
    path.or_else(|| crate::procs_win::name_of(pid))
}

/// A process handle, closed on drop.
pub(crate) struct Process(pub(crate) HANDLE);

impl Drop for Process {
    fn drop(&mut self) {
        // SAFETY: `self.0` came from OpenProcess, is owned only by this struct and is closed
        // only here.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// The full path of the process's executable; `None` if it has exited or can't be opened.
pub(crate) fn image_path(pid: u32) -> Option<String> {
    // SAFETY: plain call; the handle it returns is owned by `Process`, which closes it.
    let process =
        Process(unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?);
    handle_path(process.0)
}

/// The same for an open process handle with query rights.
pub(crate) fn handle_path(process: HANDLE) -> Option<String> {
    let mut buffer = vec![0u16; MAX_LONG_PATH];
    let mut len = buffer.len() as u32;
    // SAFETY: the handle is open with PROCESS_QUERY_LIMITED_INFORMATION; `buffer` holds `len`
    // UTF-16 units, and on success the call writes the length it used back to `len`.
    unsafe {
        QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            PWSTR(buffer.as_mut_ptr()),
            &mut len,
        )
    }
    .ok()?;
    Some(String::from_utf16_lossy(&buffer[..len as usize]))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Manual: reads whatever window is in front (the terminal running the tests, usually), so
    /// the answer depends on the desktop.
    #[test]
    #[ignore = "depends on the window in front"]
    fn the_test_process_or_its_terminal_can_be_named() {
        let path = WindowsFocus.focused_app();
        assert!(
            path.as_deref().is_some_and(|p| p.contains('\\')),
            "{path:?}"
        );
    }
}
