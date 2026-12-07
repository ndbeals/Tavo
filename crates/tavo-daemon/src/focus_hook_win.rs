//! Focus changes from Windows. A thread runs a message loop for an out-of-context
//! `SetWinEventHook(EVENT_SYSTEM_FOREGROUND)` (it needs no window) and sends the full path of each
//! app that comes to the front.
#![allow(unsafe_code)]

use std::cell::RefCell;
use std::io;

use tokio::sync::mpsc;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, EVENT_SYSTEM_FOREGROUND, GetMessageW, MSG, PostQuitMessage, TranslateMessage,
    WINEVENT_OUTOFCONTEXT,
};

use crate::focus_win::window_app;

thread_local! {
    /// Where the hook sends. Set on the hook's thread, the only one its callback runs on.
    static SENDER: RefCell<Option<mpsc::UnboundedSender<Option<String>>>> =
        const { RefCell::new(None) };
}

/// Starts the hook's thread: one item per foreground change, `None` when the process can't be
/// named. The thread runs until the receiver is dropped (seen at the next change), then unhooks.
pub fn start() -> io::Result<mpsc::UnboundedReceiver<Option<String>>> {
    let (events, rx) = mpsc::unbounded_channel();
    let (ready_tx, ready) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("focus-hook".into())
        .spawn(move || {
            SENDER.set(Some(events));
            crate::priority::make_thread_urgent("focus-hook");
            // SAFETY: an out-of-context hook, so no module; the callback is a function that lives
            // for the whole program; 0, 0 asks for every process and thread.
            let hook = unsafe {
                SetWinEventHook(
                    EVENT_SYSTEM_FOREGROUND,
                    EVENT_SYSTEM_FOREGROUND,
                    None,
                    Some(foreground_changed),
                    0,
                    0,
                    WINEVENT_OUTOFCONTEXT,
                )
            };
            if hook.is_invalid() {
                let _ = ready_tx.send(Err(io::Error::last_os_error()));
                return;
            }
            let _ = ready_tx.send(Ok(()));
            pump_messages();
            // SAFETY: `hook` came from SetWinEventHook on this thread and is unhooked only here.
            let _ = unsafe { UnhookWinEvent(hook) };
        })?;
    ready.recv().map_err(io::Error::other)??;
    Ok(rx)
}

fn pump_messages() {
    let mut msg = MSG::default();
    // SAFETY: `msg` is a live local the call fills in; a null window means every message of
    // this thread. It returns 0 on WM_QUIT and -1 on error, which both end the loop.
    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.0 > 0 {
        // SAFETY: `msg` was just filled in by GetMessageW.
        let _ = unsafe { TranslateMessage(&msg) };
        // SAFETY: as above.
        unsafe { DispatchMessageW(&msg) };
    }
}

/// Out of context, so Windows calls it on the hook's thread from inside GetMessageW.
extern "system" fn foreground_changed(
    _hook: HWINEVENTHOOK,
    _event: u32,
    window: HWND,
    _object: i32,
    _child: i32,
    _thread: u32,
    _time: u32,
) {
    let app = window_app(window);
    let gone = SENDER.with_borrow(|s| s.as_ref().is_none_or(|s| s.send(app).is_err()));
    if gone {
        // Nobody listens any more: end the thread, which unhooks.
        // SAFETY: plain call; posts WM_QUIT to this thread's queue.
        unsafe { PostQuitMessage(0) };
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;

    /// Manual: run it, then click another window within 5 s.
    #[test]
    #[ignore = "manual: needs another window clicked"]
    fn the_hook_starts_and_reports_focus() {
        let mut events = start().unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if let Ok(app) = events.try_recv() {
                assert!(app.is_some_and(|a| !a.is_empty()));
                return;
            }
            assert!(Instant::now() < deadline, "no focus event within 5 s");
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}
