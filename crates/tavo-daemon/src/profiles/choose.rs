//! Which profile is active: pinned, picked by hand, matched to the focused app, matched to a
//! running app, or the default.

use std::collections::BTreeMap;

use tavo_core::config::{ActiveProfile, ActiveReason, Profile, ProfileId, Settings};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkKind {
    Exe,
    Folder,
    Name,
}

pub fn link_kind(link: &str) -> LinkKind {
    if link.ends_with(['\\', '/']) {
        LinkKind::Folder
    } else if link.contains(['\\', '/']) {
        LinkKind::Exe
    } else {
        LinkKind::Name
    }
}

/// Lowercase, with `/` as `\`.
pub(crate) fn norm(s: &str) -> String {
    s.to_lowercase().replace('/', "\\")
}

fn file_name(norm_path: &str) -> &str {
    norm_path.rsplit('\\').next().unwrap_or(norm_path)
}

fn stem(name: &str) -> &str {
    name.strip_suffix(".exe").unwrap_or(name)
}

/// The profile whose app link fits `path` best: Exe, then the longest Folder, then Name; equal
/// links go to the lowest id. Only profiles with `auto_switch` count.
pub fn match_app(profiles: &BTreeMap<ProfileId, Profile>, path: &str) -> Option<ProfileId> {
    best_link(profiles, path, |p| &p.apps)
}

fn best_link(
    profiles: &BTreeMap<ProfileId, Profile>,
    path: &str,
    links: fn(&Profile) -> &Vec<String>,
) -> Option<ProfileId> {
    let path = norm(path);
    let name = stem(file_name(&path));
    let mut best: Option<((u8, usize), &ProfileId)> = None;
    for (id, p) in profiles.iter().filter(|(_, p)| p.auto_switch) {
        for link in links(p) {
            let l = norm(link);
            let score = match link_kind(link) {
                LinkKind::Exe if path == l => (3, 0),
                LinkKind::Folder if path.starts_with(&l) => (2, l.len()),
                LinkKind::Name if stem(&l) == name => (1, 0),
                _ => continue,
            };
            // Strictly greater, so the lowest id keeps a tie.
            if best.is_none_or(|(s, _)| score > s) {
                best = Some((score, id));
            }
        }
    }
    best.map(|(_, id)| id.clone())
}

/// Every profile with `auto_switch` and any link fitting `path`, by id.
fn match_app_link(link: &str, path: &str) -> bool {
    let (path, l) = (norm(path), norm(link));
    match link_kind(link) {
        LinkKind::Exe => path == l,
        LinkKind::Folder => path.starts_with(&l),
        LinkKind::Name => stem(&l) == stem(file_name(&path)),
    }
}

pub fn linked(profiles: &BTreeMap<ProfileId, Profile>, path: &str) -> Vec<ProfileId> {
    profiles
        .iter()
        .filter(|(_, p)| p.auto_switch && p.apps.iter().any(|l| match_app_link(l, path)))
        .map(|(id, _)| id.clone())
        .collect()
}

/// Our own programs, which focusing must not end a manual pick.
pub fn is_own_app(path: &str) -> bool {
    let path = norm(path);
    matches!(
        stem(file_name(&path)),
        "tavod" | "tavo" | "tavo-gui" | "tavo-tray"
    )
}

/// A running process, as "while running" links see it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Process {
    /// Its file name.
    pub name: String,
    /// Its executable's full path; `None` if it can't be read, and then only name links match.
    pub path: Option<String>,
}

fn process_matches(link: &str, process: &Process) -> bool {
    match &process.path {
        Some(path) => match_app_link(link, path),
        None => link_kind(link) == LinkKind::Name && match_app_link(link, &process.name),
    }
}

/// The processes a "while running" link of a profile with `auto_switch` fits, our own left out,
/// sorted and each once.
pub fn running_linked(
    profiles: &BTreeMap<ProfileId, Profile>,
    mut processes: Vec<Process>,
) -> Vec<Process> {
    processes.retain(|process| {
        let links = (profiles.values())
            .filter(|p| p.auto_switch)
            .flat_map(|p| &p.running_apps);
        !is_own_app(&process.name) && links.into_iter().any(|l| process_matches(l, process))
    });
    processes.sort();
    processes.dedup();
    processes
}

/// The profile a running app calls for: of those with a "while running" link fitting a process, the
/// one whose app was most recently in front (`recent`, newest first), else the lowest id. With it,
/// the app behind it.
fn running_match(
    profiles: &BTreeMap<ProfileId, Profile>,
    running: &[Process],
    recent: &[String],
) -> Option<(ProfileId, String)> {
    (profiles.iter())
        .filter(|(_, p)| p.auto_switch)
        .filter_map(|(id, p)| {
            let running: Vec<(&String, &Process)> = (p.running_apps.iter())
                .flat_map(|l| running.iter().map(move |process| (l, process)))
                .filter(|(l, process)| !is_own_app(&process.name) && process_matches(l, process))
                .collect();
            let (_, first) = running.first()?;
            let front = (recent.iter().enumerate())
                .find(|(_, path)| running.iter().any(|(l, _)| match_app_link(l, path)));
            let (rank, app) = match front {
                Some((rank, path)) => (rank, path.clone()),
                None => (
                    usize::MAX,
                    first.path.as_ref().unwrap_or(&first.name).clone(),
                ),
            };
            Some((rank, id.clone(), app))
        })
        // the first of equals, so the lowest id
        .min_by_key(|(rank, ..)| *rank)
        .map(|(_, id, app)| (id, app))
}

/// How many apps that were in front are remembered.
const RECENT: usize = 64;

#[derive(Debug, Default)]
pub struct Switcher {
    manual: Option<ProfileId>,
    /// The app in front at the last choice; ignored apps don't count.
    focused: Option<String>,
    /// Apps that were in front, newest first.
    recent: Vec<String>,
    /// The app behind the last choice, when an app made it.
    behind: Option<String>,
}

impl Switcher {
    pub fn pick(&mut self, id: ProfileId) {
        self.manual = Some(id);
    }

    /// The app the last choice went by.
    pub fn app(&self) -> Option<&str> {
        self.behind.as_deref()
    }

    pub fn choose(
        &mut self,
        settings: &Settings,
        profiles: &BTreeMap<ProfileId, Profile>,
        focused: Option<&str>,
        running: &[Process],
    ) -> ActiveProfile {
        let active = |id: ProfileId, reason| ActiveProfile { id, reason };
        // Our own apps, and those set never to switch, change nothing.
        let ignored = |f: &str| {
            let never = &settings.daemon.never_switch_apps;
            is_own_app(f) || never.iter().any(|link| match_app_link(link, f))
        };
        // Only a move ends a pick: not the app that was in front when it was made, nor a trip
        // through an ignored app (a pick from the tray) back to it.
        let moved = match focused {
            Some(f) if ignored(f) => false,
            f => {
                let moved = f != self.focused.as_deref();
                self.focused = f.map(str::to_owned);
                if let Some(f) = f.filter(|_| moved) {
                    self.recent.retain(|r| r != f);
                    self.recent.insert(0, f.to_owned());
                    self.recent.truncate(RECENT);
                }
                moved
            }
        };
        if let Some(id) = settings
            .app
            .pinned
            .as_ref()
            .filter(|id| profiles.contains_key(id))
        {
            return active(id.clone(), ActiveReason::Pinned);
        }
        // An ignored app in front counts as the app that was in front before it.
        let matched = match focused {
            Some(f) if ignored(f) => self.focused.as_deref(),
            f => f,
        };
        self.behind = None;
        let app = matched.and_then(|f| match_app(profiles, f));
        if self
            .manual
            .as_ref()
            .is_some_and(|m| !profiles.contains_key(m))
        {
            self.manual = None;
        }
        // Moving to another linked app takes over from a pick; unlinked and ignored apps don't.
        let front = (app.clone()).or_else(|| best_link(profiles, matched?, |p| &p.running_apps));
        if let (Some(m), Some(a)) = (&self.manual, &front)
            && moved
            && settings.app.auto_switch
            && a != m
        {
            self.manual = None;
        }
        if let Some(m) = &self.manual {
            return active(m.clone(), ActiveReason::Manual);
        }
        let chosen = match app {
            Some(a) => matched.map(|f| (a, f.to_owned())),
            None => running_match(profiles, running, &self.recent),
        };
        match chosen {
            Some((id, app)) if settings.app.auto_switch => {
                self.behind = Some(app);
                active(id, ActiveReason::App)
            }
            _ => active(ProfileId::default_id(), ActiveReason::Default),
        }
    }
}

/// Each later profile (by id) repeating an earlier profile's link, as `match_app` compares.
pub fn duplicate_links(profiles: &BTreeMap<ProfileId, Profile>) -> Vec<(ProfileId, String)> {
    let mut seen: BTreeMap<String, &ProfileId> = BTreeMap::new();
    let mut dups = vec![];
    for (id, p) in profiles.iter().filter(|(_, p)| p.auto_switch) {
        for link in &p.apps {
            let l = norm(link);
            let key = if link_kind(link) == LinkKind::Name {
                stem(&l).to_string()
            } else {
                l
            };
            if *seen.entry(key).or_insert(id) != id {
                dups.push((id.clone(), link.clone()));
            }
        }
    }
    dups
}
