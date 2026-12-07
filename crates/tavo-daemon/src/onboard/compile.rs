//! A resolved profile compiled to on-board flash sectors (layout in docs/protocol.md).

use std::collections::BTreeMap;

use tavo_core::config::{
    ButtonAction, DpiAction, MacroDef, ProfileId, ProfileProblem, Resolved, ResolvedMouse, Sourced,
    Step, Tilt, us_char,
};
use tavo_core::{Binding, SpecialAction};
use tavo_hidpp::decode::{binding, sector_with_crc};
use tavo_hidpp::encode::{MacroOp, binding_bytes, macro_bytes};

/// How long a tapped key, click or media key stays down.
const TAP_MS: u16 = 20;

/// Whole sectors, CRC included, for one slot.
#[derive(Debug, Clone, PartialEq)]
pub struct SaveImage {
    pub slot: u8,
    pub profile: Vec<u8>,
    /// (sector, contents) for each macro sector that holds a macro.
    pub macros: Vec<(u16, Vec<u8>)>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Compiled {
    pub image: SaveImage,
    pub problems: Vec<ProfileProblem>,
}

/// Slot `slot`'s macro sectors: every 5th from 6, so saving one slot never touches another's.
pub fn macro_sectors(slot: u8, sector_count: u8) -> Vec<u16> {
    (6..u16::from(sector_count))
        .filter(|s| (s - 6) % 5 + 1 == u16::from(slot))
        .collect()
}

/// `resolved`'s settings for `mouse` over `base` (slot 1's sector, which sets the sector size).
/// `Err` only when the macros don't fit in `macro_sectors`.
pub fn compile(
    resolved: &Resolved,
    mouse: &str,
    slot: u8,
    name: &str,
    base: &[u8],
    macro_sectors: &[u16],
) -> Result<Compiled, String> {
    let empty = ResolvedMouse::default();
    let m = resolved.mice.get(mouse).unwrap_or(&empty);
    let size = base.len();
    let mut c = Compiler {
        resolved,
        mouse,
        room: size - 2,
        sectors: macro_sectors,
        bodies: Vec::new(),
        placed: BTreeMap::new(),
        problems: Vec::new(),
    };
    let mut p = base[..size - 2].to_vec();

    if let Some(r) = &m.report_rate {
        p[0] = (1000 / r.value.max(1)).clamp(1, 255) as u8;
    }
    for (&n, dpi) in &m.stages {
        if (1..=5).contains(&n) {
            let i = 3 + 2 * usize::from(n - 1);
            p[i..i + 2].copy_from_slice(&dpi.value.to_le_bytes());
        } else {
            c.not_onboard(
                &dpi.from,
                &format!("stage {n}"),
                "the mouse holds 5 DPI stages",
            );
        }
    }
    if let Some(d) = &m.default_stage {
        if (1..=5).contains(&d.value) {
            p[1] = d.value - 1;
        } else {
            let stage = format!("stage {}", d.value);
            c.not_onboard(&d.from, &stage, "the mouse holds 5 DPI stages");
        }
    }
    if let Some(s) = &m.shift {
        let stages = p[3..13].chunks(2).map(|b| u16::from_le_bytes([b[0], b[1]]));
        match stages.into_iter().position(|d| d == s.value) {
            Some(i) => p[2] = i as u8,
            None => c.not_onboard(&s.from, "shift", &format!("no stage is {} DPI", s.value)),
        }
    }

    let normal: Vec<_> = (1..=16).map(|n| m.buttons.get(&format!("g{n}"))).collect();
    let shifted: Vec<_> = (1..=16)
        .map(|n| {
            let b = format!("g{n}");
            m.gshift.get(&b).or(m.buttons.get(&b))
        })
        .collect();
    for (area, set) in [(32, &normal), (96, &shifted)] {
        for (i, action) in set.iter().enumerate() {
            let (button, at) = (format!("g{}", i + 1), area + 4 * i);
            if let Some(a) = action {
                let b = c.binding(&button, a, set)?;
                p[at..at + 4].copy_from_slice(&binding_bytes(&b));
            } else if let Binding::Macro { .. } | Binding::StopMacro { .. } =
                binding(&p[at..at + 4])
            {
                // Base's macro sectors may be rewritten by any save: the button would run stale bytes.
                p[at..at + 4].fill(0xFF);
                c.problem(ProfileProblem::FirmwareMacroButton {
                    mouse: mouse.to_owned(),
                    button,
                });
            }
        }
    }

    let mut units = Vec::new();
    for ch in name.chars() {
        if units.len() + ch.len_utf16() > 24 {
            break;
        }
        units.extend_from_slice(ch.encode_utf16(&mut [0; 2]));
    }
    let name: Vec<u8> = units.iter().flat_map(|u| u.to_le_bytes()).collect();
    p[160..208].fill(0);
    p[160..160 + name.len()].copy_from_slice(&name);

    let macros = c
        .bodies
        .iter()
        .zip(macro_sectors)
        .map(|(body, &sector)| (sector, sector_with_crc(body, size)))
        .collect();
    Ok(Compiled {
        image: SaveImage {
            slot,
            profile: sector_with_crc(&p, size),
            macros,
        },
        problems: c.problems,
    })
}

struct Compiler<'a> {
    resolved: &'a Resolved,
    mouse: &'a str,
    /// Bytes a sector holds before its CRC.
    room: usize,
    sectors: &'a [u16],
    /// What goes in each of `sectors` used so far.
    bodies: Vec<Vec<u8>>,
    /// Macro name to (sector, offset).
    placed: BTreeMap<String, (u16, u16)>,
    problems: Vec<ProfileProblem>,
}

impl Compiler<'_> {
    /// Each problem once, though the G-Shift area repeats the normal set.
    fn problem(&mut self, p: ProfileProblem) {
        if !self.problems.contains(&p) {
            self.problems.push(p);
        }
    }

    fn not_onboard(&mut self, profile: &ProfileId, button: &str, why: &str) {
        self.problem(ProfileProblem::NotOnboard {
            profile: profile.clone(),
            mouse: self.mouse.to_owned(),
            button: button.to_owned(),
            why: why.to_owned(),
        });
    }

    /// `a` on `button` in `set`, the 16 buttons of the area it's written to.
    fn binding(
        &mut self,
        button: &str,
        a: &Sourced<ButtonAction>,
        set: &[Option<&Sourced<ButtonAction>>],
    ) -> Result<Binding, String> {
        use SpecialAction as S;
        let special = |action| Binding::Special { action };
        Ok(match &a.value {
            ButtonAction::Off => Binding::Disabled,
            ButtonAction::Mouse(b) => Binding::MouseButton { n: b.number() },
            ButtonAction::Key(k) => Binding::Key {
                modifiers: k.mods,
                key: k.key,
            },
            ButtonAction::Media(m) => Binding::Consumer { usage: m.0 },
            ButtonAction::Dpi(d) => special(match d {
                DpiAction::Shift => S::DpiShift,
                DpiAction::Next => S::NextDpi,
                DpiAction::Previous => S::PreviousDpi,
                DpiAction::Cycle => S::CycleDpi,
                DpiAction::Default => S::DefaultDpi,
            }),
            ButtonAction::Tilt(Tilt::Left) => special(S::TiltLeft),
            ButtonAction::Tilt(Tilt::Right) => special(S::TiltRight),
            ButtonAction::GShift => special(S::GShift),
            ButtonAction::Battery => special(S::BatteryIndicator),
            ButtonAction::Profile(_) => {
                let why = "profile buttons would switch slots without the daemon knowing";
                self.not_onboard(&a.from, button, why);
                Binding::Disabled
            }
            ButtonAction::Macro(name) => {
                let stop = ButtonAction::Stop(name.clone());
                if let Some(def) = self.resolved.macros.get(name)
                    && matches!(def.value, MacroDef::Toggle { .. })
                    && !set.iter().flatten().any(|s| s.value == stop)
                {
                    // Re-pressing doesn't stop a toggle on-board: only a stop button does.
                    self.problem(ProfileProblem::ToggleWithoutStop {
                        profile: def.from.clone(),
                        name: name.clone(),
                    });
                    Binding::Disabled
                } else {
                    self.place(name, button, a)?
                        .map_or(Binding::Disabled, |(sector, offset)| Binding::Macro {
                            sector,
                            offset,
                        })
                }
            }
            ButtonAction::Stop(name) => {
                self.place(name, button, a)?
                    .map_or(Binding::Disabled, |(sector, offset)| Binding::StopMacro {
                        sector,
                        offset,
                    })
            }
        })
    }

    /// Where macro `name` is, compiling and packing it on first use. `None` when it can't run
    /// on-board, or doesn't exist (the resolver reports that).
    fn place(
        &mut self,
        name: &str,
        button: &str,
        a: &Sourced<ButtonAction>,
    ) -> Result<Option<(u16, u16)>, String> {
        if let Some(&at) = self.placed.get(name) {
            return Ok(Some(at));
        }
        let Some(def) = self.resolved.macros.get(name) else {
            return Ok(None);
        };
        let (steps, end) = match &def.value {
            MacroDef::Once { steps } => (steps, &[MacroOp::End][..]),
            MacroDef::WhileHeld { steps } => (steps, &[MacroOp::RepeatWhileHeld, MacroOp::End][..]),
            MacroDef::Toggle { steps } => {
                (steps, &[MacroOp::RepeatUntilCancelled, MacroOp::End][..])
            }
            MacroDef::Sequence { .. } => {
                self.not_onboard(&a.from, button, "sequence macros can't run on the mouse");
                return Ok(None);
            }
        };
        let (mut ops, skipped) = macro_ops(steps);
        if !skipped.is_empty() {
            let why = format!("macro {name} types {skipped:?}, which has no US key; skipped");
            self.not_onboard(&a.from, button, &why);
        }
        ops.extend_from_slice(end);
        // Every macro ends in FF, so a full sector still ends in FF.
        let bytes = macro_bytes(&ops);
        if bytes.len() > self.room {
            let room = self.room;
            return Err(format!(
                "macro {name} is {} bytes; a sector holds {room}",
                bytes.len()
            ));
        }
        if self
            .bodies
            .last()
            .is_none_or(|b| b.len() + bytes.len() > self.room)
        {
            if self.bodies.len() == self.sectors.len() {
                return Err(format!(
                    "macro {name} doesn't fit: this slot has {} macro sectors",
                    self.sectors.len()
                ));
            }
            self.bodies.push(Vec::new());
        }
        let i = self.bodies.len() - 1;
        let at = (self.sectors[i], self.bodies[i].len() as u16);
        self.bodies[i].extend(bytes);
        self.placed.insert(name.to_owned(), at);
        Ok(Some(at))
    }
}

/// Firmware steps for `steps`, and the text characters skipped for having no US key.
fn macro_ops(steps: &[Step]) -> (Vec<MacroOp>, String) {
    let (mut ops, mut skipped) = (Vec::new(), String::new());
    let tap = |ops: &mut Vec<MacroOp>, op: &dyn Fn(bool) -> MacroOp| {
        ops.extend([op(true), MacroOp::Delay(TAP_MS), op(false)]);
    };
    for step in steps {
        match step {
            Step::Tap(k) => tap(&mut ops, &|down| MacroOp::Key {
                down,
                mods: k.mods,
                usage: k.key,
            }),
            Step::Down(k) | Step::Up(k) => ops.push(MacroOp::Key {
                down: matches!(step, Step::Down(_)),
                mods: k.mods,
                usage: k.key,
            }),
            Step::Wait(ms) => ops.push(MacroOp::Delay(*ms)),
            Step::Text(text) => {
                for ch in text.chars() {
                    match us_char(ch) {
                        Some((mods, usage)) => {
                            tap(&mut ops, &|down| MacroOp::Key { down, mods, usage })
                        }
                        None => skipped.push(ch),
                    }
                }
            }
            Step::Click(b) => {
                let mask = 1 << (b.number() - 1);
                tap(&mut ops, &|down| MacroOp::Mouse { down, mask });
            }
            Step::Media(m) => tap(&mut ops, &|down| MacroOp::Consumer { down, usage: m.0 }),
        }
    }
    (ops, skipped)
}
