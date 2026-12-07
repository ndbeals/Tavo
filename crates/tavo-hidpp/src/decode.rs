//! Decoders for HID++ payloads and onboard-profile sectors.

use crate::encode::MacroOp;
use tavo_core::{
    Battery, Binding, ButtonBinding, ChargeStatus, OnboardProfile, ProfileSlot, SpecialAction,
};

/// CRC-16/CCITT (seed 0xFFFF), as libratbag's hidpp_crc_ccitt. Stored big-endian in a sector's last 2 bytes.
pub fn crc_ccitt(data: &[u8]) -> u16 {
    data.iter().fold(0xFFFF, |crc: u16, &b| {
        let mut x = (crc >> 8) as u8 ^ b;
        x ^= x >> 4;
        (crc << 8) ^ ((x as u16) << 12) ^ ((x as u16) << 5) ^ x as u16
    })
}

/// The sector's last 2 bytes match the CRC of the rest.
pub fn crc_ok(s: &[u8]) -> bool {
    let n = s.len();
    crc_ccitt(&s[..n - 2]) == u16::from_be_bytes([s[n - 2], s[n - 1]])
}

/// Sector 0: 4 bytes per profile, `[sector u16][enabled][FF]`, until FF.
pub fn profile_directory(dir: &[u8]) -> Vec<ProfileSlot> {
    dir.as_chunks::<4>()
        .0
        .iter()
        .take_while(|e| e[0] != 0xFF)
        .map(|&[s0, s1, enabled, _]| ProfileSlot {
            sector: u16::from_be_bytes([s0, s1]),
            enabled: enabled == 1,
        })
        .collect()
}

/// A flash sector holding `body`, padded with FF, CRC in the last 2 bytes (as G HUB writes sectors).
pub fn sector_with_crc(body: &[u8], size: usize) -> Vec<u8> {
    let mut s = vec![0xFF; size];
    s[..body.len()].copy_from_slice(body);
    let crc = crc_ccitt(&s[..size - 2]);
    s[size - 2..].copy_from_slice(&crc.to_be_bytes());
    s
}

/// One 4-byte button binding (layout and codes from libratbag's hidpp20.h). `b` must hold 4 bytes.
pub fn binding(b: &[u8]) -> Binding {
    let bytes: [u8; 4] = b[..4].try_into().unwrap();
    let arg = u16::from_be_bytes([b[2], b[3]]);
    let target = || (u16::from_be_bytes([b[0] & 0x0F, b[1]]), arg);
    match b[0] {
        0x80 => match b[1] {
            0x01 if arg != 0 => Binding::MouseButton {
                n: arg.trailing_zeros() as u8 + 1,
            },
            0x02 => Binding::Key {
                modifiers: b[2],
                key: b[3],
            },
            0x03 => Binding::Consumer { usage: arg },
            _ => Binding::Unknown { bytes },
        },
        0x90 => Binding::Special {
            action: special(b[1]),
        },
        // high nibble = behavior (Solaar ButtonBehavior): 0 run macro, 1 stop macro, 2 stop all macros
        0x00..=0x0F => {
            let (sector, offset) = target();
            Binding::Macro { sector, offset }
        }
        0x10..=0x1F => {
            let (sector, offset) = target();
            Binding::StopMacro { sector, offset }
        }
        0x20..=0x2F => Binding::StopAllMacros,
        0xFF => Binding::Disabled,
        _ => Binding::Unknown { bytes },
    }
}

fn special(code: u8) -> SpecialAction {
    SPECIAL
        .get(code as usize)
        .cloned()
        .unwrap_or(SpecialAction::Other(code))
}

/// Special action codes in firmware order.
pub(crate) const SPECIAL: [SpecialAction; 18] = [
    SpecialAction::NoOp,
    SpecialAction::TiltLeft,
    SpecialAction::TiltRight,
    SpecialAction::NextDpi,
    SpecialAction::PreviousDpi,
    SpecialAction::CycleDpi,
    SpecialAction::DefaultDpi,
    SpecialAction::DpiShift,
    SpecialAction::NextProfile,
    SpecialAction::PreviousProfile,
    SpecialAction::CycleProfile,
    SpecialAction::GShift,
    SpecialAction::BatteryIndicator,
    SpecialAction::EnableProfile,
    SpecialAction::PerformanceSwitch,
    SpecialAction::Host,
    SpecialAction::ScrollDown,
    SpecialAction::ScrollUp,
];

/// Profile sector layout from docs/protocol.md (same as libratbag's hidpp20_internal_profile).
/// Stage indexes are 0-based as stored. Unused button slots (first byte 0xFF) are skipped.
pub fn onboard_profile(sector: u16, s: &[u8]) -> OnboardProfile {
    let name = char::decode_utf16(
        s[160..208]
            .chunks(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .take_while(|&u| u != 0 && u != 0xFFFF),
    )
    .map(|c| c.unwrap_or('?'))
    .collect();
    OnboardProfile {
        sector,
        name,
        report_rate_hz: 1000 / s[0].max(1) as u16,
        dpi_stages: (0..5)
            .map(|i| u16::from_le_bytes([s[3 + 2 * i], s[4 + 2 * i]]))
            .collect(),
        default_stage: s[1],
        shift_stage: s[2],
        // binding n is button G(n+1): matches the factory profile's G6 sniper ... G11 tilt left
        buttons: s[32..96]
            .chunks(4)
            .enumerate()
            .filter(|(_, b)| b[0] != 0xFF)
            .map(|(i, b)| ButtonBinding {
                button: i as u8 + 1,
                binding: binding(b),
            })
            .collect(),
        crc_ok: crc_ok(s),
    }
}

/// REPORT_RATE.getReportRateList: bit n set = (n+1) ms supported. Returned as Hz, fastest first.
pub fn report_rates_hz(flags: u8) -> Vec<u16> {
    (0..8)
        .filter(|n| flags & (1 << n) != 0)
        .map(|n| 1000 / (n + 1))
        .collect()
}

/// ADJUSTABLE_DPI.getSensorDpiList words: values until 0; a word >= 0xE000 means "step (w & 0x1FFF)
/// from the previous value up to the next value" (libratbag hidpp20_adjustable_dpi_get_sensors).
/// The range end is always kept, even when the step doesn't land on it.
pub fn dpi_list(words: &[u16]) -> Vec<u16> {
    let mut out: Vec<u16> = Vec::new();
    let mut it = words.iter().copied().take_while(|&w| w != 0).peekable();
    while let Some(w) = it.next() {
        if w < 0xE000 {
            out.push(w);
        } else if let (Some(&prev), Some(&end)) = (out.last(), it.peek().filter(|&&e| e < 0xE000)) {
            // the values between; `end` itself is pushed on the next turn
            out.extend((prev..end).step_by((w & 0x1FFF).max(1) as usize).skip(1));
        }
    }
    out
}

/// BATTERY_VOLTAGE.getBatteryInfo. `percent` is left for the daemon to fill from a curve.
pub fn battery(p: &[u8]) -> Battery {
    let flags = p[2];
    // flag bits as in the Linux kernel's hidpp20_battery_map_status_voltage
    let status = match (flags & 0x80 != 0, flags & 0x07) {
        (false, _) => ChargeStatus::Discharging,
        (true, 0) => ChargeStatus::Charging,
        (true, 1) => ChargeStatus::Full,
        (true, 2) => ChargeStatus::NotCharging,
        _ => ChargeStatus::Unknown,
    };
    Battery {
        millivolts: u16::from_be_bytes([p[0], p[1]]),
        status,
        critical: flags & 0x20 != 0,
        percent: None,
    }
}

/// The steps of a macro body, up to `FF` (kept as `End`) or the end of the bytes: the inverse of
/// `macro_bytes`. A multi-byte opcode cut short by the end of the bytes becomes `Unknown`.
pub fn macro_ops(body: &[u8]) -> Vec<MacroOp> {
    let mut ops = Vec::new();
    let mut rest = body;
    while let Some((&op, tail)) = rest.split_first() {
        let step = match (op, tail) {
            (0xFF, _) => {
                ops.push(MacroOp::End);
                break;
            }
            (0x01, _) => (MacroOp::WaitRelease, 0),
            (0x02, _) => (MacroOp::RepeatWhileHeld, 0),
            (0x03, _) => (MacroOp::RepeatUntilCancelled, 0),
            (0x40, [a, b, ..]) => (MacroOp::Delay(u16::from_be_bytes([*a, *b])), 2),
            (0x41 | 0x42, [a, b, ..]) => (
                MacroOp::Mouse {
                    down: op == 0x41,
                    mask: u16::from_be_bytes([*a, *b]),
                },
                2,
            ),
            (0x43 | 0x44, [mods, usage, ..]) => (
                MacroOp::Key {
                    down: op == 0x43,
                    mods: *mods,
                    usage: *usage,
                },
                2,
            ),
            (0x45 | 0x46, [a, b, ..]) => (
                MacroOp::Consumer {
                    down: op == 0x45,
                    usage: u16::from_be_bytes([*a, *b]),
                },
                2,
            ),
            (0x60, [a, b, ..]) => (
                MacroOp::Jump {
                    sector_offset: u16::from_be_bytes([*a, *b]),
                },
                2,
            ),
            (0x47..=0x5F, [a, b, ..]) => (MacroOp::UnknownWide { op, args: [*a, *b] }, 2),
            // A 3-byte opcode with its arguments cut off: nothing after it can be trusted.
            (0x40..=0x60, _) => {
                ops.push(MacroOp::Unknown(op));
                break;
            }
            _ => (MacroOp::Unknown(op), 0),
        };
        ops.push(step.0);
        rest = &tail[step.1..];
    }
    ops
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{SECTOR1, hex};

    #[test]
    fn profile_from_capture() {
        let s = hex(SECTOR1);
        assert_eq!(crc_ccitt(&s[..253]), 0x2ED0);
        assert_eq!(crc_ccitt(&[0xFF; 253]), 0xB92A); // the all-FF sector 6 in the same capture
        let p = onboard_profile(1, &s);
        assert_eq!(p.dpi_stages, [400, 1200, 2400, 2600, 2900]);
        assert_eq!(p.report_rate_hz, 500);
        assert_eq!(p.name, "PROFILE_NAME_DEFAULT");
        assert!(p.crc_ok);
        assert_eq!(p.buttons.len(), 11);
        assert_eq!(p.buttons[0].binding, Binding::MouseButton { n: 1 });
        assert_eq!(p.buttons[4].binding, Binding::MouseButton { n: 5 });
        assert_eq!(
            p.buttons[5].binding,
            Binding::Key {
                modifiers: 0,
                key: 0x6B
            }
        );
        assert_eq!(
            p.buttons[6].binding,
            Binding::Special {
                action: SpecialAction::CycleDpi
            }
        );
        assert_eq!(
            p.buttons[8].binding,
            Binding::Macro {
                sector: 6,
                offset: 0
            }
        );
        assert_eq!(
            p.buttons[10].binding,
            Binding::Special {
                action: SpecialAction::TiltLeft
            }
        );
        // G HUB's all-FF sector 6 from the same capture
        assert_eq!(&sector_with_crc(&[0xFF], 255)[253..], &[0xB9, 0x2A]);
    }

    #[test]
    fn stop_macro_binding() {
        assert_eq!(
            binding(&[0x10, 0x06, 0x00, 0x00]),
            Binding::StopMacro {
                sector: 6,
                offset: 0
            }
        );
        assert_eq!(
            binding(&[0x80, 0x02, 0x03, 0x06]),
            Binding::Key {
                modifiers: 3,
                key: 6
            }
        );
        assert_eq!(
            binding(&[0x80, 0x09, 0x00, 0x00]),
            Binding::Unknown {
                bytes: [0x80, 0x09, 0, 0]
            }
        );
        // a mouse-button binding with no button bit
        assert_eq!(
            binding(&[0x80, 0x01, 0x00, 0x00]),
            Binding::Unknown {
                bytes: [0x80, 0x01, 0, 0]
            }
        );
    }

    #[test]
    fn rate_flags() {
        assert_eq!(report_rates_hz(0b1000_1011), vec![1000, 500, 250, 125]);
        assert_eq!(report_rates_hz(0), Vec::<u16>::new());
    }

    #[test]
    fn dpi_list_expands_ranges() {
        assert_eq!(
            dpi_list(&[100, 0xE000 | 50, 300, 0]),
            [100, 150, 200, 250, 300]
        );
        assert_eq!(dpi_list(&[400, 800, 0]), [400, 800]);
        // the range end is kept even when the step doesn't land on it
        assert_eq!(
            dpi_list(&[100, 0xE000 | 50, 275, 0]),
            [100, 150, 200, 250, 275]
        );
        // a leading step word is neither a value nor a range start (stepping from 0xFFFF overflowed)
        assert_eq!(
            dpi_list(&[0xFFFF, 400, 0xE000 | 50, 500, 0]),
            [400, 450, 500]
        );
        // a step word with nothing before it is skipped, the value after it kept
        assert_eq!(dpi_list(&[0xE000 | 50, 400, 800, 0]), [400, 800]);
    }

    #[test]
    fn battery_flags() {
        let b = battery(&[0x10, 0x1E, 0x00]);
        assert_eq!(
            (b.millivolts, b.status, b.critical, b.percent),
            (4126, ChargeStatus::Discharging, false, None)
        );
        assert_eq!(battery(&[0x10, 0x1E, 0x81]).status, ChargeStatus::Full);
        assert!(battery(&[0x10, 0x1E, 0x20]).critical);
    }

    #[test]
    fn macro_ops_decode_the_proven_macro() {
        use crate::encode::MacroOp::*;
        let body = [
            0x43, 0, 4, 0x40, 0, 0x32, 0x44, 0, 4, 0x40, 0, 0x32, 0x02, 0xFF,
        ];
        assert_eq!(
            macro_ops(&body),
            [
                Key {
                    down: true,
                    mods: 0,
                    usage: 4
                },
                Delay(50),
                Key {
                    down: false,
                    mods: 0,
                    usage: 4
                },
                Delay(50),
                RepeatWhileHeld,
                End
            ]
        );
    }

    #[test]
    fn macro_ops_stop_at_end_or_sector_end() {
        use crate::encode::MacroOp::*;
        assert_eq!(macro_ops(&[0x01, 0xFF, 0x43, 0, 4]), [WaitRelease, End]);
        // No FF, and the last 3-byte op is cut short: what came before it, then the cut opcode.
        assert_eq!(
            macro_ops(&[0x40, 0, 0x32, 0x43, 0]),
            [Delay(50), Unknown(0x43)]
        );
        assert_eq!(macro_ops(&[0x01, 0x02]), [WaitRelease, RepeatWhileHeld]);
    }

    /// `40`-`5F` take two argument bytes whatever they mean: an `FF` argument is no end.
    #[test]
    fn macro_ops_keep_the_arguments_of_unknown_wide_opcodes() {
        use crate::encode::MacroOp::*;
        let wide = UnknownWide {
            op: 0x50,
            args: [0xFF, 0x02],
        };
        assert_eq!(macro_ops(&[0x50, 0xFF, 0x02, 0xFF]), [wide, End]);
        // Cut short: the opcode alone, then nothing is trusted.
        assert_eq!(macro_ops(&[0x01, 0x50, 0xFF]), [WaitRelease, Unknown(0x50)]);
    }

    #[test]
    fn macro_ops_round_trip() {
        use crate::encode::{MacroOp::*, macro_bytes};
        for body in [
            &[
                0x43, 0, 4, 0x40, 0, 0x32, 0x44, 0, 4, 0x40, 0, 0x32, 0x02, 0xFF,
            ][..],
            &[0x01, 0x43, 0x02, 4, 0x44, 0x02, 4, 0x03, 0xFF],
            &[
                0x41, 0, 1, 0x42, 0, 1, 0x45, 0x00, 0xE9, 0x46, 0x00, 0xE9, 0xFF,
            ],
            &[0x60, 0x01, 0x23, 0xFF],
            &[0x7E, 0xFF],
            &[0x50, 0xFF, 0x02, 0xFF],
        ] {
            assert_eq!(macro_bytes(&macro_ops(body)), body, "{body:02x?}");
        }
        assert_eq!(
            macro_ops(&[0x60, 1, 0x23]),
            [Jump {
                sector_offset: 0x0123
            }]
        );
    }
}
