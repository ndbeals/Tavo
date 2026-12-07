//! Resolving a profile: its settings merged over its parent chain, each value tagged with the
//! profile it came from.

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{ButtonAction, MacroDef, MouseButton, Profile, ProfileId};
use crate::{Lighting, LightingEffect};

/// A value and the profile it came from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Sourced<T> {
    pub value: T,
    pub from: ProfileId,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ResolvedMouse {
    pub stages: BTreeMap<u8, Sourced<u16>>,
    pub default_stage: Option<Sourced<u8>>,
    pub shift: Option<Sourced<u16>>,
    pub report_rate: Option<Sourced<u16>>,
    /// Under the lighting lock it's the lock holder's, or nobody's.
    pub lighting_off: Option<Sourced<bool>>,
    pub lighting: BTreeMap<String, Sourced<Lighting>>,
    pub buttons: BTreeMap<String, Sourced<ButtonAction>>,
    /// Only what G-Shift sets: overlay it on `buttons`.
    pub gshift: BTreeMap<String, Sourced<ButtonAction>>,
}

impl ResolvedMouse {
    /// The DPI of the default stage, the one value that gets applied.
    pub fn applied_dpi(&self) -> Option<u16> {
        let stage = self.default_stage.as_ref()?.value;
        self.stages.get(&stage).map(|s| s.value)
    }

    /// Whether every zone is to be off, whatever it is set to.
    pub fn lighting_disabled(&self) -> bool {
        self.lighting_off.as_ref().is_some_and(|off| off.value)
    }
}

/// Something wrong with the profiles. The resolver finds the first three; the daemon the rest.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ProfileProblem {
    MissingParent {
        profile: ProfileId,
        parent: ProfileId,
    },
    /// `profile`'s parent line closes a loop of parents: the walk stops there.
    Cycle {
        profile: ProfileId,
    },
    MissingDefault,
    /// `profile` repeats an app link of a profile before it (by id), which wins.
    DuplicateLink {
        profile: ProfileId,
        app: String,
    },
    /// `settings.toml`'s `pinned` names no profile.
    MissingPinned {
        profile: ProfileId,
    },
    /// `settings.toml`'s `lighting_lock` names no profile.
    MissingLightingLock {
        profile: ProfileId,
    },
    /// `profile` sets lighting for a zone a connected mouse (by model key) doesn't have.
    UnsupportedZone {
        profile: ProfileId,
        mouse: String,
        zone: String,
    },
    /// `profile` sets an effect a connected mouse (by model key) can't show on that zone, or that
    /// isn't sent to mice yet.
    UnsupportedEffect {
        profile: ProfileId,
        mouse: String,
        zone: String,
        effect: LightingEffect,
    },
    /// `profile` sets a DPI a connected mouse (by model key) can't take.
    UnsupportedDpi {
        profile: ProfileId,
        mouse: String,
        dpi: u16,
    },
    /// `profile`'s stages, in number order, don't rise: stage 1 isn't the lowest DPI, so the
    /// mouse's DPI buttons go the wrong way. A stage edit of the profile sorts its own stages.
    StagesNotAscending {
        profile: ProfileId,
        mouse: String,
    },
    /// `button` runs or stops a macro no profile in the chain defines.
    MissingMacro {
        profile: ProfileId,
        mouse: String,
        button: String,
        gshift: bool,
        name: String,
    },
    /// `button` in the G-Shift set is itself G-Shift.
    GShiftInGShift {
        profile: ProfileId,
        mouse: String,
        button: String,
    },
    /// None of G1 to G5 is left click: `profile` bound G1 (or the last left click) away. Its button
    /// set resolves as its parent's.
    NoLeftClick {
        profile: ProfileId,
        mouse: String,
        gshift: bool,
    },
    /// `profile` takes onboard slot `slot` after a profile before it (by id), which wins.
    DuplicateSlot {
        profile: ProfileId,
        slot: u8,
    },
    /// `default` has an `onboard` slot; it is the host-mode profile and has none.
    OnboardOnDefault,
    /// Macro `name` is a toggle, but no button stops it.
    ToggleWithoutStop {
        profile: ProfileId,
        name: String,
    },
    /// `button` can't be bound natively and isn't a software action, so it does nothing onboard.
    NotOnboard {
        profile: ProfileId,
        mouse: String,
        button: String,
        why: String,
    },
    /// `button` runs a macro in the mouse's firmware, which the daemon doesn't take over.
    FirmwareMacroButton {
        mouse: String,
        button: String,
    },
}

impl ProfileProblem {
    /// A setting a connected mouse can't do, or a button that does less than asked: the files may be
    /// shared across mice, so not an error.
    pub fn is_warning(&self) -> bool {
        matches!(
            self,
            ProfileProblem::UnsupportedZone { .. }
                | ProfileProblem::UnsupportedEffect { .. }
                | ProfileProblem::UnsupportedDpi { .. }
                | ProfileProblem::StagesNotAscending { .. }
                | ProfileProblem::NotOnboard { .. }
                | ProfileProblem::FirmwareMacroButton { .. }
        )
    }
}

/// A profile's settings merged over its parents, each with the profile it came from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Resolved {
    pub profile: ProfileId,
    /// The profile first, `default` last (a standalone profile ends the chain, without `default`).
    pub chain: Vec<ProfileId>,
    pub mice: BTreeMap<String, ResolvedMouse>,
    pub macros: BTreeMap<String, Sourced<MacroDef>>,
    /// The profile's own slot, never inherited; none for `default` and for a profile that loses
    /// its slot to another (see [`onboard_slot`]).
    pub onboard: Option<u8>,
    pub problems: Vec<ProfileProblem>,
}

/// `id`, its parents, then `default`, unless a profile on the way is standalone: the chain ends
/// there. A missing parent or a cycle ends the walk there; a cycle is
/// reported on the profile whose parent closes it. `default`'s own parent is ignored.
pub fn chain(
    profiles: &BTreeMap<ProfileId, Profile>,
    id: &ProfileId,
) -> (Vec<ProfileId>, Option<ProfileProblem>) {
    let default = ProfileId::default_id();
    let mut out = vec![id.clone()];
    let mut problem = None;
    let standalone = |id: &ProfileId| profiles.get(id).is_some_and(|p| p.standalone);
    while let Some(cur) = out.last().filter(|c| **c != default && !standalone(c)) {
        let Some(parent) = profiles.get(cur).and_then(|p| p.parent.clone()) else {
            break;
        };
        if parent == default {
            break;
        }
        if out.contains(&parent) {
            problem = Some(ProfileProblem::Cycle {
                profile: cur.clone(),
            });
            break;
        }
        if !profiles.contains_key(&parent) {
            problem = Some(ProfileProblem::MissingParent {
                profile: cur.clone(),
                parent,
            });
            break;
        }
        out.push(parent);
    }
    if out
        .last()
        .is_some_and(|last| *last != default && !standalone(last))
    {
        out.push(default);
    }
    (out, problem)
}

fn src<T>(value: T, from: &ProfileId) -> Sourced<T> {
    Sourced {
        value,
        from: from.clone(),
    }
}

/// Merges `chain` (nearest first) per leaf into `mice` and `macros`; with `lighting_only` only
/// lighting.
fn merge(
    profiles: &BTreeMap<ProfileId, Profile>,
    chain: &[ProfileId],
    lighting_only: bool,
    mice: &mut BTreeMap<String, ResolvedMouse>,
    macros: &mut BTreeMap<String, Sourced<MacroDef>>,
) {
    for pid in chain.iter().rev() {
        let Some(profile) = profiles.get(pid) else {
            continue;
        };
        if !lighting_only {
            for (name, m) in &profile.macros {
                macros.insert(name.clone(), src(m.clone(), pid));
            }
        }
        for (key, s) in &profile.mice {
            let m = mice.entry(key.clone()).or_default();
            for (zone, l) in &s.lighting {
                m.lighting.insert(zone.clone(), src(l.clone(), pid));
            }
            m.lighting_off = s
                .lighting_off
                .map(|v| src(v, pid))
                .or(m.lighting_off.take());
            if lighting_only {
                continue;
            }
            for (n, dpi) in &s.dpi.stages {
                m.stages.insert(*n, src(*dpi, pid));
            }
            m.default_stage = s
                .dpi
                .default_stage
                .map(|v| src(v, pid))
                .or(m.default_stage.take());
            m.shift = s.dpi.shift.map(|v| src(v, pid)).or(m.shift.take());
            m.report_rate = s.report_rate.map(|v| src(v, pid)).or(m.report_rate.take());
            for (b, v) in &s.buttons {
                m.buttons.insert(b.clone(), src(v.clone(), pid));
            }
            for (b, v) in &s.gshift {
                m.gshift.insert(b.clone(), src(v.clone(), pid));
            }
        }
    }
}

/// Whether one of G1 to G5 is native left click, or G1 is unset (the mouse's own left click). A
/// button `gshift` binds to something else isn't native: it leaves the remap table.
pub fn has_native_left(
    buttons: &BTreeMap<String, Sourced<ButtonAction>>,
    gshift: &BTreeMap<String, Sourced<ButtonAction>>,
) -> bool {
    let left = ButtonAction::Mouse(MouseButton::Left);
    ["g1", "g2", "g3", "g4", "g5"].iter().any(|b| {
        let normal = buttons.get(*b).map(|s| &s.value);
        let normal = normal.or((*b == "g1").then_some(&left));
        normal == Some(&left) && gshift.get(*b).is_none_or(|s| s.value == left)
    })
}

/// Where the normal set, or the normal set under G-Shift, loses its left click.
fn left_click_lost(m: &ResolvedMouse) -> Option<(bool, ProfileId)> {
    let mut held = m.buttons.clone();
    held.extend(m.gshift.clone());
    let none = BTreeMap::new();
    // A failing set has g1 bound, in the set or in `over`: an unset g1 passes.
    let lost = |gshift, set: &BTreeMap<String, Sourced<ButtonAction>>, over| {
        let g1 = set.get("g1").or(m.gshift.get("g1"));
        (!has_native_left(set, over)).then(|| {
            (
                gshift,
                g1.map_or_else(ProfileId::default_id, |s| s.from.clone()),
            )
        })
    };
    lost(false, &m.buttons, &m.gshift).or_else(|| lost(true, &held, &none))
}

/// `id`'s on-board slot as it's used: none for `default` (the host-mode profile, slot 1 by
/// itself), nor for a profile that loses its slot to one before it by id ([`slot_problems`]).
pub fn onboard_slot(profiles: &BTreeMap<ProfileId, Profile>, id: &ProfileId) -> Option<u8> {
    let default = ProfileId::default_id();
    let slot = profiles.get(id)?.onboard.filter(|_| *id != default)?;
    let (first, _) = (profiles.iter()).find(|(i, p)| **i != default && p.onboard == Some(slot))?;
    (first == id).then_some(slot)
}

/// `OnboardOnDefault` and `DuplicateSlot` (the second profile by id loses) over all profiles.
pub fn slot_problems(profiles: &BTreeMap<ProfileId, Profile>) -> Vec<ProfileProblem> {
    let default = ProfileId::default_id();
    let mut out = Vec::new();
    if profiles.get(&default).is_some_and(|p| p.onboard.is_some()) {
        out.push(ProfileProblem::OnboardOnDefault);
    }
    let mut seen = std::collections::BTreeSet::new();
    for (id, p) in profiles.iter().filter(|(id, _)| **id != default) {
        if let Some(slot) = p.onboard.filter(|s| !seen.insert(*s)) {
            out.push(ProfileProblem::DuplicateSlot {
                profile: id.clone(),
                slot,
            });
        }
    }
    out
}

/// Reports the left-click rule and broken button references of `m`; a mouse that loses its left
/// click gets the buttons of the nearest suffix of `chain` that keeps it, or none.
fn button_problems(
    profiles: &BTreeMap<ProfileId, Profile>,
    chain: &[ProfileId],
    key: &str,
    m: &mut ResolvedMouse,
    macros: &BTreeMap<String, Sourced<MacroDef>>,
    problems: &mut Vec<ProfileProblem>,
) {
    for (gshift, set) in [(false, &m.buttons), (true, &m.gshift)] {
        for (button, s) in set {
            let (mouse, button, profile) = (key.to_owned(), button.clone(), s.from.clone());
            match &s.value {
                ButtonAction::Macro(name) | ButtonAction::Stop(name)
                    if !macros.contains_key(name) =>
                {
                    problems.push(ProfileProblem::MissingMacro {
                        profile,
                        mouse,
                        button,
                        gshift,
                        name: name.clone(),
                    });
                }
                ButtonAction::GShift if gshift => {
                    problems.push(ProfileProblem::GShiftInGShift {
                        profile,
                        mouse,
                        button,
                    });
                }
                _ => {}
            }
        }
    }
    let Some((gshift, profile)) = left_click_lost(m) else {
        return;
    };
    problems.push(ProfileProblem::NoLeftClick {
        profile,
        mouse: key.to_owned(),
        gshift,
    });
    for i in 1..=chain.len() {
        let (mut mice, mut unused) = (BTreeMap::new(), BTreeMap::new());
        merge(profiles, &chain[i..], false, &mut mice, &mut unused);
        let parent = mice.remove(key).unwrap_or_default();
        if left_click_lost(&parent).is_none() {
            (m.buttons, m.gshift) = (parent.buttons, parent.gshift);
            return;
        }
    }
}

pub fn resolve(
    profiles: &BTreeMap<ProfileId, Profile>,
    active: &ProfileId,
    lighting_lock: Option<&ProfileId>,
) -> Resolved {
    let default = ProfileId::default_id();
    let (chain, problem) = if profiles.contains_key(active) || *active == default {
        self::chain(profiles, active)
    } else {
        (vec![default.clone()], None)
    };
    let mut problems: Vec<_> = problem.into_iter().collect();
    if !profiles.contains_key(&default) {
        problems.push(ProfileProblem::MissingDefault);
    }
    let (mut mice, mut macros) = (BTreeMap::new(), BTreeMap::new());
    merge(profiles, &chain, false, &mut mice, &mut macros);
    if let Some(lock) = lighting_lock.filter(|l| profiles.contains_key(*l)) {
        let lock_chain = self::chain(profiles, lock).0;
        // only the lock holder can disable lighting while it holds
        mice.values_mut().for_each(|m| m.lighting_off = None);
        merge(profiles, &lock_chain, true, &mut mice, &mut macros);
    }
    for (key, m) in &mut mice {
        button_problems(profiles, &chain, key, m, &macros, &mut problems);
        if !m.stages.values().map(|s| s.value).is_sorted() {
            problems.push(ProfileProblem::StagesNotAscending {
                profile: active.clone(),
                mouse: key.clone(),
            });
        }
    }
    Resolved {
        profile: active.clone(),
        chain,
        mice,
        macros,
        onboard: onboard_slot(profiles, active),
        problems,
    }
}
