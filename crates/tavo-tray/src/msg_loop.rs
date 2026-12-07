//! The Win32 message loop `tray-icon` needs on the icon's thread. The only `unsafe` in the tray:
//! the `windows` crate marks these calls `unsafe`.
#![allow(unsafe_code)]

use tracing::warn;
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetMessageW, MSG, PM_NOREMOVE, PeekMessageW, PostThreadMessageW,
    TranslateMessage, WM_APP, WM_QUIT,
};

/// Ends [`run`] on the thread it was made on, from any thread.
#[derive(Clone, Copy)]
pub struct Quitter(u32);

/// A [`Quitter`] for the current thread. Also creates the thread's message queue, so a quit
/// posted before [`run`] starts isn't lost.
pub fn quitter() -> Quitter {
    let mut msg = MSG::default();
    // SAFETY: `msg` is a valid MSG to fill; PM_NOREMOVE leaves the queue as it is. Peeking is
    // the documented way to make Windows create the thread's queue.
    unsafe {
        let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
    }
    // SAFETY: no preconditions.
    Quitter(unsafe { GetCurrentThreadId() })
}

impl Quitter {
    /// Makes [`run`] call its `on_dispatch` once, from any thread: GetMessageW would otherwise sleep.
    pub fn wake(&self) {
        // SAFETY: posts a message with no pointers in it; a thread that's gone only makes it fail.
        let _ = unsafe { PostThreadMessageW(self.0, WM_APP, WPARAM(0), LPARAM(0)) };
    }

    pub fn quit(&self) {
        // SAFETY: posts a message with no pointers in it; a thread that's gone only makes it fail.
        if let Err(e) = unsafe { PostThreadMessageW(self.0, WM_QUIT, WPARAM(0), LPARAM(0)) } {
            warn!(error = %e, "could not end the tray's message loop");
        }
    }
}

/// Dispatches the thread's messages until `WM_QUIT` (or an error), calling `on_dispatch` after
/// each one.
pub fn run(mut on_dispatch: impl FnMut()) {
    let mut msg = MSG::default();
    loop {
        // SAFETY: `msg` is a valid MSG to fill; no window filter means all of this thread's.
        let got = unsafe { GetMessageW(&mut msg, None, 0, 0) };
        // 0 is WM_QUIT, -1 an error.
        if got.0 <= 0 {
            break;
        }
        // SAFETY: `msg` was just filled by GetMessageW.
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        on_dispatch();
    }
}
