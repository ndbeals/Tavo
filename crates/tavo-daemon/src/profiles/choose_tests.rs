use std::collections::BTreeMap;

use tavo_core::config::{ActiveReason::*, Profile, ProfileId, Settings, default_profile};

use super::*;

fn id(s: &str) -> ProfileId {
    ProfileId::new(s).unwrap()
}

fn profs(list: &[(&str, &[&str])]) -> BTreeMap<ProfileId, Profile> {
    let mut m = BTreeMap::from([(ProfileId::default_id(), default_profile())]);
    for (name, apps) in list {
        let p = Profile {
            apps: apps.iter().map(|s| s.to_string()).collect(),
            ..default_profile()
        };
        m.insert(id(name), p);
    }
    m
}

#[test]
fn linked_lists_every_match() {
    let ps = profs(&[
        ("b", &["C:\\Games\\"]),
        ("a", &["cs2.exe"]),
        ("c", &["other.exe"]),
    ]);
    assert_eq!(linked(&ps, "c:\\games\\cs2.exe"), [id("a"), id("b")]);
    assert!(linked(&ps, "d:\\none.exe").is_empty());
}

#[test]
fn exe_beats_folder_beats_name() {
    let mut ps = profs(&[
        ("a", &["cs2.exe"]),
        ("b", &["C:\\Games\\"]),
        ("c", &["C:\\Games\\cs2\\cs2.exe"]),
    ]);
    let path = "c:/games/CS2/cs2.EXE";
    assert_eq!(match_app(&ps, path), Some(id("c")));
    ps.remove(&id("c"));
    assert_eq!(match_app(&ps, path), Some(id("b")));
    ps.remove(&id("b"));
    assert_eq!(match_app(&ps, path), Some(id("a")));
}

#[test]
fn deepest_folder_wins() {
    let ps = profs(&[("a", &["C:\\Games\\"]), ("b", &["C:\\Games\\Steam\\"])]);
    assert_eq!(match_app(&ps, "C:\\Games\\Steam\\x.exe"), Some(id("b")));
}

#[test]
fn folder_needs_a_boundary() {
    let ps = profs(&[("a", &["C:\\Games\\Steam\\"])]);
    assert_eq!(match_app(&ps, "C:\\Games\\Steam2\\x.exe"), None);
}

#[test]
fn auto_switch_off_profile_never_matches() {
    let mut ps = profs(&[("a", &["cs2.exe"])]);
    ps.get_mut(&id("a")).unwrap().auto_switch = false;
    assert_eq!(match_app(&ps, "C:\\cs2.exe"), None);
}

#[test]
fn name_links_ignore_exe_suffix_on_either_side() {
    let ps = profs(&[("a", &["cs2"]), ("b", &["game.exe"])]);
    assert_eq!(match_app(&ps, "C:\\x\\CS2.exe"), Some(id("a")));
    assert_eq!(match_app(&ps, "C:\\x\\game"), Some(id("b")));
}

#[test]
fn own_apps() {
    assert!(is_own_app("C:\\bin\\TAVO.exe"));
    assert!(is_own_app("tavo-tray"));
    assert!(!is_own_app("C:\\tavo2.exe"));
}

fn sw() -> (Switcher, Settings) {
    (Switcher::default(), Settings::default())
}

#[test]
fn manual_pick_survives_terminal_and_own_apps() {
    let ps = profs(&[("cs2", &["cs2.exe"])]);
    let (mut s, st) = sw();
    s.pick(id("cs2"));
    for f in [Some("WindowsTerminal.exe"), Some("tavo.exe"), None] {
        let a = s.choose(&st, &ps, f, &[]);
        assert_eq!((a.id, a.reason), (id("cs2"), Manual));
    }
}

#[test]
fn manual_pick_ends_on_other_linked_app() {
    let ps = profs(&[("cs2", &["cs2.exe"]), ("chill", &["spotify.exe"])]);
    let (mut s, st) = sw();
    s.pick(id("cs2"));
    let a = s.choose(&st, &ps, Some("C:\\spotify.exe"), &[]);
    assert_eq!((a.id, a.reason), (id("chill"), App));
    let a = s.choose(&st, &ps, Some("notepad.exe"), &[]);
    assert_eq!((a.id, a.reason), (ProfileId::default_id(), Default));
}

#[test]
fn manual_pick_kept_when_its_own_app_focused() {
    let ps = profs(&[("cs2", &["cs2.exe"])]);
    let (mut s, st) = sw();
    s.pick(id("cs2"));
    let a = s.choose(&st, &ps, Some("cs2.exe"), &[]);
    assert_eq!((a.id, a.reason), (id("cs2"), Manual));
}

#[test]
fn deleted_pick_is_cleared() {
    let ps = profs(&[]);
    let (mut s, st) = sw();
    s.pick(id("gone"));
    assert_eq!(s.choose(&st, &ps, None, &[]).reason, Default);
}

#[test]
fn pin_beats_everything() {
    let ps = profs(&[("cs2", &["cs2.exe"]), ("chill", &[])]);
    let (mut s, mut st) = sw();
    s.pick(id("cs2"));
    st.app.pinned = Some(id("chill"));
    let a = s.choose(&st, &ps, Some("cs2.exe"), &[]);
    assert_eq!((a.id, a.reason), (id("chill"), Pinned));
    st.app.pinned = Some(id("gone"));
    assert_eq!(s.choose(&st, &ps, None, &[]).reason, Manual);
}

#[test]
fn auto_switch_setting_off() {
    let ps = profs(&[("cs2", &["cs2.exe"])]);
    let (mut s, mut st) = sw();
    st.app.auto_switch = false;
    let a = s.choose(&st, &ps, Some("cs2.exe"), &[]);
    assert_eq!((a.id, a.reason), (ProfileId::default_id(), Default));
}

#[test]
fn duplicate_links_reported() {
    let ps = profs(&[("a", &["cs2.exe"]), ("b", &["CS2.EXE"])]);
    assert_eq!(duplicate_links(&ps), vec![(id("b"), "CS2.EXE".to_string())]);
    assert_eq!(match_app(&ps, "cs2.exe"), Some(id("a")));
}

#[test]
fn manual_pick_kept_when_auto_switch_off() {
    let ps = profs(&[("cs2", &["cs2.exe"]), ("chill", &["spotify.exe"])]);
    let (mut s, mut st) = sw();
    st.app.auto_switch = false;
    s.pick(id("cs2"));
    let a = s.choose(&st, &ps, Some("spotify.exe"), &[]);
    assert_eq!((a.id, a.reason), (id("cs2"), Manual));
}

#[test]
fn duplicate_links_ignore_auto_switch_off() {
    let mut ps = profs(&[("a", &["cs2.exe"]), ("b", &["cs2.exe"])]);
    ps.get_mut(&id("b")).unwrap().auto_switch = false;
    assert!(duplicate_links(&ps).is_empty());
}

#[test]
fn exe_tie_goes_to_lowest_id() {
    let ps = profs(&[("b", &["C:\\g\\x.exe"]), ("a", &["c:/g/X.exe"])]);
    assert_eq!(match_app(&ps, "C:\\g\\x.exe"), Some(id("a")));
}

#[test]
fn pick_made_in_front_of_a_linked_app_holds_until_focus_moves() {
    let ps = profs(&[("cs2", &["cs2.exe"]), ("chill", &["spotify.exe"])]);
    let (mut s, st) = sw();
    assert_eq!(
        s.choose(&st, &ps, Some("C:\\spotify.exe"), &[]).id,
        id("chill")
    );
    s.pick(id("cs2"));
    // the same app again, and a trip through our own app back to it
    for f in [
        "C:\\spotify.exe",
        "C:\\bin\\tavo-tray.exe",
        "C:\\spotify.exe",
    ] {
        let a = s.choose(&st, &ps, Some(f), &[]);
        assert_eq!((a.id, a.reason), (id("cs2"), Manual), "{f}");
    }
}

#[test]
fn moving_away_and_back_to_a_linked_app_ends_the_pick() {
    let ps = profs(&[("cs2", &["cs2.exe"]), ("chill", &["spotify.exe"])]);
    let (mut s, st) = sw();
    s.choose(&st, &ps, Some("C:\\spotify.exe"), &[]);
    s.pick(id("cs2"));
    let a = s.choose(&st, &ps, Some("notepad.exe"), &[]);
    assert_eq!((a.id, a.reason), (id("cs2"), Manual));
    let a = s.choose(&st, &ps, Some("C:\\spotify.exe"), &[]);
    assert_eq!((a.id, a.reason), (id("chill"), App));
}

#[test]
fn own_app_in_front_keeps_the_matched_profile() {
    let ps = profs(&[("cs2", &["cs2.exe"])]);
    let (mut s, st) = sw();
    s.choose(&st, &ps, Some("C:\\cs2.exe"), &[]);
    let a = s.choose(&st, &ps, Some("C:\\bin\\tavo-gui.exe"), &[]);
    assert_eq!((a.id, a.reason), (id("cs2"), App));
}

#[test]
fn never_switch_app_keeps_the_current_profile() {
    let ps = profs(&[("cs2", &["cs2.exe"]), ("chill", &["spotify.exe"])]);
    let (mut s, mut st) = sw();
    st.daemon.never_switch_apps = vec!["spotify.exe".into()];
    s.choose(&st, &ps, Some("C:\\cs2.exe"), &[]);
    // linked to another profile, but set never to switch
    let a = s.choose(&st, &ps, Some("C:\\Spotify.exe"), &[]);
    assert_eq!((a.id, a.reason), (id("cs2"), App));
}

fn running(list: &[(&str, Option<&str>)]) -> Vec<Process> {
    let process = |&(name, path): &(&str, Option<&str>)| Process {
        name: name.into(),
        path: path.map(str::to_owned),
    };
    list.iter().map(process).collect()
}

/// Profiles by id, each with only "while running" links, besides `profs`'s "in focus" ones.
fn with_running(
    mut profiles: BTreeMap<ProfileId, Profile>,
    links: &[(&str, &str)],
) -> BTreeMap<ProfileId, Profile> {
    for (name, link) in links {
        let p = profiles.entry(id(name)).or_insert_with(default_profile);
        p.running_apps.push(link.to_string());
    }
    profiles
}

#[test]
fn in_focus_beats_running() {
    let ps = with_running(profs(&[("cs2", &["cs2.exe"])]), &[("chat", "chat.exe")]);
    let (mut s, st) = sw();
    let up = running(&[("chat.exe", Some("C:\\chat.exe"))]);
    let a = s.choose(&st, &ps, Some("C:\\cs2.exe"), &up);
    assert_eq!((a.id, a.reason), (id("cs2"), App));
    assert_eq!(s.app(), Some("C:\\cs2.exe"));
}

#[test]
fn running_link_holds_with_the_desktop_in_front() {
    let ps = with_running(profs(&[]), &[("a", "alpha.exe"), ("b", "beta.exe")]);
    let (mut s, st) = sw();
    let up = running(&[("alpha.exe", None), ("beta.exe", None)]);
    // neither was in front: the lowest id
    let a = s.choose(&st, &ps, Some("C:\\explorer.exe"), &up);
    assert_eq!((a.id, a.reason), (id("a"), App));
    assert_eq!(s.app(), Some("alpha.exe"));
    // the one most recently in front
    s.choose(&st, &ps, Some("C:\\beta.exe"), &up);
    let a = s.choose(&st, &ps, None, &up);
    assert_eq!((a.id, a.reason), (id("b"), App));
    assert_eq!(s.choose(&st, &ps, None, &[]).reason, Default);
}

#[test]
fn pin_and_pick_beat_running() {
    let ps = with_running(profs(&[("x", &[]), ("y", &[])]), &[("a", "alpha.exe")]);
    let (mut s, mut st) = sw();
    let up = running(&[("alpha.exe", Some("C:\\alpha.exe"))]);
    s.pick(id("x"));
    let a = s.choose(&st, &ps, Some("C:\\notepad.exe"), &up);
    assert_eq!((a.id, a.reason), (id("x"), Manual));
    st.app.pinned = Some(id("y"));
    assert_eq!(s.choose(&st, &ps, None, &up).reason, Pinned);
    // focusing the running-linked app ends the pick
    st.app.pinned = None;
    let a = s.choose(&st, &ps, Some("C:\\alpha.exe"), &up);
    assert_eq!((a.id, a.reason), (id("a"), App));
}

#[test]
fn unreadable_process_matches_by_name_only() {
    let up = running(&[("game.exe", None)]);
    for (link, matches) in [
        ("game.exe", true),
        ("C:\\Games\\game.exe", false),
        ("C:\\Games\\", false),
    ] {
        let ps = with_running(profs(&[]), &[("a", link)]);
        let (mut s, st) = sw();
        assert_eq!(
            s.choose(&st, &ps, None, &up).reason == App,
            matches,
            "{link}"
        );
        assert_eq!(
            !running_linked(&ps, up.clone()).is_empty(),
            matches,
            "{link}"
        );
    }
}
