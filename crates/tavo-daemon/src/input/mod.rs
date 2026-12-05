//! Typing layer: the button engine pushes [`Input`]s, one thread turns them into Windows input
//! events. `to_raw` is pure so it is tested everywhere; only `sendinput_win` calls `SendInput`.

use tavo_core::config::{Media, MouseButton, media_vk, scan_code};

#[cfg(windows)]
mod sendinput_win;
#[cfg(windows)]
pub use sendinput_win::SendInputTyper;

pub const MOUSEEVENTF_LEFTDOWN: u32 = 0x0002;
pub const MOUSEEVENTF_LEFTUP: u32 = 0x0004;
pub const MOUSEEVENTF_RIGHTDOWN: u32 = 0x0008;
pub const MOUSEEVENTF_RIGHTUP: u32 = 0x0010;
pub const MOUSEEVENTF_MIDDLEDOWN: u32 = 0x0020;
pub const MOUSEEVENTF_MIDDLEUP: u32 = 0x0040;
pub const MOUSEEVENTF_XDOWN: u32 = 0x0080;
pub const MOUSEEVENTF_XUP: u32 = 0x0100;
pub const MOUSEEVENTF_HWHEEL: u32 = 0x1000;
pub const XBUTTON1: i32 = 1;
pub const XBUTTON2: i32 = 2;

#[derive(Debug, Clone, PartialEq)]
pub enum Input {
    Key { usage: u8, down: bool },
    Mouse { button: MouseButton, down: bool },
    Media { media: Media, down: bool },
    Text(String),
    HWheel(i32),
}

/// Sends input without blocking the caller.
pub trait Typer: Send + Sync + 'static {
    fn send(&self, input: Input);
}

/// For non-default instances and non-Windows: drops input.
pub struct NoTyper;

impl Typer for NoTyper {
    fn send(&self, input: Input) {
        tracing::debug!(?input, "typing disabled");
    }
}

#[cfg(test)]
#[derive(Default)]
pub struct FakeTyper(pub std::sync::Mutex<Vec<Input>>);

#[cfg(test)]
impl FakeTyper {
    pub fn take(&self) -> Vec<Input> {
        std::mem::take(&mut self.0.lock().unwrap())
    }
}

#[cfg(test)]
impl Typer for FakeTyper {
    fn send(&self, input: Input) {
        self.0.lock().unwrap().push(input);
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Raw {
    Scan { code: u16, extended: bool, up: bool },
    Unicode { unit: u16, up: bool },
    Vk { vk: u16, up: bool },
    Mouse { flags: u32, data: i32 },
}

/// The raw events for one input (empty when a key or media code has no mapping).
pub fn to_raw(input: &Input) -> Vec<Raw> {
    match input {
        Input::Key { usage, down } => scan_code(*usage)
            .map(|(code, extended)| Raw::Scan {
                code,
                extended,
                up: !down,
            })
            .into_iter()
            .collect(),
        Input::Media { media, down } => media_vk(*media)
            .map(|vk| Raw::Vk { vk, up: !down })
            .into_iter()
            .collect(),
        Input::Text(s) => s
            .encode_utf16()
            .flat_map(|unit| [false, true].map(|up| Raw::Unicode { unit, up }))
            .collect(),
        Input::Mouse { button, down } => {
            let (down_flag, up_flag, data) = match button {
                MouseButton::Left => (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, 0),
                MouseButton::Right => (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, 0),
                MouseButton::Middle => (MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP, 0),
                MouseButton::Back => (MOUSEEVENTF_XDOWN, MOUSEEVENTF_XUP, XBUTTON1),
                MouseButton::Forward => (MOUSEEVENTF_XDOWN, MOUSEEVENTF_XUP, XBUTTON2),
            };
            vec![Raw::Mouse {
                flags: if *down { down_flag } else { up_flag },
                data,
            }]
        }
        Input::HWheel(delta) => vec![Raw::Mouse {
            flags: MOUSEEVENTF_HWHEEL,
            data: *delta,
        }],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_uses_scan_codes() {
        assert_eq!(
            to_raw(&Input::Key {
                usage: 0x04,
                down: true
            }),
            [Raw::Scan {
                code: 0x1E,
                extended: false,
                up: false
            }]
        );
        let right = to_raw(&Input::Key {
            usage: 0x4F,
            down: false,
        });
        assert!(matches!(
            right[..],
            [Raw::Scan {
                extended: true,
                up: true,
                ..
            }]
        ));
        // modifiers are keys too: Shift down is left Shift's scan code
        assert_eq!(
            to_raw(&Input::Key {
                usage: 0xE1,
                down: true
            }),
            [Raw::Scan {
                code: 0x2A,
                extended: false,
                up: false
            }]
        );
    }

    #[test]
    fn text_is_unicode_down_up() {
        assert_eq!(
            to_raw(&Input::Text("é".into())),
            [
                Raw::Unicode {
                    unit: 0xE9,
                    up: false
                },
                Raw::Unicode {
                    unit: 0xE9,
                    up: true
                }
            ]
        );
        // U+1F600 is the surrogate pair D83D DE00: each unit goes down then up.
        let units: Vec<_> = to_raw(&Input::Text("\u{1F600}".into()))
            .into_iter()
            .map(|r| match r {
                Raw::Unicode { unit, up } => (unit, up),
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(
            units,
            [
                (0xD83D, false),
                (0xD83D, true),
                (0xDE00, false),
                (0xDE00, true)
            ]
        );
    }

    #[test]
    fn mouse_buttons_and_wheel() {
        assert_eq!(
            to_raw(&Input::Mouse {
                button: MouseButton::Back,
                down: true
            }),
            [Raw::Mouse {
                flags: MOUSEEVENTF_XDOWN,
                data: XBUTTON1
            }]
        );
        assert_eq!(
            to_raw(&Input::Mouse {
                button: MouseButton::Forward,
                down: false
            }),
            [Raw::Mouse {
                flags: MOUSEEVENTF_XUP,
                data: XBUTTON2
            }]
        );
        assert_eq!(
            to_raw(&Input::HWheel(120)),
            [Raw::Mouse {
                flags: MOUSEEVENTF_HWHEEL,
                data: 120
            }]
        );
    }

    #[test]
    fn media_uses_vk() {
        assert_eq!(
            to_raw(&Input::Media {
                media: Media(0xCD),
                down: true
            }),
            [Raw::Vk {
                vk: 0xB3,
                up: false
            }]
        );
    }
}
