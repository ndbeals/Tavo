//! What to write to a mouse: the target settings that differ from what it was last given.

use std::collections::BTreeMap;

use tavo_core::config::{ResolvedMouse, zone_key};
use tavo_core::{Capabilities, Lighting, LightingZone, Mode};

/// What was last written to one mouse.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Applied {
    pub dpi: Option<u16>,
    /// By zone index.
    pub lighting: BTreeMap<u8, Lighting>,
    pub mode: Option<Mode>,
    /// The on-board slot last selected.
    pub slot: Option<u8>,
    pub remap: Option<Vec<u8>>,
    pub spy: Option<bool>,
    pub report_rate: Option<u16>,
}

impl Applied {
    /// Notes a write that succeeded.
    pub fn record(&mut self, write: Write) {
        match write {
            Write::Dpi(dpi) => self.dpi = Some(dpi),
            Write::Lighting { zone, lighting } => {
                self.lighting.insert(zone, lighting);
            }
            Write::Mode(mode) => {
                if mode == Mode::Onboard {
                    // the slot's own settings take over: back in host mode they all go again
                    self.dpi = None;
                    self.remap = None;
                    self.report_rate = None;
                }
                self.mode = Some(mode);
            }
            Write::Slot(slot) => self.slot = Some(slot),
            Write::Remap(table) => self.remap = Some(table),
            Write::Spy(on) => self.spy = Some(on),
            Write::ReportRate(hz) => self.report_rate = Some(hz),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Write {
    Dpi(u16),
    Lighting {
        zone: u8,
        lighting: Lighting,
    },
    Mode(Mode),
    /// setCurrentProfile: may persist, so only on a real switch.
    Slot(u8),
    Remap(Vec<u8>),
    Spy(bool),
    ReportRate(u16),
}

impl Write {
    /// What it sets, in plain words.
    pub fn what(&self) -> &'static str {
        match self {
            Write::Dpi(_) => "DPI",
            Write::Lighting { .. } => "lighting",
            Write::Mode(_) => "the on-board or host mode",
            Write::Slot(_) => "the on-board slot",
            Write::Remap(_) => "the button table",
            Write::Spy(_) => "button reporting",
            Write::ReportRate(_) => "the report rate",
        }
    }
}

/// What one mouse should have now.
#[derive(Debug, Clone, PartialEq)]
pub struct Target {
    /// An on-board profile's slot; `None` is host mode.
    pub onboard_slot: Option<u8>,
    pub dpi: Option<u16>,
    pub report_rate: Option<u16>,
    pub remap: Option<Vec<u8>>,
    pub lighting: Vec<(u8, Lighting)>,
}

/// The writes that bring a mouse to `target`. On-board: spy off, onboard mode, the slot, lighting
/// (the mouse refuses setCurrentProfile in host mode, so the slot comes after the mode).
/// Host: slot 1 when `slot_moved` (the mouse sits on another slot), host mode, the remap table, spy
/// on, report rate, DPI, lighting. Values equal to `applied` are left out.
pub fn plan_writes(target: &Target, slot_moved: bool, applied: &Applied) -> Vec<Write> {
    let mut writes = Vec::new();
    match target.onboard_slot {
        Some(slot) => {
            if applied.spy != Some(false) {
                writes.push(Write::Spy(false));
            }
            if applied.mode != Some(Mode::Onboard) {
                writes.push(Write::Mode(Mode::Onboard));
            }
            if applied.slot != Some(slot) {
                writes.push(Write::Slot(slot));
            }
        }
        None => {
            if slot_moved {
                writes.push(Write::Slot(1));
            }
            if applied.mode != Some(Mode::Host) {
                writes.push(Write::Mode(Mode::Host));
            }
            if let Some(table) = target
                .remap
                .as_ref()
                .filter(|t| applied.remap.as_ref() != Some(t))
            {
                writes.push(Write::Remap(table.clone()));
            }
            if applied.spy != Some(true) {
                writes.push(Write::Spy(true));
            }
            if let Some(hz) = target
                .report_rate
                .filter(|hz| applied.report_rate != Some(*hz))
            {
                writes.push(Write::ReportRate(hz));
            }
            if let Some(dpi) = target.dpi.filter(|d| applied.dpi != Some(*d)) {
                writes.push(Write::Dpi(dpi));
            }
        }
    }
    for (zone, lighting) in &target.lighting {
        if applied.lighting.get(zone) != Some(lighting) {
            writes.push(Write::Lighting {
                zone: *zone,
                lighting: lighting.clone(),
            });
        }
    }
    writes
}

/// Each zone `resolved` sets that the mouse can show, by zone index; with lighting disabled, every
/// zone as off.
pub fn zones(resolved: &ResolvedMouse, caps: &Capabilities) -> Vec<(u8, Lighting)> {
    // shortcut: a zone no profile sets stays off after a disable, until the mouse is back on its
    // slot's lighting. Slot 1's LED bytes aren't decoded; send them once they are.
    if resolved.lighting_disabled() {
        return (caps.lighting.iter())
            .filter(|zone| supports(zone, &Lighting::Off))
            .map(|zone| (zone.index, Lighting::Off))
            .collect();
    }
    (resolved.lighting.iter())
        .filter_map(|(key, l)| {
            let zone = caps
                .lighting
                .iter()
                .find(|z| zone_key(&z.location) == *key)?;
            supports(zone, &l.value).then(|| (zone.index, l.value.clone()))
        })
        .collect()
}

/// Whether `lighting` can be sent to `zone`. Breathing's bytes aren't known, so it never is.
pub fn supports(zone: &LightingZone, lighting: &Lighting) -> bool {
    !matches!(lighting, Lighting::Breathing { .. }) && zone.effects.contains(&lighting.effect())
}
