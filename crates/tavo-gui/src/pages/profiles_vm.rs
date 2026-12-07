//! The Profiles page's pure parts: the tree, the search, the rows of "What X changes", the
//! slot line and what the controls may offer.

use std::collections::BTreeSet;
use std::time::SystemTime;

use tavo_core::config::{ButtonAction, DpiAction, ProfileId};

use super::buttons_vm::{binding_label, reset_settings};
use super::lighting_vm::{effect_label, fields_for, hex_text, zone_title};
use crate::model::{ActiveReason, ProfileSummary, ago};
use crate::protocol::{LinkWhen, MouseSetting, ProfileDetail, Profiles};

/// One profile in the tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Node {
    pub id: ProfileId,
    pub name: String,
    /// How many rows "What X changes" has for it.
    pub set_count: usize,
    pub active: bool,
    pub children: Vec<Node>,
}

/// One setting a profile resolves.
#[derive(Clone, Debug, PartialEq)]
pub struct ChangeRow {
    pub label: String,
    /// Empty for none.
    pub value: String,
    /// What inherits it again, if the shown profile sets it.
    pub reset: Vec<MouseSetting>,
    /// The profile that sets it.
    pub from: ProfileId,
    /// The model key it is for; lighting is kept apart from any mouse.
    pub mouse: Option<String>,
}

/// Every profile under its parent, `default` at the root, children by name. A standalone profile is
/// a root of its own, after `default`.
pub fn tree(profiles: &Profiles) -> Vec<Node> {
    fn node(
        id: &ProfileId,
        profiles: &Profiles,
        parent: &dyn Fn(&ProfileId) -> Option<ProfileId>,
        seen: &mut BTreeSet<ProfileId>,
    ) -> Option<Node> {
        let summary = profiles.list.iter().find(|p| p.id == *id)?;
        seen.insert(id.clone());
        let mut children = Vec::new();
        for child in &profiles.list {
            if !seen.contains(&child.id) && parent(&child.id).as_ref() == Some(id) {
                children.extend(node(&child.id, profiles, parent, seen));
            }
        }
        children.sort_by(|a, b| (&a.name, &a.id).cmp(&(&b.name, &b.id)));
        let detail = profiles.details.get(id);
        Some(Node {
            id: id.clone(),
            name: summary.name.clone(),
            set_count: detail.map_or(0, |d| changes(d).len()),
            active: profiles.active.id == *id,
            children,
        })
    }
    // The resolver's chain, so a missing parent reads as it resolves.
    let parent = |id: &ProfileId| {
        let detail = profiles.details.get(id)?;
        detail.reply.resolved.chain.get(1).cloned()
    };
    let mut seen = BTreeSet::new();
    let default = ProfileId::default_id();
    let mut root = node(&default, profiles, &parent, &mut seen);
    let mut standalone = Vec::new();
    for profile in profiles.list.iter().filter(|p| p.standalone) {
        if !seen.contains(&profile.id) {
            standalone.extend(node(&profile.id, profiles, &parent, &mut seen));
        }
    }
    standalone.sort_by(|a, b| (&a.name, &a.id).cmp(&(&b.name, &b.id)));
    // What a loop of parents keeps from the root stands under it.
    for profile in &profiles.list {
        if !seen.contains(&profile.id)
            && let Some(lost) = node(&profile.id, profiles, &parent, &mut seen)
            && let Some(root) = &mut root
        {
            root.children.push(lost);
        }
    }
    root.into_iter().chain(standalone).collect()
}

/// The nodes `keep` takes, with the ancestors that lead to them.
pub fn pruned(nodes: Vec<Node>, keep: &dyn Fn(&ProfileId) -> bool) -> Vec<Node> {
    let kept = nodes.into_iter().filter_map(|mut node| {
        node.children = pruned(node.children, keep);
        (keep(&node.id) || !node.children.is_empty()).then_some(node)
    });
    kept.collect()
}

/// Whether the search finds a profile, by its name or an app linked to it.
pub fn matches(query: &str, summary: &ProfileSummary, detail: &ProfileDetail) -> bool {
    let query = query.trim().to_lowercase();
    let mut texts = std::iter::once(&summary.name)
        .chain(&summary.apps)
        .chain(&detail.running_apps);
    texts.any(|text| text.to_lowercase().contains(&query))
}

/// A button's action as its row says it.
fn action_text(action: &ButtonAction, shift: Option<u16>) -> String {
    match action {
        ButtonAction::Dpi(DpiAction::Shift) => match shift {
            Some(dpi) => format!("DPI shift {dpi}"),
            None => "DPI shift".into(),
        },
        ButtonAction::Macro(name) => format!("Macro {name}"),
        ButtonAction::Stop(name) => format!("Stop {name}"),
        action => binding_label(action, None),
    }
}

/// Everything the profile resolves, one row a setting: buttons, G-Shift buttons, DPI, report
/// rate, then lighting. A DPI-shift button's row has the shift value.
pub fn rows(detail: &ProfileDetail) -> Vec<ChangeRow> {
    let id = &detail.reply.resolved.profile;
    let mut rows = Vec::new();
    for (mouse, m) in &detail.reply.resolved.mice {
        let mut push = |label: String, value: String, from: &ProfileId, reset| {
            rows.push(ChangeRow {
                label,
                value,
                reset,
                from: from.clone(),
                mouse: Some(mouse.clone()),
            });
        };
        let shift = m.shift.as_ref();
        // Whether a button's row already says what the shift value's owner set.
        let mut shift_said = false;
        for (gshift, set) in [(false, &m.buttons), (true, &m.gshift)] {
            let numbered = set.iter().filter_map(|(key, bound)| {
                let button: u8 = key.strip_prefix('g')?.parse().ok()?;
                Some((button, bound))
            });
            let mut numbered: Vec<_> = numbered.collect();
            numbered.sort_by_key(|(button, _)| *button);
            for (button, bound) in numbered {
                if bound.value == ButtonAction::Dpi(DpiAction::Shift) {
                    shift_said |= shift.is_some_and(|s| s.from != *id || bound.from == *id);
                }
                let layer = if gshift { "G-Shift " } else { "" };
                push(
                    format!("{layer}G{button}"),
                    action_text(&bound.value, shift.map(|s| s.value)),
                    &bound.from,
                    reset_settings(detail, mouse, button, gshift),
                );
            }
        }
        if let Some(first) = m.stages.values().next() {
            let own: Vec<u8> = (m.stages.iter())
                .filter(|(_, s)| s.from == *id)
                .map(|(&stage, _)| stage)
                .collect();
            let values: Vec<String> = m.stages.values().map(|s| s.value.to_string()).collect();
            let reset = own.iter();
            let reset = reset.map(|&stage| MouseSetting::DpiStage { stage, dpi: None });
            let from = if own.is_empty() { &first.from } else { id };
            push(
                "DPI stages".into(),
                values.join(" / "),
                from,
                reset.collect(),
            );
        }
        if let Some(stage) = &m.default_stage {
            let reset = vec![MouseSetting::DefaultStage(None)];
            let value = format!("stage {}", stage.value);
            push("Default DPI".into(), value, &stage.from, reset);
        }
        if let Some(shift) = shift.filter(|_| !shift_said) {
            let reset = vec![MouseSetting::Shift(None)];
            push(
                "DPI shift".into(),
                shift.value.to_string(),
                &shift.from,
                reset,
            );
        }
        if let Some(rate) = &m.report_rate {
            let reset = vec![MouseSetting::ReportRate(None)];
            let value = format!("{} Hz", rate.value);
            push("Report rate".into(), value, &rate.from, reset);
        }
    }
    let lit = |label: String, value: String, from: &ProfileId, reset| ChangeRow {
        label,
        value,
        reset: vec![reset],
        from: from.clone(),
        mouse: None,
    };
    for (zone, lighting) in &detail.lighting {
        let mut value = effect_label(lighting.value.effect).to_owned();
        if fields_for(lighting.value.effect).colour {
            value = format!("{value} {}", hex_text(lighting.value.rgb));
        }
        let reset = MouseSetting::Lighting {
            zone: zone.clone(),
            lighting: None,
        };
        let label = format!("{} lighting", zone_title(zone));
        rows.push(lit(label, value, &lighting.from, reset));
    }
    if let Some(off) = &detail.lighting_off {
        let value = if off.value { "off" } else { "on" };
        let reset = MouseSetting::LightingOff(None);
        rows.push(lit("Lighting".into(), value.into(), &off.from, reset));
    }
    rows
}

/// What the profile sets itself.
pub fn changes(detail: &ProfileDetail) -> Vec<ChangeRow> {
    let id = &detail.reply.resolved.profile;
    let mut rows = rows(detail);
    rows.retain(|row| row.from == *id);
    rows
}

/// "On-board: slot 2 · saved 3 days ago", or "Not on the mouse".
pub fn slot_line(detail: &ProfileDetail, now: SystemTime) -> String {
    let Some(onboard) = detail.reply.onboard else {
        return "Not on the mouse".into();
    };
    let slot = format!("On-board: slot {}", onboard.slot);
    match detail.saved_at {
        Some(at) => format!("{slot} · saved {}", ago(at, now)),
        None => slot,
    }
}

/// What the profile can inherit from: not itself, nothing that inherits from it. `default`
/// inherits from nothing.
pub fn parent_choices(profiles: &Profiles, id: &ProfileId) -> Vec<ProfileId> {
    if *id == ProfileId::default_id() {
        return Vec::new();
    }
    let free = profiles.list.iter().filter(|other| {
        let detail = profiles.details.get(&other.id);
        detail.is_some_and(|d| !d.reply.resolved.chain.contains(id))
    });
    free.map(|other| other.id.clone()).collect()
}

/// The profile's app links, the "in focus" ones first.
pub fn links(summary: &ProfileSummary, detail: &ProfileDetail) -> Vec<(String, LinkWhen)> {
    let focus = summary
        .apps
        .iter()
        .map(|app| (app.clone(), LinkWhen::Focus));
    let running = detail.running_apps.iter();
    let running = running.map(|app| (app.clone(), LinkWhen::Running));
    focus.chain(running).collect()
}

/// What "Disable lighting in this profile" sends. Turning it off only inherits again, unless a
/// parent disables the lights, which takes a "no" of the profile's own.
pub fn lighting_off_setting(profiles: &Profiles, id: &ProfileId, off: bool) -> MouseSetting {
    let parent = || {
        let detail = profiles.details.get(id)?;
        let parent = detail.reply.resolved.chain.get(1)?;
        profiles.details.get(parent)?.lighting_off.as_ref()
    };
    let value = off.then_some(true);
    let value = value.or_else(|| parent().is_some_and(|p| p.value).then_some(false));
    MouseSetting::LightingOff(value)
}

/// "Active now: Shooter (…)": the app to name, and why.
pub fn active_reason(profiles: &Profiles) -> (Option<String>, &'static str) {
    match profiles.active.reason {
        ActiveReason::Pinned => (None, "pinned"),
        ActiveReason::Manual => (None, "picked by hand"),
        ActiveReason::Default => (None, "no app matched"),
        ActiveReason::App => match &profiles.active_app {
            Some(app) => (Some(app.clone()), " in focus"),
            None => (None, "an app in focus"),
        },
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*` alone: keep the names plain.
    use std::time::{Duration, SystemTime};

    use super::{
        ChangeRow, Node, changes, lighting_off_setting, links, matches, parent_choices, pruned,
        slot_line, tree,
    };
    use crate::fake::FakeDaemon;
    use crate::model::{OnboardState, OnboardStatus, ProfileId};
    use crate::protocol::{Edit, Inbound, LinkWhen, MouseSetting, Profiles, Request, Update};

    fn id(id: &str) -> ProfileId {
        ProfileId::new(id).unwrap()
    }

    fn profiles_of(daemon: &FakeDaemon) -> Profiles {
        let found = daemon.snapshot().into_iter().find_map(|m| match m {
            Inbound::Update(Update::Profiles(p)) => Some(*p),
            _ => None,
        });
        found.expect("a profiles update")
    }

    fn seeded() -> Profiles {
        profiles_of(&FakeDaemon::seeded())
    }

    fn names(nodes: &[Node]) -> String {
        let one = |n: &Node| match n.children.is_empty() {
            true => n.name.clone(),
            false => format!("{}[{}]", n.name, names(&n.children)),
        };
        nodes.iter().map(one).collect::<Vec<_>>().join(", ")
    }

    fn texts(rows: &[ChangeRow]) -> Vec<String> {
        let text = |r: &ChangeRow| format!("{} · {}", r.label, r.value);
        rows.iter().map(text).collect()
    }

    #[test]
    fn tree_nests_by_parent() {
        let all = seeded();
        assert_eq!(
            names(&tree(&all)),
            "Default[Desktop[Browser], Games[Racing, Shooter, Strategy]]"
        );
        // A loop a hand edit made still shows every profile, once.
        let mut looped = all.clone();
        for p in &mut looped.list {
            if p.id == id("games") {
                p.parent = Some(id("shooter"));
            }
        }
        let shown = names(&tree(&looped));
        for name in ["Games", "Shooter", "Strategy", "Racing", "Browser"] {
            assert_eq!(shown.matches(name).count(), 1, "{shown}");
        }
    }

    #[test]
    fn a_standalone_profile_is_a_root_after_default() {
        let mut daemon = FakeDaemon::seeded();
        let games = Edit::MakeStandalone {
            profile: id("games"),
        };
        daemon.handle(Request::Edit(games));
        let all = profiles_of(&daemon);
        assert_eq!(
            names(&tree(&all)),
            "Default[Desktop[Browser]], Games[Racing, Shooter, Strategy]"
        );
        // It can't take a parent from its own children, and still takes any other.
        let choices = parent_choices(&all, &id("games"));
        assert!(choices.contains(&id("desktop")) && !choices.contains(&id("shooter")));
    }

    #[test]
    fn set_count_counts_rows() {
        fn flat(nodes: &[Node], out: &mut Vec<(String, usize)>) {
            for node in nodes {
                out.push((node.name.clone(), node.set_count));
                flat(&node.children, out);
            }
        }
        let all = seeded();
        let mut counts = Vec::new();
        flat(&tree(&all), &mut counts);
        counts.sort();
        let want = [
            ("Browser", 2),
            ("Default", 12),
            ("Desktop", 4),
            ("Games", 3),
            ("Racing", 4),
            ("Shooter", 6),
            ("Strategy", 5),
        ];
        assert_eq!(counts, want.map(|(n, c)| (n.to_owned(), c)));

        // Screen 16's rows, in its order.
        let shooter = changes(&all.details[&id("shooter")]);
        assert_eq!(
            texts(&shooter),
            [
                "G6 · DPI shift 400",
                "G9 · Macro Reload burst",
                "DPI stages · 800 / 1600 / 3200 / 6400 / 12000",
                "Default DPI · stage 2",
                "Logo lighting · Breathing #FF6B6B",
                "Lighting · on",
            ]
        );
        let button = |button| MouseSetting::Button {
            button,
            gshift: false,
            action: None,
        };
        assert_eq!(shooter[0].reset, [button(6), MouseSetting::Shift(None)]);
        assert_eq!(shooter[1].reset, [button(9)]);
        let stages = (1..=5).map(|stage| MouseSetting::DpiStage { stage, dpi: None });
        assert_eq!(shooter[2].reset, stages.collect::<Vec<_>>());
        assert_eq!(shooter[3].reset, [MouseSetting::DefaultStage(None)]);
        // Buttons count up, not as their names sort.
        let default = texts(&changes(&all.details[&ProfileId::default_id()]));
        assert!(default[0].starts_with("G1 "), "{default:?}");
        assert!(default[6].starts_with("G8 "), "{default:?}");
        assert!(default[7].starts_with("G10 "), "{default:?}");
    }

    #[test]
    fn search_matches_name_or_app_path() {
        let all = seeded();
        let found = |query: &str| -> Vec<String> {
            let hit = |p: &&crate::model::ProfileSummary| matches(query, p, &all.details[&p.id]);
            all.list
                .iter()
                .filter(hit)
                .map(|p| p.name.clone())
                .collect()
        };
        // "arena" is in a "while running" link, "exampleshooter" in an "in focus" one.
        assert_eq!(found("arena"), ["Shooter"]);
        assert_eq!(found(" ExampleShooter.exe "), ["Shooter"]);
        assert_eq!(found("rAc"), ["Racing"]);
        assert_eq!(found("").len(), 7);
    }

    #[test]
    fn slot_line_text() {
        let mut detail = seeded().details[&id("shooter")].clone();
        let now = SystemTime::UNIX_EPOCH + Duration::from_secs(10_000_000);
        detail.saved_at = Some(now - Duration::from_secs(3 * 86_400));
        assert_eq!(
            slot_line(&detail, now),
            "On-board: slot 2 · saved 3 days ago"
        );
        detail.saved_at = None;
        assert_eq!(slot_line(&detail, now), "On-board: slot 2");
        detail.reply.onboard = None;
        assert_eq!(slot_line(&detail, now), "Not on the mouse");
        detail.reply.onboard = Some(OnboardStatus {
            slot: 1,
            state: OnboardState::Unknown,
            saved_at: None,
        });
        assert_eq!(slot_line(&detail, now), "On-board: slot 1");
    }

    #[test]
    fn disable_lighting_is_one_inherited_setting() {
        let mut daemon = FakeDaemon::seeded();
        let set = |daemon: &mut FakeDaemon, profile: &str, off| {
            daemon.handle(Request::Edit(Edit::SetMouse {
                profile: id(profile),
                mouse: "g502-lightspeed".into(),
                settings: vec![MouseSetting::LightingOff(off)],
            }));
        };
        let lighting = |daemon: &FakeDaemon, profile: &str| {
            let rows = changes(&profiles_of(daemon).details[&id(profile)]);
            let found = rows.into_iter().filter(|r| r.label == "Lighting");
            found.collect::<Vec<_>>()
        };
        set(&mut daemon, "games", Some(true));
        let games = lighting(&daemon, "games");
        assert_eq!(texts(&games), ["Lighting · off"]);
        assert_eq!(games[0].reset, [MouseSetting::LightingOff(None)]);
        // Its child inherits it, and doesn't count it as its own.
        assert!(lighting(&daemon, "racing").is_empty());
        set(&mut daemon, "racing", Some(false));
        assert_eq!(texts(&lighting(&daemon, "racing")), ["Lighting · on"]);
        set(&mut daemon, "games", None);
        assert!(lighting(&daemon, "games").is_empty());
    }

    #[test]
    fn parent_choices_exclude_itself_and_descendants() {
        let all = seeded();
        let choices = |p: &str| parent_choices(&all, &id(p));
        let ids = |ids: &[&str]| ids.iter().map(|p| id(p)).collect::<Vec<_>>();
        assert_eq!(choices("games"), ids(&["browser", "default", "desktop"]));
        assert_eq!(
            choices("shooter"),
            ids(&[
                "browser", "default", "desktop", "games", "racing", "strategy"
            ])
        );
        // `default` has no parent to choose.
        assert_eq!(choices("default"), []);
    }

    #[test]
    fn disable_lighting_turns_off_by_inheriting() {
        let mut daemon = FakeDaemon::seeded();
        let setting = |daemon: &FakeDaemon, profile: &str, off| {
            lighting_off_setting(&profiles_of(daemon), &id(profile), off)
        };
        assert_eq!(
            setting(&daemon, "shooter", true),
            MouseSetting::LightingOff(Some(true))
        );
        assert_eq!(
            setting(&daemon, "shooter", false),
            MouseSetting::LightingOff(None)
        );
        daemon.handle(Request::Edit(Edit::SetMouse {
            profile: id("games"),
            mouse: "g502-lightspeed".into(),
            settings: vec![MouseSetting::LightingOff(Some(true))],
        }));
        assert_eq!(
            setting(&daemon, "shooter", false),
            MouseSetting::LightingOff(Some(false))
        );
    }

    #[test]
    fn a_search_keeps_the_way_to_what_it_finds() {
        let all = seeded();
        let found = pruned(tree(&all), &|p| *p == id("browser"));
        assert_eq!(names(&found), "Default[Desktop[Browser]]");
        assert!(pruned(tree(&all), &|_| false).is_empty());
    }

    #[test]
    fn a_shift_value_of_its_own_is_a_row() {
        let mut daemon = FakeDaemon::seeded();
        daemon.handle(Request::Edit(Edit::SetMouse {
            profile: id("strategy"),
            mouse: "g502-lightspeed".into(),
            settings: vec![MouseSetting::Shift(Some(600))],
        }));
        let rows = changes(&profiles_of(&daemon).details[&id("strategy")]);
        assert_eq!(rows.len(), 6);
        assert!(texts(&rows).contains(&"DPI shift · 600".to_owned()));
    }

    #[test]
    fn links_say_when() {
        let all = seeded();
        let shooter = all.list.iter().find(|p| p.id == id("shooter")).unwrap();
        assert_eq!(
            links(shooter, &all.details[&shooter.id]),
            [
                (
                    r"D:\Games\ExampleShooter\ExampleShooter.exe".to_owned(),
                    LinkWhen::Focus
                ),
                (r"D:\Games\Arena\".to_owned(), LinkWhen::Running),
            ]
        );
    }
}
