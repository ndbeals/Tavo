//! `SendInput` on one dedicated thread, so the caller of `send` never waits on the OS.
#![allow(unsafe_code)]

use std::sync::mpsc::{self, Sender};
use std::thread::JoinHandle;

use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBD_EVENT_FLAGS, KEYBDINPUT,
    KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, KEYEVENTF_SCANCODE, KEYEVENTF_UNICODE,
    MOUSE_EVENT_FLAGS, MOUSEINPUT, SendInput, VIRTUAL_KEY,
};

use super::{Input, Raw, Typer, to_raw};

/// Dropping it waits for the thread to send what's queued, so key-ups handed over at shutdown
/// still reach Windows.
pub struct SendInputTyper {
    tx: Option<Sender<Input>>,
    thread: Option<JoinHandle<()>>,
}

impl SendInputTyper {
    pub fn new() -> SendInputTyper {
        let (tx, rx) = mpsc::channel::<Input>();
        let thread = std::thread::Builder::new()
            .name("sendinput".into())
            .spawn(move || {
                crate::priority::make_thread_urgent("sendinput");
                for input in rx {
                    let events: Vec<INPUT> = to_raw(&input).iter().map(to_input).collect();
                    if events.is_empty() {
                        continue;
                    }
                    // SAFETY: `events` is a live slice of fully initialised INPUT structs and the size
                    // passed is that of one INPUT, as SendInput requires.
                    let sent = unsafe { SendInput(&events, size_of::<INPUT>() as i32) };
                    if sent as usize != events.len() {
                        tracing::warn!(
                            sent,
                            wanted = events.len(),
                            "SendInput injected fewer events"
                        );
                    }
                }
            })
            .expect("spawn sendinput thread");
        SendInputTyper {
            tx: Some(tx),
            thread: Some(thread),
        }
    }
}

impl Drop for SendInputTyper {
    fn drop(&mut self) {
        // closing the channel ends the thread's loop once the queue is empty
        drop(self.tx.take());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Typer for SendInputTyper {
    fn send(&self, input: Input) {
        // The receiver only goes away if the thread died; dropping input is all we can do then.
        if let Some(tx) = &self.tx {
            let _ = tx.send(input);
        }
    }
}

fn keyboard(vk: u16, scan: u16, flags: KEYBD_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(vk),
                wScan: scan,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

fn to_input(raw: &Raw) -> INPUT {
    let up_flag = |up: bool| {
        if up {
            KEYEVENTF_KEYUP
        } else {
            KEYBD_EVENT_FLAGS(0)
        }
    };
    match *raw {
        Raw::Scan { code, extended, up } => {
            let ext = if extended {
                KEYEVENTF_EXTENDEDKEY
            } else {
                KEYBD_EVENT_FLAGS(0)
            };
            keyboard(0, code, KEYEVENTF_SCANCODE | ext | up_flag(up))
        }
        Raw::Unicode { unit, up } => keyboard(0, unit, KEYEVENTF_UNICODE | up_flag(up)),
        Raw::Vk { vk, up } => keyboard(vk, 0, up_flag(up)),
        Raw::Mouse { flags, data } => INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dx: 0,
                    dy: 0,
                    mouseData: data as _,
                    dwFlags: MOUSE_EVENT_FLAGS(flags),
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        },
    }
}
