//! Resolving a profile: its settings merged over its parent chain, each value tagged with the
//! profile it came from.

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{ButtonAction, MacroDef, Profile, ProfileId};
use crate::Lighting;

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
    /// `profile` sets a DPI a connected mouse (by model key) can't take.
    UnsupportedDpi {
        profile: ProfileId,
        mouse: String,
        dpi: u16,
    },
}

impl ProfileProblem {
    /// A setting a connected mouse can't do: the files may be shared across mice, so not an error.
    pub fn is_warning(&self) -> bool {
        matches!(
            self,
            ProfileProblem::UnsupportedZone { .. } | ProfileProblem::UnsupportedDpi { .. }
        )
    }
}

/// A profile's settings merged over its parents, each with the profile it came from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Resolved {
    pub profile: ProfileId,
    /// The profile first, `default` last.
    pub chain: Vec<ProfileId>,
    pub mice: BTreeMap<String, ResolvedMouse>,
    pub macros: BTreeMap<String, Sourced<MacroDef>>,
    /// The profile's own slot, never inherited.
    pub onboard: Option<u8>,
    pub problems: Vec<ProfileProblem>,
}

/// `id`, its parents, then `default`. A missing parent or a cycle ends the walk there; a cycle is
/// reported on the profile whose parent closes it. `default`'s own parent is ignored.
pub fn chain(
    profiles: &BTreeMap<ProfileId, Profile>,
    id: &ProfileId,
) -> (Vec<ProfileId>, Option<ProfileProblem>) {
    let default = ProfileId::default_id();
    let mut out = vec![id.clone()];
    let mut problem = None;
    while let Some(cur) = out.last().filter(|c| **c != default) {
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
    if out.last() != Some(&default) {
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
        merge(profiles, &lock_chain, true, &mut mice, &mut macros);
    }
    Resolved {
        profile: active.clone(),
        chain,
        mice,
        macros,
        onboard: profiles.get(active).and_then(|p| p.onboard),
        problems,
    }
}
