//! What to write to a mouse: the resolved settings that differ from what it was last given.

use std::collections::BTreeMap;

use tavo_core::config::{ResolvedMouse, zone_key};
use tavo_core::{Capabilities, Lighting};

/// What was last written to one mouse.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Applied {
    pub dpi: Option<u16>,
    /// By zone index.
    pub lighting: BTreeMap<u8, Lighting>,
}

impl Applied {
    /// Notes a write that succeeded.
    pub fn record(&mut self, write: Write) {
        match write {
            Write::Dpi(dpi) => self.dpi = Some(dpi),
            Write::Lighting { zone, lighting } => {
                self.lighting.insert(zone, lighting);
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Write {
    Dpi(u16),
    Lighting { zone: u8, lighting: Lighting },
}

/// The writes that bring a mouse to `resolved`: the default stage's DPI (else the onboard
/// profile's, `onboard_dpi`), and each zone the profile sets that the mouse has. Values equal
/// to `applied` are left out.
pub fn plan_writes(
    resolved: Option<&ResolvedMouse>,
    caps: &Capabilities,
    onboard_dpi: Option<u16>,
    applied: &Applied,
) -> Vec<Write> {
    let mut writes = Vec::new();
    let dpi = resolved
        .and_then(ResolvedMouse::applied_dpi)
        .or(onboard_dpi);
    if let Some(dpi) = dpi.filter(|d| applied.dpi != Some(*d)) {
        writes.push(Write::Dpi(dpi));
    }
    for (key, lighting) in resolved.into_iter().flat_map(|r| &r.lighting) {
        let Some(zone) = caps.lighting.iter().find(|z| zone_key(&z.location) == *key) else {
            continue;
        };
        if applied.lighting.get(&zone.index) != Some(&lighting.value) {
            writes.push(Write::Lighting {
                zone: zone.index,
                lighting: lighting.value.clone(),
            });
        }
    }
    writes
}
