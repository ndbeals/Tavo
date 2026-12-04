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
    mouse(&mut fps)
        .lighting
        .insert("primary".into(), Lighting::Fixed { rgb: [1, 2, 3] });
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
    mouse(&mut cs2)
        .lighting
        .insert("logo".into(), Lighting::Fixed { rgb: [9, 9, 9] });
    mouse(&mut cs2)
        .lighting
        .insert("primary".into(), Lighting::Fixed { rgb: [1, 1, 1] });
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
