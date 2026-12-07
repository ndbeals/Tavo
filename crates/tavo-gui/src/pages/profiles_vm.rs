//! The Profiles page's pure parts: the tree, the search, the rows of "What X changes", the
//! slot line and what the controls may offer.

use std::collections::BTreeSet;
use std::time::SystemTime;

use tavo_core::config::{ButtonAction, DpiAction, ProfileId};

use super::buttons_vm::{binding_label, reset_settings};
use super::lighting_vm::{effect_label, fields_for, hex_text, zone_title};
use crate::model::{ActiveReason, ProfileSummary, ago, name_of};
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

/// Which card of the grouped list a setting is in, in the order they come.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Buttons,
    GShift,
    Dpi,
    Lighting,
}

impl Group {
    pub const ALL: [Group; 4] = [Group::Buttons, Group::GShift, Group::Dpi, Group::Lighting];

    pub fn title(self) -> &'static str {
        match self {
            Group::Buttons => "BUTTONS",
            Group::GShift => "G-SHIFT",
            Group::Dpi => "DPI & REPORT RATE",
            Group::Lighting => "LIGHTING",
        }
    }
}

/// One setting a profile resolves.
#[derive(Clone, Debug, PartialEq)]
pub struct ChangeRow {
    pub group: Group,
    pub label: String,
    /// Empty for none.
    pub value: String,
    /// The colour its lighting shows, if it shows one.
    pub swatch: Option<[u8; 3]>,
    /// The default stage's place among the DPI stages' values, from 0: numbers can have gaps.
    pub default_at: Option<usize>,
    /// What gives the shown profile this value for its own.
    pub set: Vec<MouseSetting>,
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
    let chain = &detail.reply.resolved.chain;
    let mut rows = Vec::new();
    for (mouse, m) in &detail.reply.resolved.mice {
        let mut push = |group, label: String, value: String, from: &ProfileId, set, reset| {
            rows.push(ChangeRow {
                group,
                label,
                value,
                swatch: None,
                default_at: None,
                set,
                reset,
                from: from.clone(),
                mouse: Some(mouse.clone()),
            });
        };
        let shift = m.shift.as_ref();
        // Whether a button's row already says the shift value, from where the button is from.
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
                    shift_said |= shift.is_some_and(|s| s.from == bound.from);
                }
                let (group, layer) = match gshift {
                    true => (Group::GShift, "G-Shift "),
                    false => (Group::Buttons, ""),
                };
                let own = MouseSetting::Button {
                    button,
                    gshift,
                    action: Some(bound.value.clone()),
                };
                push(
                    group,
                    format!("{layer}G{button}"),
                    action_text(&bound.value, shift.map(|s| s.value)),
                    &bound.from,
                    vec![own],
                    reset_settings(detail, mouse, button, gshift),
                );
            }
        }
        if let Some(first) = m.stages.values().next() {
            // The nearest profile of the chain that sets any stage.
            let nearest = (chain.iter()).find(|p| m.stages.values().any(|s| s.from == **p));
            let own: Vec<u8> = (m.stages.iter())
                .filter(|(_, s)| s.from == *id)
                .map(|(&stage, _)| stage)
                .collect();
            let values: Vec<String> = m.stages.values().map(|s| s.value.to_string()).collect();
            let reset = own.iter();
            let reset = reset.map(|&stage| MouseSetting::DpiStage { stage, dpi: None });
            let set = m.stages.iter().map(|(&stage, s)| MouseSetting::DpiStage {
                stage,
                dpi: Some(s.value),
            });
            push(
                Group::Dpi,
                "DPI stages".into(),
                values.join(" / "),
                nearest.unwrap_or(&first.from),
                set.collect(),
                reset.collect(),
            );
        }
        if let Some(stage) = &m.default_stage {
            let reset = vec![MouseSetting::DefaultStage(None)];
            let value = format!("stage {}", stage.value);
            let set = vec![MouseSetting::DefaultStage(Some(stage.value))];
            push(
                Group::Dpi,
                "Default DPI".into(),
                value,
                &stage.from,
                set,
                reset,
            );
        }
        if let Some(shift) = shift.filter(|_| !shift_said) {
            let reset = vec![MouseSetting::Shift(None)];
            push(
                Group::Dpi,
                "DPI shift".into(),
                shift.value.to_string(),
                &shift.from,
                vec![MouseSetting::Shift(Some(shift.value))],
                reset,
            );
        }
        if let Some(rate) = &m.report_rate {
            let reset = vec![MouseSetting::ReportRate(None)];
            let value = format!("{} Hz", rate.value);
            let set = vec![MouseSetting::ReportRate(Some(rate.value))];
            push(
                Group::Dpi,
                "Report rate".into(),
                value,
                &rate.from,
                set,
                reset,
            );
        }
        // After the last push, which holds `rows` until then.
        let default = m.default_stage.as_ref().map(|s| s.value);
        let at = default.and_then(|d| m.stages.keys().position(|&stage| stage == d));
        let own =
            |row: &&mut ChangeRow| row.label == "DPI stages" && row.mouse.as_ref() == Some(mouse);
        if let Some(row) = rows.iter_mut().find(own) {
            row.default_at = at;
        }
    }
    let lit = |label: String, value: String, from: &ProfileId, set, reset| ChangeRow {
        group: Group::Lighting,
        label,
        value,
        swatch: None,
        default_at: None,
        set: vec![set],
        reset: vec![reset],
        from: from.clone(),
        mouse: None,
    };
    for (zone, lighting) in &detail.lighting {
        let mut value = effect_label(lighting.value.effect).to_owned();
        let colour = fields_for(lighting.value.effect).colour;
        if colour {
            value = format!("{value} {}", hex_text(lighting.value.rgb));
        }
        let set = MouseSetting::Lighting {
            zone: zone.clone(),
            lighting: Some(lighting.value),
        };
        let reset = MouseSetting::Lighting {
            zone: zone.clone(),
            lighting: None,
        };
        let label = format!("{} lighting", zone_title(zone));
        rows.push(ChangeRow {
            swatch: colour.then_some(lighting.value.rgb),
            ..lit(label, value, &lighting.from, set, reset)
        });
    }
    if let Some(off) = &detail.lighting_off {
        let value = if off.value { "off" } else { "on" };
        let set = MouseSetting::LightingOff(Some(off.value));
        let reset = MouseSetting::LightingOff(None);
        rows.push(lit("Lighting".into(), value.into(), &off.from, set, reset));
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

/// One profile of the shown one's chain.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Layer {
    pub id: ProfileId,
    pub name: String,
    /// How many of the shown profile's settings come from it.
    pub gives: usize,
}

/// A setting of the shown profile, and what each profile of its chain sets for it.
#[derive(Clone, Debug, PartialEq)]
pub struct Setting {
    pub row: ChangeRow,
    /// One per layer.
    pub own: Vec<Option<String>>,
}

/// The shown profile's settings against its chain, itself first.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cascade {
    pub layers: Vec<Layer>,
    pub settings: Vec<Setting>,
}

impl Cascade {
    /// The layer that gives the setting; none for a profile outside the chain.
    pub fn source(&self, setting: &Setting) -> Option<usize> {
        (self.layers.iter()).position(|layer| layer.id == setting.row.from)
    }

    /// The nearest value under the one that counts, and its layer.
    pub fn replaced<'a>(&self, setting: &'a Setting) -> Option<(usize, &'a str)> {
        let under = self.source(setting)? + 1;
        let own = setting.own.iter().enumerate().skip(under);
        own.filter_map(|(i, value)| Some((i, value.as_deref()?)))
            .next()
    }
}

pub fn cascade(profiles: &Profiles, id: &ProfileId) -> Option<Cascade> {
    let detail = profiles.details.get(id)?;
    let chain = &detail.reply.resolved.chain;
    let rows = rows(detail);
    let layers = chain.iter().map(|layer| Layer {
        id: layer.clone(),
        name: name_of(&profiles.list, layer),
        gives: rows.iter().filter(|row| row.from == *layer).count(),
    });
    let layers: Vec<Layer> = layers.collect();
    let own: Vec<Vec<ChangeRow>> = (chain.iter())
        .map(|layer| profiles.details.get(layer).map(changes).unwrap_or_default())
        .collect();
    let settings = rows.into_iter().map(|row| {
        let same = |other: &&ChangeRow| other.mouse == row.mouse && other.label == row.label;
        let own = own
            .iter()
            .map(|rows| rows.iter().find(same).map(|other| other.value.clone()));
        Setting {
            own: own.collect(),
            row,
        }
    });
    Some(Cascade {
        settings: settings.collect(),
        layers,
    })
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
        ChangeRow, Group, Node, cascade, changes, lighting_off_setting, links, matches,
        parent_choices, pruned, rows, slot_line, tree,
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

    fn set(daemon: &mut FakeDaemon, profile: &str, setting: MouseSetting) {
        daemon.handle(Request::Edit(Edit::SetMouse {
            profile: id(profile),
            mouse: "g502-lightspeed".into(),
            settings: vec![setting],
        }));
    }

    #[test]
    fn a_cascade_is_the_chain_and_what_each_gives() {
        let found = cascade(&seeded(), &id("shooter")).unwrap();
        let layers: Vec<_> = (found.layers.iter())
            .map(|l| (l.name.as_str(), l.gives))
            .collect();
        assert_eq!(layers, [("Shooter", 6), ("Games", 2), ("Default", 9)]);
        assert_eq!(found.settings.len(), 17);
        let count = |group| {
            found
                .settings
                .iter()
                .filter(|s| s.row.group == group)
                .count()
        };
        assert_eq!(
            [Group::Buttons, Group::GShift, Group::Dpi, Group::Lighting].map(count),
            [11, 0, 3, 3]
        );
    }

    #[test]
    fn a_setting_knows_what_each_profile_sets_and_what_it_replaces() {
        let found = cascade(&seeded(), &id("shooter")).unwrap();
        let of = |label: &str| {
            let hit = found.settings.iter().find(|s| s.row.label == label);
            hit.expect(label)
        };
        let g6 = of("G6");
        assert_eq!(
            g6.own,
            [
                Some("DPI shift 400".to_owned()),
                Some("DPI shift 800".to_owned()),
                None
            ]
        );
        assert_eq!(found.source(g6), Some(0));
        assert_eq!(found.replaced(g6), Some((1, "DPI shift 800")));
        // The nearest value below, past a profile that says nothing.
        assert_eq!(
            found.replaced(of("DPI stages")),
            Some((2, "400 / 800 / 1600"))
        );
        let g1 = of("G1");
        assert_eq!(g1.own, [None, None, Some("Left click".to_owned())]);
        assert_eq!((found.source(g1), found.replaced(g1)), (Some(2), None));
    }

    #[test]
    fn overriding_copies_the_value_it_has_now() {
        let all = seeded();
        let shooter = rows(&all.details[&id("shooter")]);
        let set_of = |label: &str| {
            let hit = shooter.iter().find(|r| r.label == label);
            hit.expect(label).set.clone()
        };
        assert_eq!(
            set_of("Report rate"),
            [MouseSetting::ReportRate(Some(1000))]
        );
        assert!(matches!(
            set_of("G1")[..],
            [MouseSetting::Button {
                button: 1,
                gshift: false,
                action: Some(_)
            }]
        ));
        assert!(matches!(
            set_of("DPI indicator lighting")[..],
            [MouseSetting::Lighting {
                lighting: Some(_),
                ..
            }]
        ));
        assert_eq!(set_of("DPI stages").len(), 5);
        assert_eq!(set_of("Default DPI"), [MouseSetting::DefaultStage(Some(2))]);
        assert_eq!(set_of("Lighting"), [MouseSetting::LightingOff(Some(false))]);
    }

    #[test]
    fn stages_come_from_the_nearest_profile_that_sets_one() {
        let mut daemon = FakeDaemon::seeded();
        let stage = MouseSetting::DpiStage {
            stage: 2,
            dpi: Some(900),
        };
        set(&mut daemon, "games", stage);
        let found = cascade(&profiles_of(&daemon), &id("racing")).unwrap();
        let hit = found.settings.iter().find(|s| s.row.label == "DPI stages");
        assert_eq!(hit.unwrap().row.from, id("games"));
    }

    #[test]
    fn the_default_stage_is_marked_by_its_place_not_its_number() {
        let mut daemon = FakeDaemon::seeded();
        // Stages 1 and 3 are left, and 3 is the default: the second of the two.
        let gone = MouseSetting::DpiStage {
            stage: 2,
            dpi: None,
        };
        set(&mut daemon, "default", gone);
        set(&mut daemon, "default", MouseSetting::DefaultStage(Some(3)));
        let all = rows(&profiles_of(&daemon).details[&id("desktop")]);
        let stages = all.iter().find(|r| r.label == "DPI stages").unwrap();
        assert_eq!(
            (stages.value.as_str(), stages.default_at),
            ("400 / 1600", Some(1))
        );
    }

    #[test]
    fn a_shift_value_from_elsewhere_than_its_button_is_a_row() {
        let mut daemon = FakeDaemon::seeded();
        // Shooter keeps its own G6 and takes the shift value from Games again.
        set(&mut daemon, "shooter", MouseSetting::Shift(None));
        let all = rows(&profiles_of(&daemon).details[&id("shooter")]);
        let shift = all.iter().find(|r| r.label == "DPI shift").unwrap();
        assert_eq!((shift.value.as_str(), &shift.from), ("800", &id("games")));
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
