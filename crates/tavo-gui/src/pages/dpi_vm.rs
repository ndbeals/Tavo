//! The DPI page's pure parts: the stage rows, the scale, typed values and what a delete does.

use tavo_core::DpiCaps;
use tavo_core::config::{ButtonAction, DpiAction, ResolvedMouse};

use super::buttons_vm::snap_dpi;
use crate::model::ProfileId;
use crate::protocol::MouseSetting;

/// The stages the mouse holds.
pub const MAX_STAGES: usize = 5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StageRow {
    pub stage: u8,
    pub dpi: u16,
    pub default: bool,
    /// The mouse is at this DPI now.
    pub active: bool,
    /// The shown profile sets it, so it can delete it.
    pub set_here: bool,
}

/// The stages by number. `current` is the DPI the mouse is at; of two stages with it, the first
/// is the active one.
pub fn stage_rows(m: &ResolvedMouse, profile: &ProfileId, current: Option<u16>) -> Vec<StageRow> {
    let default = m.default_stage.as_ref().map(|d| d.value);
    let active = m.stages.iter().find(|(_, s)| Some(s.value) == current);
    let active = active.map(|(&stage, _)| stage);
    let rows = m.stages.iter().map(|(&stage, s)| StageRow {
        stage,
        dpi: s.value,
        default: Some(stage) == default,
        active: Some(stage) == active,
        set_here: s.from == *profile,
    });
    rows.collect()
}

/// Where a DPI sits on the scale from 100 (0) to 25,600 (1), logarithmically.
pub fn scale_position(dpi: u16) -> f32 {
    // 25,600 is 100 times two to the eighth.
    ((f32::from(dpi) / 100.).log2() / 8.).clamp(0., 1.)
}

/// The DPI at a position on the scale (the inverse of [`scale_position`]), as the nearest the mouse
/// can do.
pub fn dpi_at(position: f32, caps: &DpiCaps) -> Option<u16> {
    let dpi = 100. * (position.clamp(0., 1.) * 8.).exp2();
    accept_dpi(&format!("{dpi:.0}"), caps)
}

/// What dragging `stage` to `dpi` sets: the stages stay in DPI order, so a stage dragged past its
/// neighbours swaps places with them. Each stage whose DPI changes gets its new one (an inherited
/// stage in between is copied into the profile), and the default follows its DPI to its new stage.
pub fn drag_settings(rows: &[StageRow], stage: u8, dpi: u16) -> Vec<MouseSetting> {
    // (DPI, where it was); ties keep their order, as the daemon sorts them.
    let mut moved: Vec<(u16, usize)> = (rows.iter().enumerate())
        .map(|(at, r)| (if r.stage == stage { dpi } else { r.dpi }, at))
        .collect();
    moved.sort_unstable();
    let changed = rows
        .iter()
        .zip(&moved)
        .filter(|(r, (dpi, _))| r.dpi != *dpi);
    let mut settings: Vec<_> = changed
        .map(|(r, (dpi, _))| MouseSetting::DpiStage {
            stage: r.stage,
            dpi: Some(*dpi),
        })
        .collect();
    let default = rows.iter().position(|r| r.default);
    let now = default.and_then(|d| moved.iter().position(|(_, at)| *at == d));
    if let (Some(d), Some(now)) = (default, now)
        && now != d
    {
        settings.push(MouseSetting::DefaultStage(Some(rows[now].stage)));
    }
    settings
}

/// A typed DPI as the nearest the mouse can do; `None` keeps the old value.
pub fn accept_dpi(typed: &str, caps: &DpiCaps) -> Option<u16> {
    snap_dpi(typed, &caps.values)
}

/// What "+ Add stage" does: the first free number, at the DPI of the last stage, or 800 with none.
pub fn new_stage(rows: &[StageRow], caps: &DpiCaps) -> Option<MouseSetting> {
    if rows.len() >= MAX_STAGES {
        return None;
    }
    let stage = (1..).find(|n| rows.iter().all(|r| r.stage != *n))?;
    let like = rows.last().map_or(800, |r| r.dpi);
    let dpi = accept_dpi(&like.to_string(), caps)?;
    Some(MouseSetting::DpiStage {
        stage,
        dpi: Some(dpi),
    })
}

/// The DPI-shift line: "400 DPI on G6".
pub fn shift_line(m: Option<&ResolvedMouse>) -> String {
    let shift = ButtonAction::Dpi(DpiAction::Shift);
    let mut buttons: Vec<u8> = m
        .into_iter()
        .flat_map(|m| m.buttons.iter().chain(&m.gshift))
        .filter(|(_, bound)| bound.value == shift)
        .filter_map(|(name, _)| name.strip_prefix('g')?.parse().ok())
        .collect();
    buttons.sort_unstable();
    buttons.dedup();
    let buttons: Vec<_> = buttons.iter().map(|n| format!("G{n}")).collect();
    let dpi = m.and_then(|m| m.shift.as_ref()).map(|s| s.value);
    match (dpi, buttons.is_empty()) {
        (Some(dpi), false) => format!("{dpi} DPI on {}", buttons.join(", ")),
        (Some(dpi), true) => format!("{dpi} DPI, on no button"),
        (None, false) => format!("No DPI set, on {}", buttons.join(", ")),
        (None, true) => "Not set".into(),
    }
}

/// What deleting a stage the profile sets does. Where the profile sets every later stage too,
/// those move down a number, the last one goes and the default follows its stage. Where one comes
/// from a parent, only this profile's value goes, so nothing inherited is copied into it.
// shortcut: stages merge by number, so a parent's stage with the dropped number shows through; add
// a "removed" stage value to the profile file if someone needs to drop an inherited stage.
pub fn delete_settings(rows: &[StageRow], stage: u8) -> Vec<MouseSetting> {
    let gone = |stage| MouseSetting::DpiStage { stage, dpi: None };
    let Some(at) = rows.iter().position(|r| r.stage == stage) else {
        return Vec::new();
    };
    let rest = &rows[at..];
    if !rest.iter().all(|r| r.set_here) {
        return vec![gone(stage)];
    }
    let moved = rest.windows(2).map(|pair| MouseSetting::DpiStage {
        stage: pair[0].stage,
        dpi: Some(pair[1].dpi),
    });
    let mut settings: Vec<_> = moved.collect();
    let last = rows[rows.len() - 1].stage;
    settings.push(gone(last));
    if let Some(default) = rows.iter().position(|r| r.default) {
        // A default after the deleted stage moves down with its DPI; a deleted last one passes
        // to the stage before it.
        let down = default > at || (default == at && default == rows.len() - 1);
        if down && default > 0 {
            let stage = rows[default - 1].stage;
            settings.push(MouseSetting::DefaultStage(Some(stage)));
        }
    }
    settings
}

#[cfg(test)]
mod tests {
    use tavo_core::DpiCaps;
    use tavo_core::config::{ButtonAction, DpiAction, ResolvedMouse, Sourced};

    use super::*;
    use crate::fake::FakeDaemon;
    use crate::model::{ProfileId, model_key};
    use crate::protocol::{Inbound, MouseSetting, Update};

    #[test]
    fn scale_is_logarithmic() {
        assert_eq!(scale_position(100), 0.0);
        assert_eq!(scale_position(1600), 0.5);
        assert_eq!(scale_position(25_600), 1.0);
    }

    #[test]
    fn position_and_dpi_round_trip() {
        let caps = DpiCaps {
            values: (1..=512).map(|n| n * 50).collect(),
        };
        for dpi in [100, 800, 1600, 12_000, 25_600] {
            assert_eq!(dpi_at(scale_position(dpi), &caps), Some(dpi));
        }
        assert_eq!(dpi_at(-1., &caps), Some(100));
        assert_eq!(dpi_at(2., &caps), Some(25_600));
    }

    #[test]
    fn a_drag_past_a_neighbour_swaps_the_stages() {
        let stage = |stage, dpi| MouseSetting::DpiStage {
            stage,
            dpi: Some(dpi),
        };
        let rows = shooter_rows(None);
        // 800 1600 3200 6400 12000, the default is stage 2 (1600).
        assert_eq!(drag_settings(&rows, 3, 3200), []);
        assert_eq!(drag_settings(&rows, 3, 3300), [stage(3, 3300)]);
        // Stage 2 (the default) up past stage 3: the two swap and the default goes with it.
        assert_eq!(
            drag_settings(&rows, 2, 4000),
            [
                stage(2, 3200),
                stage(3, 4000),
                MouseSetting::DefaultStage(Some(3))
            ]
        );
        // Stage 5 down to the bottom: every stage moves up one, the default's DPI with it.
        assert_eq!(
            drag_settings(&rows, 5, 400),
            [
                stage(1, 400),
                stage(2, 800),
                stage(3, 1600),
                stage(4, 3200),
                stage(5, 6400),
                MouseSetting::DefaultStage(Some(3)),
            ]
        );
    }

    #[test]
    fn typed_dpi_snaps_or_is_dropped() {
        let caps = DpiCaps {
            values: vec![400, 800, 1600],
        };
        let accept = |typed| accept_dpi(typed, &caps);
        assert_eq!(accept("1000"), Some(800));
        assert_eq!(accept("1300"), Some(1600));
        assert_eq!(accept("0"), Some(400));
        assert_eq!(accept("99999"), Some(1600));
        assert_eq!(accept(""), None);
        assert_eq!(accept("12a"), None);
    }

    fn shooter_rows(current: Option<u16>) -> Vec<StageRow> {
        let snapshot = FakeDaemon::seeded().snapshot();
        let profiles = snapshot.into_iter().find_map(|m| match m {
            Inbound::Update(Update::Profiles(p)) => Some(p),
            _ => None,
        });
        let id = ProfileId::new("shooter").unwrap();
        let detail = profiles.unwrap().details.remove(&id).unwrap();
        let m = &detail.reply.resolved.mice[&model_key("G502 LIGHTSPEED")];
        stage_rows(m, &id, current)
    }

    #[test]
    fn rows_mark_default_and_active() {
        let rows = shooter_rows(Some(3200));
        let dpis: Vec<_> = rows.iter().map(|r| (r.stage, r.dpi)).collect();
        assert_eq!(
            dpis,
            [(1, 800), (2, 1600), (3, 3200), (4, 6400), (5, 12000)]
        );
        let marked = |f: fn(&StageRow) -> bool| -> Vec<u8> {
            rows.iter().filter(|r| f(r)).map(|r| r.stage).collect()
        };
        assert_eq!(marked(|r| r.default), [2]);
        assert_eq!(marked(|r| r.active), [3]);
        assert_eq!(marked(|r| r.set_here), [1, 2, 3, 4, 5]);
        assert!(shooter_rows(None).iter().all(|r| !r.active));
    }

    #[test]
    fn shift_line_and_new_stage() {
        let button = |dpi| Sourced {
            value: dpi,
            from: ProfileId::default_id(),
        };
        let mut m = ResolvedMouse::default();
        assert_eq!(shift_line(Some(&m)), "Not set");
        m.shift = Some(button(400));
        assert_eq!(shift_line(Some(&m)), "400 DPI, on no button");
        for name in ["g11", "g6"] {
            let action = Sourced {
                value: ButtonAction::Dpi(DpiAction::Shift),
                from: ProfileId::default_id(),
            };
            m.buttons.insert(name.into(), action);
        }
        assert_eq!(shift_line(Some(&m)), "400 DPI on G6, G11");

        let caps = DpiCaps {
            values: vec![400, 800, 1600],
        };
        let new = MouseSetting::DpiStage {
            stage: 1,
            dpi: Some(800),
        };
        assert_eq!(new_stage(&[], &caps), Some(new));
        assert_eq!(new_stage(&shooter_rows(None), &caps), None);
    }

    #[test]
    fn delete_shifts_later_stages_down() {
        let stage = |stage, dpi| MouseSetting::DpiStage { stage, dpi };
        let mut rows = shooter_rows(None);
        // The default (stage 2) follows its DPI down.
        assert_eq!(
            delete_settings(&rows, 1),
            [
                stage(1, Some(1600)),
                stage(2, Some(3200)),
                stage(3, Some(6400)),
                stage(4, Some(12000)),
                stage(5, None),
                MouseSetting::DefaultStage(Some(1)),
            ]
        );
        assert_eq!(delete_settings(&rows, 5), [stage(5, None)]);
        // A later stage comes from a parent: only this profile's own value goes.
        rows[4].set_here = false;
        assert_eq!(delete_settings(&rows, 1), [stage(1, None)]);
    }
}
