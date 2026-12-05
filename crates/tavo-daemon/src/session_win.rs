//! Session lock and suspend from Windows. A thread runs a hidden window, which gets the session's
//! lock messages and the power broadcasts (a message-only window gets no broadcasts).
#![allow(unsafe_code)]

use std::cell::RefCell;
use std::io;
use std::time::Duration;

use tokio::sync::mpsc;
use tracing::warn;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::RemoteDesktop::{
    NOTIFY_FOR_THIS_SESSION, WTSRegisterSessionNotification,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, MSG, PBT_APMRESUMEAUTOMATIC,
    PBT_APMRESUMESUSPEND, PBT_APMSUSPEND, RegisterClassW, WINDOW_EX_STYLE, WINDOW_STYLE,
    WM_POWERBROADCAST, WM_WTSSESSION_CHANGE, WNDCLASSW, WTS_SESSION_LOCK, WTS_SESSION_UNLOCK,
};
use windows::core::w;

use crate::profiles::SessionEvent;

/// How long a suspend is held up, so the lights can be turned off before it.
// shortcut: a fixed wait, not a wait for the writes; hand the writes' end back if it proves short.
const SUSPEND_GRACE: Duration = Duration::from_millis(500);

thread_local! {
    /// Where the window sends. Set on its thread, the only one its procedure runs on.
    static SENDER: RefCell<Option<mpsc::UnboundedSender<SessionEvent>>> =
        const { RefCell::new(None) };
}

/// Starts the window's thread, which runs as long as the process.
pub fn start() -> io::Result<mpsc::UnboundedReceiver<SessionEvent>> {
    let (events, rx) = mpsc::unbounded_channel();
    let (ready_tx, ready) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("session-watch".into())
        .spawn(move || {
            SENDER.set(Some(events));
            match create_window() {
                Ok(window) => {
                    // SAFETY: `window` is a live window of this thread.
                    let registered =
                        unsafe { WTSRegisterSessionNotification(window, NOTIFY_FOR_THIS_SESSION) };
                    if let Err(error) = registered {
                        warn!(%error, "cannot watch for the session locking; only for sleep");
                    }
                    let _ = ready_tx.send(Ok(()));
                    pump_messages();
                }
                Err(error) => {
                    let _ = ready_tx.send(Err(io::Error::from(error)));
                }
            }
        })?;
    ready.recv().map_err(io::Error::other)??;
    Ok(rx)
}

/// A top-level window that is never shown.
fn create_window() -> windows::core::Result<HWND> {
    let class = w!("tavo session watch");
    // SAFETY: a null name asks for this program's own module.
    let module = unsafe { GetModuleHandleW(None) }?;
    let wc = WNDCLASSW {
        lpfnWndProc: Some(window_proc),
        hInstance: module.into(),
        lpszClassName: class,
        ..Default::default()
    };
    // SAFETY: `wc` is complete, its name is static and its procedure lives for the whole program.
    if unsafe { RegisterClassW(&wc) } == 0 {
        return Err(windows::core::Error::from_thread());
    }
    // SAFETY: the class was just registered; no parent, menu or creation data.
    unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class,
            class,
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            None,
            None,
            Some(module.into()),
            None,
        )
    }
}

fn pump_messages() {
    let mut msg = MSG::default();
    // SAFETY: `msg` is a live local the call fills in; a null window means every message of
    // this thread. It returns 0 on WM_QUIT and -1 on error, which both end the loop.
    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.0 > 0 {
        // SAFETY: `msg` was just filled in by GetMessageW.
        unsafe { DispatchMessageW(&msg) };
    }
}

fn event_of(message: u32, wparam: usize) -> Option<SessionEvent> {
    let code = u32::try_from(wparam).ok()?;
    match (message, code) {
        (WM_WTSSESSION_CHANGE, WTS_SESSION_LOCK) => Some(SessionEvent::Lock),
        (WM_WTSSESSION_CHANGE, WTS_SESSION_UNLOCK) => Some(SessionEvent::Unlock),
        (WM_POWERBROADCAST, PBT_APMSUSPEND) => Some(SessionEvent::Suspend),
        (WM_POWERBROADCAST, PBT_APMRESUMEAUTOMATIC | PBT_APMRESUMESUSPEND) => {
            Some(SessionEvent::Resume)
        }
        _ => None,
    }
}

extern "system" fn window_proc(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if let Some(event) = event_of(message, wparam.0) {
        SENDER.with_borrow(|s| s.as_ref().map(|s| s.send(event)));
        if event == SessionEvent::Suspend {
            std::thread::sleep(SUSPEND_GRACE);
        }
    }
    // SAFETY: passes on exactly what this procedure was given.
    unsafe { DefWindowProcW(window, message, wparam, lparam) }
}
