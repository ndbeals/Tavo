use std::collections::BTreeMap;

use super::*;
use crate::Lighting;

fn id(s: &str) -> ProfileId {
    ProfileId::new(s).unwrap()
}

fn prof(parent: Option<&str>) -> Profile {
    Profile {
        parent: parent.map(id),
        ..default_profile()
    }
}

fn mouse(p: &mut Profile) -> &mut MouseSettings {
    p.mice.entry("g502-lightspeed".into()).or_default()
}

fn set(profiles: &mut BTreeMap<ProfileId, Profile>, name: &str, p: Profile) {
    profiles.insert(id(name), p);
}

fn base() -> BTreeMap<ProfileId, Profile> {
    let mut d = default_profile();
    let m = mouse(&mut d);
    m.dpi.stages = BTreeMap::from([(1, 400), (2, 800), (3, 1600)]);
    m.dpi.default_stage = Some(2);
    BTreeMap::from([(ProfileId::default_id(), d)])
}

const KEY: &str = "g502-lightspeed";

#[test]
fn child_overrides_one_stage_inherits_the_rest() {
    let mut ps = base();
    let mut cs2 = prof(Some("default"));
    mouse(&mut cs2).dpi.stages.insert(2, 1200);
    set(&mut ps, "cs2", cs2);
    let r = resolve(&ps, &id("cs2"), None);
    let m = &r.mice[KEY];
    assert_eq!(
        m.stages[&2],
        Sourced {
            value: 1200,
            from: id("cs2")
        }
    );
    assert_eq!(
        m.stages[&1],
        Sourced {
            value: 400,
            from: ProfileId::default_id()
        }
    );
    assert_eq!(m.applied_dpi(), Some(1200));
    assert!(r.problems.is_empty());
}

#[test]
fn three_levels() {
    let mut ps = base();
    let mut fps = prof(Some("default"));
    mouse(&mut fps).lighting.insert(
        "primary".into(),
        Lighting::Fixed {
            rgb: [1, 2, 3],
            brightness: 100,
        },
    );
    set(&mut ps, "fps", fps);
    set(&mut ps, "cs2", prof(Some("fps")));
    let r = resolve(&ps, &id("cs2"), None);
    assert_eq!(r.chain, [id("cs2"), id("fps"), ProfileId::default_id()]);
    assert_eq!(r.mice[KEY].lighting["primary"].from, id("fps"));
}

#[test]
fn missing_parent_falls_back_to_default() {
    let mut ps = base();
    set(&mut ps, "cs2", prof(Some("gone")));
    let (c, p) = chain(&ps, &id("cs2"));
    assert_eq!(c, [id("cs2"), ProfileId::default_id()]);
    assert_eq!(
        p,
        Some(ProfileProblem::MissingParent {
            profile: id("cs2"),
            parent: id("gone")
        })
    );
}

#[test]
fn cycle_is_cut() {
    let mut ps = base();
    set(&mut ps, "a", prof(Some("b")));
    set(&mut ps, "b", prof(Some("a")));
    let (c, p) = chain(&ps, &id("a"));
    assert_eq!(c, [id("a"), id("b"), ProfileId::default_id()]);
    // b's parent line closes the loop
    assert_eq!(p, Some(ProfileProblem::Cycle { profile: id("b") }));
    set(&mut ps, "a", prof(Some("a")));
    let (c, p) = chain(&ps, &id("a"));
    assert_eq!(c, [id("a"), ProfileId::default_id()]);
    assert_eq!(p, Some(ProfileProblem::Cycle { profile: id("a") }));
}

#[test]
fn lighting_lock_wins() {
    let mut ps = base();
    let mut chill = prof(Some("default"));
    mouse(&mut chill)
        .lighting
        .insert("logo".into(), Lighting::Off);
    set(&mut ps, "chill", chill);
    let mut cs2 = prof(Some("default"));
    mouse(&mut cs2).lighting.insert(
        "logo".into(),
        Lighting::Fixed {
            rgb: [9, 9, 9],
            brightness: 100,
        },
    );
    mouse(&mut cs2).lighting.insert(
        "primary".into(),
        Lighting::Fixed {
            rgb: [1, 1, 1],
            brightness: 100,
        },
    );
    set(&mut ps, "cs2", cs2);
    let r = resolve(&ps, &id("cs2"), Some(&id("chill")));
    let l = &r.mice[KEY].lighting;
    assert_eq!(
        l["logo"],
        Sourced {
            value: Lighting::Off,
            from: id("chill")
        }
    );
    assert_eq!(l["primary"].from, id("cs2"));
    let r = resolve(&ps, &id("cs2"), Some(&id("nope")));
    assert_eq!(r.mice[KEY].lighting["logo"].from, id("cs2"));
}

#[test]
fn child_can_turn_lighting_back_on() {
    let mut ps = base();
    let mut games = prof(Some("default"));
    mouse(&mut games).lighting_off = Some(true);
    set(&mut ps, "games", games);
    set(&mut ps, "quiet", prof(Some("games")));
    let mut loud = prof(Some("games"));
    mouse(&mut loud).lighting_off = Some(false);
    set(&mut ps, "loud", loud);
    assert!(resolve(&ps, &id("quiet"), None).mice[KEY].lighting_disabled());
    assert!(!resolve(&ps, &id("loud"), None).mice[KEY].lighting_disabled());
}

#[test]
fn lock_beats_a_profiles_disable() {
    let mut ps = base();
    let mut games = prof(Some("default"));
    mouse(&mut games).lighting_off = Some(true);
    set(&mut ps, "games", games);
    set(&mut ps, "chill", prof(Some("default")));
    let r = resolve(&ps, &id("games"), Some(&id("chill")));
    assert!(!r.mice[KEY].lighting_disabled());
    // and the holder's own disable holds under any profile
    let r = resolve(&ps, &id("chill"), Some(&id("games")));
    assert!(r.mice[KEY].lighting_disabled());
}

#[test]
fn unknown_active_resolves_default() {
    let ps = base();
    let r = resolve(&ps, &id("gone"), None);
    assert_eq!(r.profile, id("gone"));
    assert_eq!(r.chain, [ProfileId::default_id()]);
    assert!(r.problems.is_empty());
}

#[test]
fn missing_default_is_reported() {
    let r = resolve(&BTreeMap::new(), &ProfileId::default_id(), None);
    assert_eq!(r.problems, [ProfileProblem::MissingDefault]);
}

#[test]
fn buttons_gshift_and_macros_inherit_per_entry() {
    let key = |s: &str| ButtonAction::Key(parse_combo(s).unwrap());
    let tap = |s: &str| MacroDef::Once {
        steps: vec![Step::Tap(parse_combo(s).unwrap())],
    };
    let mut ps = base();
    let mut fps = prof(Some("default"));
    mouse(&mut fps).buttons.insert("g4".into(), key("ctrl+c"));
    mouse(&mut fps).gshift.insert("g4".into(), key("ctrl+v"));
    fps.macros.insert("spray".into(), tap("a"));
    set(&mut ps, "fps", fps);
    let mut cs2 = prof(Some("fps"));
    mouse(&mut cs2)
        .buttons
        .insert("g6".into(), ButtonAction::Dpi(DpiAction::Shift));
    cs2.macros.insert("spray".into(), tap("b"));
    cs2.onboard = Some(3);
    set(&mut ps, "cs2", cs2);
    set(&mut ps, "cs2-ranked", prof(Some("cs2")));

    let r = resolve(&ps, &id("cs2"), None);
    let m = &r.mice[KEY];
    assert_eq!(
        m.buttons["g4"],
        Sourced {
            value: key("ctrl+c"),
            from: id("fps")
        }
    );
    assert_eq!(m.buttons["g6"].from, id("cs2"));
    assert_eq!(
        m.gshift["g4"],
        Sourced {
            value: key("ctrl+v"),
            from: id("fps")
        }
    );
    assert_eq!(
        r.macros["spray"],
        Sourced {
            value: tap("b"),
            from: id("cs2")
        }
    );
    assert_eq!(r.onboard, Some(3));
    assert_eq!(resolve(&ps, &id("cs2-ranked"), None).onboard, None);
}

fn left() -> ButtonAction {
    ButtonAction::Mouse(MouseButton::Left)
}

fn key_a() -> ButtonAction {
    ButtonAction::Key(parse_combo("a").unwrap())
}

fn lost(r: &Resolved) -> Vec<&ProfileProblem> {
    (r.problems.iter())
        .filter(|p| matches!(p, ProfileProblem::NoLeftClick { .. }))
        .collect()
}

#[test]
fn unset_g1_counts_as_left_click() {
    let r = resolve(&base(), &ProfileId::default_id(), None);
    assert!(r.problems.is_empty());
}

#[test]
fn rebinding_g1_needs_another_left() {
    let mut ps = base();
    let mut fps = prof(Some("default"));
    mouse(&mut fps).buttons.insert("g4".into(), key_a());
    set(&mut ps, "fps", fps);
    let mut cs2 = prof(Some("fps"));
    mouse(&mut cs2).buttons.insert("g1".into(), key_a());
    set(&mut ps, "cs2", cs2.clone());

    let r = resolve(&ps, &id("cs2"), None);
    assert_eq!(
        r.problems,
        [ProfileProblem::NoLeftClick {
            profile: id("cs2"),
            mouse: KEY.into(),
            gshift: false
        }]
    );
    let m = &r.mice[KEY];
    assert!(!m.buttons.contains_key("g1"));
    assert_eq!(m.buttons["g4"].from, id("fps"));

    mouse(&mut cs2).buttons.insert("g2".into(), left());
    set(&mut ps, "cs2", cs2);
    let r = resolve(&ps, &id("cs2"), None);
    assert!(r.problems.is_empty());
    assert_eq!(r.mice[KEY].buttons["g1"].value, key_a());
}

#[test]
fn left_click_on_g6_does_not_count() {
    let mut ps = base();
    let mut cs2 = prof(Some("default"));
    mouse(&mut cs2).buttons.insert("g1".into(), key_a());
    mouse(&mut cs2).buttons.insert("g6".into(), left());
    set(&mut ps, "cs2", cs2);
    assert_eq!(lost(&resolve(&ps, &id("cs2"), None)).len(), 1);
}

#[test]
fn gshift_set_is_checked_too() {
    let mut ps = base();
    let mut cs2 = prof(Some("default"));
    mouse(&mut cs2).gshift.insert("g1".into(), key_a());
    mouse(&mut cs2).buttons.insert("g4".into(), key_a());
    set(&mut ps, "cs2", cs2);
    let r = resolve(&ps, &id("cs2"), None);
    // G-Shift binding G1 away takes it out of the remap table, so the normal set loses it too
    assert_eq!(
        r.problems,
        [ProfileProblem::NoLeftClick {
            profile: id("cs2"),
            mouse: KEY.into(),
            gshift: false
        }]
    );
    let m = &r.mice[KEY];
    assert!(m.gshift.is_empty() && m.buttons.is_empty());
}

#[test]
fn gshift_rebinding_the_only_left_loses_it_in_the_normal_set() {
    let mut ps = base();
    let mut cs2 = prof(Some("default"));
    mouse(&mut cs2).buttons.insert("g1".into(), left());
    mouse(&mut cs2).gshift.insert("g1".into(), key_a());
    set(&mut ps, "cs2", cs2);
    let r = resolve(&ps, &id("cs2"), None);
    assert_eq!(
        lost(&r),
        [&ProfileProblem::NoLeftClick {
            profile: id("cs2"),
            mouse: KEY.into(),
            gshift: false
        }]
    );
}

#[test]
fn failing_default_uses_no_overrides() {
    let mut ps = base();
    mouse(ps.get_mut(&ProfileId::default_id()).unwrap())
        .buttons
        .insert("g1".into(), key_a());
    set(&mut ps, "cs2", prof(Some("default")));
    let r = resolve(&ps, &id("cs2"), None);
    assert_eq!(lost(&r).len(), 1);
    assert!(r.mice[KEY].buttons.is_empty());
}

#[test]
fn missing_macro_reported() {
    let mut ps = base();
    let mut cs2 = prof(Some("default"));
    mouse(&mut cs2)
        .buttons
        .insert("g4".into(), ButtonAction::Macro("spray".into()));
    mouse(&mut cs2)
        .gshift
        .insert("g5".into(), ButtonAction::Stop("spray".into()));
    set(&mut ps, "cs2", cs2);
    let r = resolve(&ps, &id("cs2"), None);
    assert_eq!(
        r.problems,
        [
            ProfileProblem::MissingMacro {
                profile: id("cs2"),
                mouse: KEY.into(),
                button: "g4".into(),
                gshift: false,
                name: "spray".into()
            },
            ProfileProblem::MissingMacro {
                profile: id("cs2"),
                mouse: KEY.into(),
                button: "g5".into(),
                gshift: true,
                name: "spray".into()
            }
        ]
    );
}

#[test]
fn gshift_inside_gshift_reported() {
    let mut ps = base();
    let mut cs2 = prof(Some("default"));
    mouse(&mut cs2)
        .buttons
        .insert("g6".into(), ButtonAction::GShift);
    mouse(&mut cs2)
        .gshift
        .insert("g6".into(), ButtonAction::GShift);
    set(&mut ps, "cs2", cs2);
    assert_eq!(
        resolve(&ps, &id("cs2"), None).problems,
        [ProfileProblem::GShiftInGShift {
            profile: id("cs2"),
            mouse: KEY.into(),
            button: "g6".into()
        }]
    );
}

#[test]
fn duplicate_loser_and_default_have_no_slot() {
    let mut ps = base();
    ps.get_mut(&ProfileId::default_id()).unwrap().onboard = Some(4);
    for (name, slot) in [("aim", 2), ("game", 2)] {
        let mut p = prof(Some("default"));
        p.onboard = Some(slot);
        set(&mut ps, name, p);
    }
    assert_eq!(resolve(&ps, &id("aim"), None).onboard, Some(2));
    assert_eq!(
        resolve(&ps, &id("game"), None).onboard,
        None,
        "aim has slot 2 first"
    );
    assert_eq!(resolve(&ps, &ProfileId::default_id(), None).onboard, None);
}

#[test]
fn slot_problems_find_duplicates_and_default() {
    let mut ps = base();
    ps.get_mut(&ProfileId::default_id()).unwrap().onboard = Some(1);
    for (name, slot) in [("a", 2), ("b", 2), ("c", 3)] {
        let mut p = prof(None);
        p.onboard = Some(slot);
        set(&mut ps, name, p);
    }
    assert_eq!(
        slot_problems(&ps),
        [
            ProfileProblem::OnboardOnDefault,
            ProfileProblem::DuplicateSlot {
                profile: id("b"),
                slot: 2
            }
        ]
    );
}

#[test]
fn sort_stages_keeps_numbers_and_moves_the_default_with_its_entry() {
    let mut dpi = Dpi {
        stages: BTreeMap::from([(1, 2900), (2, 1200), (4, 400), (5, 2900)]),
        default_stage: Some(1),
        shift: Some(400),
    };
    dpi.sort_stages();
    assert_eq!(
        dpi.stages,
        BTreeMap::from([(1, 400), (2, 1200), (4, 2900), (5, 2900)])
    );
    // The default was the first 2900; ties keep number order, so it is now stage 4.
    assert_eq!(dpi.default_stage, Some(4));
    assert_eq!(dpi.shift, Some(400));
}

#[test]
fn out_of_order_stages_are_warned_about() {
    let mut ps = base();
    assert!(
        resolve(&ps, &ProfileId::default_id(), None)
            .problems
            .is_empty()
    );
    let mut cs2 = prof(Some("default"));
    mouse(&mut cs2).dpi.stages.insert(2, 3200);
    set(&mut ps, "cs2", cs2);
    let problems = resolve(&ps, &id("cs2"), None).problems;
    let wanted = ProfileProblem::StagesNotAscending {
        profile: id("cs2"),
        mouse: KEY.into(),
    };
    assert_eq!(problems, [wanted]);
    assert!(problems[0].is_warning());
}

#[test]
fn a_standalone_profile_ends_the_chain_before_default() {
    let mut ps = base();
    let mut solo = prof(Some("default"));
    solo.standalone = true;
    set(&mut ps, "solo", solo);
    set(&mut ps, "kid", prof(Some("solo")));
    assert_eq!(chain(&ps, &id("solo")).0, [id("solo")]);
    assert_eq!(chain(&ps, &id("kid")).0, [id("kid"), id("solo")]);
    // Nothing of default's reaches it, and nothing is a problem.
    let r = resolve(&ps, &id("kid"), None);
    assert!(r.mice.get(KEY).is_none_or(|m| m.stages.is_empty()));
    assert_eq!(r.problems, []);
}
