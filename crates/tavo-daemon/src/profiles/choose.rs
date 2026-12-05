//! Which profile is active: pinned, picked by hand, matched to the focused app, or the default.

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
    let path = norm(path);
    let name = stem(file_name(&path));
    let mut best: Option<((u8, usize), &ProfileId)> = None;
    for (id, p) in profiles.iter().filter(|(_, p)| p.auto_switch) {
        for link in &p.apps {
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

#[derive(Debug, Default)]
pub struct Switcher {
    manual: Option<ProfileId>,
    /// The app in front at the last choice; ignored apps don't count.
    focused: Option<String>,
}

impl Switcher {
    pub fn pick(&mut self, id: ProfileId) {
        self.manual = Some(id);
    }

    /// The app the last choice went by.
    pub fn app(&self) -> Option<&str> {
        self.focused.as_deref()
    }

    pub fn choose(
        &mut self,
        settings: &Settings,
        profiles: &BTreeMap<ProfileId, Profile>,
        focused: Option<&str>,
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
        let app = matched.and_then(|f| match_app(profiles, f));
        if self
            .manual
            .as_ref()
            .is_some_and(|m| !profiles.contains_key(m))
        {
            self.manual = None;
        }
        // Moving to another linked app takes over from a pick; unlinked and ignored apps don't.
        if let (Some(m), Some(a)) = (&self.manual, &app)
            && moved
            && settings.app.auto_switch
            && a != m
        {
            self.manual = None;
        }
        if let Some(m) = &self.manual {
            return active(m.clone(), ActiveReason::Manual);
        }
        match app {
            Some(a) if settings.app.auto_switch => active(a, ActiveReason::App),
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
