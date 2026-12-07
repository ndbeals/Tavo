//! Firmware byte encoders: the inverse of `decode`.

use tavo_core::Binding;

use crate::decode::SPECIAL;

/// One 4-byte button binding; `decode::binding` reads it back.
pub fn binding_bytes(b: &Binding) -> [u8; 4] {
    let target = |behavior: u8, sector: u16, offset: u16| {
        let [s0, s1] = sector.to_be_bytes();
        let [o0, o1] = offset.to_be_bytes();
        [behavior | (s0 & 0x0F), s1, o0, o1]
    };
    match *b {
        Binding::MouseButton { n } => {
            let [m0, m1] = (1u16 << (n - 1)).to_be_bytes();
            [0x80, 0x01, m0, m1]
        }
        Binding::Key { modifiers, key } => [0x80, 0x02, modifiers, key],
        Binding::Consumer { usage } => {
            let [u0, u1] = usage.to_be_bytes();
            [0x80, 0x03, u0, u1]
        }
        Binding::Special { ref action } => {
            let code = SPECIAL.iter().position(|a| a == action);
            let code = match (code, action) {
                (Some(i), _) => i as u8,
                (None, tavo_core::SpecialAction::Other(c)) => *c,
                (None, _) => unreachable!("every SpecialAction is in SPECIAL or Other"),
            };
            [0x90, code, 0, 0]
        }
        Binding::Macro { sector, offset } => target(0x00, sector, offset),
        Binding::StopMacro { sector, offset } => target(0x10, sector, offset),
        Binding::StopAllMacros => [0x20, 0, 0, 0],
        Binding::Disabled => [0xFF; 4],
        Binding::Unknown { bytes } => bytes,
    }
}

/// One step of an on-board macro (opcodes from docs/protocol.md).
#[derive(Debug, Clone, PartialEq)]
pub enum MacroOp {
    Key {
        down: bool,
        mods: u8,
        usage: u8,
    },
    Mouse {
        down: bool,
        mask: u16,
    },
    Consumer {
        down: bool,
        usage: u16,
    },
    Delay(u16),
    WaitRelease,
    RepeatWhileHeld,
    RepeatUntilCancelled,
    /// Opcode `60`: jump to a macro sector and offset; kept as a step, never followed.
    Jump {
        sector_offset: u16,
    },
    /// An opcode `47`-`5F`, which takes two argument bytes like the rest of `40`-`5F`; what it does is unknown.
    UnknownWide {
        op: u8,
        args: [u8; 2],
    },
    /// Any other opcode this code doesn't know, one byte; whatever follows decodes as steps of its own.
    /// Also a `40`-`5F` or `60` opcode cut short by the end of the bytes.
    Unknown(u8),
    End,
}

pub fn macro_bytes(ops: &[MacroOp]) -> Vec<u8> {
    let mut out = Vec::new();
    for op in ops {
        match *op {
            MacroOp::Key { down, mods, usage } => {
                out.extend([if down { 0x43 } else { 0x44 }, mods, usage]);
            }
            MacroOp::Mouse { down, mask } => {
                out.push(if down { 0x41 } else { 0x42 });
                out.extend(mask.to_be_bytes());
            }
            MacroOp::Consumer { down, usage } => {
                out.push(if down { 0x45 } else { 0x46 });
                out.extend(usage.to_be_bytes());
            }
            MacroOp::Delay(ms) => {
                out.push(0x40);
                out.extend(ms.to_be_bytes());
            }
            MacroOp::WaitRelease => out.push(0x01),
            MacroOp::RepeatWhileHeld => out.push(0x02),
            MacroOp::RepeatUntilCancelled => out.push(0x03),
            MacroOp::Jump { sector_offset } => {
                out.push(0x60);
                out.extend(sector_offset.to_be_bytes());
            }
            MacroOp::UnknownWide { op, args } => {
                out.push(op);
                out.extend(args);
            }
            MacroOp::Unknown(op) => out.push(op),
            MacroOp::End => out.push(0xFF),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decode;
    use crate::fixtures::{SECTOR1, hex};

    #[test]
    fn binding_round_trip() {
        let s = hex(SECTOR1);
        for range in [32..96, 96..160] {
            for b in s[range].chunks(4) {
                assert_eq!(binding_bytes(&decode::binding(b)), b, "{b:02x?}");
            }
        }
    }

    #[test]
    fn proven_macro_bytes() {
        use MacroOp::*;
        let ops = [
            Key {
                down: true,
                mods: 0,
                usage: 4,
            },
            Delay(50),
            Key {
                down: false,
                mods: 0,
                usage: 4,
            },
            Delay(50),
            RepeatWhileHeld,
            End,
        ];
        assert_eq!(macro_bytes(&ops), hex("43000440003244000440003202FF"));
    }

    #[test]
    fn stop_binding_bytes() {
        let b = Binding::StopMacro {
            sector: 6,
            offset: 0,
        };
        assert_eq!(binding_bytes(&b), [0x10, 0x06, 0x00, 0x00]);
    }
}
