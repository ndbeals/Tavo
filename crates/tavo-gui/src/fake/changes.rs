//! `Edit`: what the fake daemon does with each, and the history of them.

use tavo_core::config::{
    ButtonAction, Edit, MouseSettings, Profile, ProfileId, chain, default_profile, resolve,
};

use super::FakeDaemon;
use super::daemon::{Snapshot, refused};
use crate::protocol::{LinkWhen, MouseSetting, RequestError};

type Done = Result<String, RequestError>;

impl FakeDaemon {
    /// Runs `change`, which says what it did, as one undo step. A change that fails, or touches a
    /// file that refuses edits, leaves everything as it was.
    pub(super) fn commit(
        &mut self,
        change: impl FnOnce(&mut FakeDaemon) -> Done,
    ) -> Result<(), RequestError> {
        let mut before = (
            self.profiles.clone(),
            self.overlay.clone(),
            self.settings.clone(),
        );
        let result = change(self);
        self.overlay.retain(|_, extra| *extra != Default::default());
        match result.and_then(|label| self.writable(&before).map(|()| label)) {
            Ok(label) => {
                let unchanged = before.0 == self.profiles
                    && before.1 == self.overlay
                    && before.2 == self.settings;
                if !unchanged {
                    self.undo.push((label, before));
                    self.redo.clear();
                    self.note_history();
                }
                Ok(())
            }
            Err(error) => {
                self.swap(&mut before);
                Err(error)
            }
        }
    }

    /// Undoes or redoes one step and names it; `None` when there is none.
    pub(super) fn step(&mut self, redo: bool) -> Result<Option<String>, RequestError> {
        let from = if redo { &mut self.redo } else { &mut self.undo };
        let Some((label, mut other)) = from.pop() else {
            return Ok(None);
        };
        self.swap(&mut other);
        // `other` now holds what there was before this step.
        let result = self.writable(&other);
        if result.is_err() {
            self.swap(&mut other);
        }
        // Back where it came from if refused, else onto the other stack.
        let to = if redo == result.is_ok() {
            &mut self.undo
        } else {
            &mut self.redo
        };
        to.push((label.clone(), other));
        self.note_history();
        result.map(|()| Some(label))
    }

    fn note_history(&mut self) {
        self.history.can_undo = !self.undo.is_empty();
        self.history.can_redo = !self.redo.is_empty();
    }

    fn swap(&mut self, other: &mut Snapshot) {
        std::mem::swap(&mut self.profiles, &mut other.0);
        std::mem::swap(&mut self.overlay, &mut other.1);
        std::mem::swap(&mut self.settings, &mut other.2);
    }

    /// Refuses if a file that differs from `before` is one `config` says takes no edits.
    fn writable(&self, before: &Snapshot) -> Result<(), RequestError> {
        let ids = before.0.keys().chain(self.profiles.keys());
        let changed = ids.filter(|id| {
            before.0.get(*id) != self.profiles.get(*id)
                || before.1.get(*id) != self.overlay.get(*id)
        });
        let mut files: Vec<_> = changed.map(|id| format!(r"profiles\{id}.toml")).collect();
        if before.2 != self.settings {
            files.push("settings.toml".into());
        }
        for file in files {
            let path = format!(r"{}\{file}", self.config.config_dir);
            if (self.config.files.iter()).any(|f| f.edits_refused && f.path == path) {
                return Err(refused(format!("{file} has errors, so it isn't changed")));
            }
        }
        Ok(())
    }

    pub(super) fn edit(&mut self, edit: Edit) -> Done {
        Ok(match edit {
            Edit::Pin { profile } => {
                if let Some(id) = &profile {
                    self.known(id)?;
                }
                self.settings.app.pinned = profile;
                "Changed the pin".into()
            }
            Edit::UnlinkApp { profile, app } => {
                self.unlink(&profile, &app)?;
                format!("Unlinked an app from {profile}")
            }
            Edit::CreateProfile { id, name, parent } => {
                let name = name.unwrap_or_else(|| id.to_string());
                let label = format!("Created profile {name}");
                let profile = Profile {
                    name,
                    parent,
                    ..default_profile()
                };
                self.create(id, profile)?;
                label
            }
            Edit::SetMouse {
                profile,
                mouse,
                settings,
            } => {
                self.set_mouse(&profile, mouse, settings)?;
                format!("Changed {profile}")
            }
            Edit::SetMacro { profile, name, def } => {
                let macros = &mut self.profile_mut(&profile)?.macros;
                match def {
                    Some(def) => macros.insert(name.clone(), def),
                    None => macros.remove(&name),
                };
                format!("Changed macro {name}")
            }
            Edit::RenameMacro { profile, from, to } => {
                self.rename_macro(&profile, &from, &to)?;
                format!("Renamed macro {from} to {to}")
            }
            Edit::RenameProfile { profile, name } => {
                if name.trim().is_empty() {
                    return Err(refused("the profile needs a name".into()));
                }
                self.profile_mut(&profile)?.name = name.trim().into();
                format!("Renamed {profile}")
            }
            Edit::SetParent { profile, parent } => {
                self.known(&parent)?;
                if profile == ProfileId::default_id()
                    || chain(&self.profiles, &parent).0.contains(&profile)
                {
                    return Err(refused(format!("{profile} can't inherit from {parent}")));
                }
                let p = self.profile_mut(&profile)?;
                (p.parent, p.standalone) = (Some(parent), false);
                format!("Moved {profile}")
            }
            Edit::MakeStandalone { profile } => {
                if profile == ProfileId::default_id() {
                    return Err(refused("default has no parent to leave".into()));
                }
                let p = self.profile_mut(&profile)?;
                (p.parent, p.standalone) = (None, true);
                format!("Made {profile} standalone")
            }
            Edit::DeleteProfile { profile } => {
                self.delete(&profile)?;
                format!("Deleted {profile}")
            }
            Edit::SetAutoSwitch { profile, enabled } => {
                self.profile_mut(&profile)?.auto_switch = enabled;
                format!("Changed automatic switching of {profile}")
            }
            Edit::SetLightingLock { profile } => {
                if let Some(id) = &profile {
                    self.known(id)?;
                }
                self.settings.app.lighting_lock = profile;
                "Changed the lighting lock".into()
            }
            Edit::SetOnboardSlot { profile, slot } => {
                if profile == ProfileId::default_id() || slot.is_some_and(|s| !(2..=5).contains(&s))
                {
                    return Err(refused(format!("{profile} can't take that slot")));
                }
                self.profile_mut(&profile)?.onboard = slot;
                format!("Changed the slot of {profile}")
            }
            Edit::LinkApp { profile, app, when } => {
                self.link_new(&profile, app, when)?;
                format!("Linked an app to {profile}")
            }
            Edit::SetLinkWhen { profile, app, when } => {
                if !self.unlink(&profile, &app)? {
                    return Err(refused(format!("that app isn't linked to {profile}")));
                }
                self.link(&profile, app, when)?;
                format!("Changed a link of {profile}")
            }
            Edit::MoveMacro { name, from, to } => {
                if from != to {
                    if self.profile_mut(&to)?.macros.contains_key(&name) {
                        return Err(refused(format!("{to} already has a macro {name}")));
                    }
                    let def = self.profile_mut(&from)?.macros.remove(&name);
                    let def = def.ok_or_else(|| refused(format!("{from} has no macro {name}")))?;
                    self.profile_mut(&to)?.macros.insert(name.clone(), def);
                }
                format!("Moved macro {name}")
            }
            Edit::SetSettings { settings, .. } => {
                self.settings = *settings;
                "Changed settings".into()
            }
            Edit::CreateProfiles { profiles } => {
                let label = format!("Created {} profiles", profiles.len());
                for new in profiles {
                    let profile = Profile {
                        name: new.name,
                        parent: Some(new.parent),
                        apps: new.apps,
                        ..default_profile()
                    };
                    self.create(new.id, profile)?;
                }
                label
            }
        })
    }

    fn profile_mut(&mut self, id: &ProfileId) -> Result<&mut Profile, RequestError> {
        let profile = self.profiles.get_mut(id);
        profile.ok_or_else(|| refused(format!("no profile {id}")))
    }

    fn create(&mut self, id: ProfileId, profile: Profile) -> Result<(), RequestError> {
        if self.profiles.contains_key(&id) {
            return Err(refused(format!("profile {id} already exists")));
        }
        if let Some(parent) = &profile.parent {
            self.known(parent)?;
        }
        self.profiles.insert(id, profile);
        Ok(())
    }

    /// Its children move up to its parent.
    fn delete(&mut self, id: &ProfileId) -> Result<(), RequestError> {
        if *id == ProfileId::default_id() {
            return Err(refused("default can't be deleted".into()));
        }
        let gone = self.profiles.remove(id);
        let gone = gone.ok_or_else(|| refused(format!("no profile {id}")))?;
        let up = gone.parent.unwrap_or_else(ProfileId::default_id);
        for child in self.profiles.values_mut() {
            if child.parent.as_ref() == Some(id) && gone.standalone {
                (child.parent, child.standalone) = (None, true);
            } else if child.parent.as_ref() == Some(id) {
                child.parent = Some(up.clone());
            }
        }
        self.overlay.remove(id);
        let app = &mut self.settings.app;
        for held in [&mut app.pinned, &mut app.lighting_lock] {
            if held.as_ref() == Some(id) {
                *held = None;
            }
        }
        Ok(())
    }

    /// Takes `app` out of both of the profile's link lists; whether it was in either.
    fn unlink(&mut self, id: &ProfileId, app: &str) -> Result<bool, RequestError> {
        let profile = self.profile_mut(id)?;
        let count = profile.apps.len() + profile.running_apps.len();
        for apps in [&mut profile.apps, &mut profile.running_apps] {
            apps.retain(|a| !a.eq_ignore_ascii_case(app));
        }
        Ok(profile.apps.len() + profile.running_apps.len() != count)
    }

    /// Like the daemon, refuses only the profile's own repeat: two profiles may link one app.
    fn link_new(
        &mut self,
        id: &ProfileId,
        app: String,
        when: LinkWhen,
    ) -> Result<(), RequestError> {
        let linked = self.profiles.get(id).is_some_and(|p| {
            let mut apps = p.apps.iter().chain(&p.running_apps);
            apps.any(|a| a.eq_ignore_ascii_case(&app))
        });
        if linked {
            return Err(refused(format!("that app is already linked to {id}")));
        }
        self.link(id, app, when)
    }

    fn link(&mut self, id: &ProfileId, app: String, when: LinkWhen) -> Result<(), RequestError> {
        let profile = self.profile_mut(id)?;
        match when {
            LinkWhen::Focus => profile.apps.push(app),
            LinkWhen::Running => profile.running_apps.push(app),
        }
        Ok(())
    }

    /// The bindings that ran this definition run it by its new name.
    fn rename_macro(&mut self, id: &ProfileId, from: &str, to: &str) -> Result<(), RequestError> {
        let users: Vec<_> = (self.profiles.keys())
            .filter(|user| {
                let macros = resolve(&self.profiles, user, None).macros;
                macros.get(from).is_some_and(|m| m.from == *id)
            })
            .cloned()
            .collect();
        let macros = &mut self.profile_mut(id)?.macros;
        if from != to && macros.contains_key(to) {
            return Err(refused(format!("{id} already has a macro {to}")));
        }
        let def = macros.remove(from);
        let def = def.ok_or_else(|| refused(format!("{id} has no macro {from}")))?;
        macros.insert(to.into(), def);
        for user in users {
            for mouse in self.profile_mut(&user)?.mice.values_mut() {
                let bound = mouse.buttons.values_mut().chain(mouse.gshift.values_mut());
                for action in bound {
                    if let ButtonAction::Macro(name) | ButtonAction::Stop(name) = action
                        && name == from
                    {
                        *name = to.into();
                    }
                }
            }
        }
        Ok(())
    }

    fn set_mouse(
        &mut self,
        id: &ProfileId,
        mouse: String,
        settings: Vec<MouseSetting>,
    ) -> Result<(), RequestError> {
        let profile = self.profiles.get_mut(id);
        let profile = profile.ok_or_else(|| refused(format!("no profile {id}")))?;
        let extra = self.overlay.entry(id.clone()).or_default();
        let own = profile.mice.entry(mouse).or_default();
        let stages = settings.iter().any(|s| {
            matches!(
                s,
                MouseSetting::DpiStage { .. } | MouseSetting::DefaultStage(_)
            )
        });
        for setting in settings {
            match setting {
                MouseSetting::LightingOff(off) => extra.lighting_off = off,
                MouseSetting::Lighting { zone, lighting } => {
                    match lighting {
                        Some(lighting) => extra.lighting.insert(zone, lighting),
                        None => extra.lighting.remove(&zone),
                    };
                }
                MouseSetting::DpiStage { stage, dpi } => {
                    match dpi {
                        Some(dpi) => own.dpi.stages.insert(stage, dpi),
                        None => own.dpi.stages.remove(&stage),
                    };
                }
                MouseSetting::DefaultStage(stage) => own.dpi.default_stage = stage,
                MouseSetting::Shift(dpi) => own.dpi.shift = dpi,
                MouseSetting::ReportRate(hz) => own.report_rate = hz,
                MouseSetting::Button {
                    button,
                    gshift,
                    action,
                } => {
                    let set = if gshift {
                        &mut own.gshift
                    } else {
                        &mut own.buttons
                    };
                    let button = format!("g{button}");
                    match action {
                        Some(action) => set.insert(button, action),
                        None => set.remove(&button),
                    };
                }
            }
        }
        if stages {
            own.dpi.sort_stages();
        }
        // So that resetting the last setting leaves the profile as if it never had one.
        profile.mice.retain(|_, m| *m != MouseSettings::default());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::time::SystemTime;

    use tavo_core::config::{
        ButtonAction, DpiAction, Edit, MacroDef, ProfileId, Route, Step, model_key,
    };
    use tavo_ipc::{ConfigFileStatus, HistoryStatus, OnboardState, OnboardStatus};

    use super::super::{FakeDaemon, seed};
    use crate::model::ago;
    use crate::protocol::*;

    const SHOOTER_EXE: &str = r"D:\Games\ExampleShooter\ExampleShooter.exe";
    const ARENA: &str = r"D:\Games\Arena\";

    fn id(s: &str) -> ProfileId {
        ProfileId::new(s).unwrap()
    }

    fn mouse() -> String {
        model_key(seed::MOUSE)
    }

    fn send(daemon: &mut FakeDaemon, request: Request) -> Result<Reply, RequestError> {
        match daemon.handle(request).pop() {
            Some(Inbound::Reply { result, .. }) => result,
            other => panic!("no reply: {other:?}"),
        }
    }

    fn ok(daemon: &mut FakeDaemon, change: Edit) {
        assert_eq!(send(daemon, Request::Edit(change)), Ok(Reply::Done));
    }

    fn undo(daemon: &mut FakeDaemon) {
        let reply = send(daemon, Request::Undo);
        assert!(matches!(reply, Ok(Reply::Stepped(Some(_)))), "{reply:?}");
    }

    fn profiles(daemon: &FakeDaemon) -> Profiles {
        daemon
            .snapshot()
            .into_iter()
            .find_map(|m| match m {
                Inbound::Update(Update::Profiles(p)) => Some(*p),
                _ => None,
            })
            .expect("a profiles update")
    }

    fn detail(daemon: &FakeDaemon, profile: &str) -> ProfileDetail {
        profiles(daemon).details[&id(profile)].clone()
    }

    fn apps(daemon: &FakeDaemon, profile: &str) -> (Vec<String>, Vec<String>) {
        let all = profiles(daemon);
        let id = id(profile);
        let summary = all.list.iter().find(|s| s.id == id).unwrap();
        (summary.apps.clone(), all.details[&id].running_apps.clone())
    }

    fn set(daemon: &mut FakeDaemon, profile: &str, settings: Vec<MouseSetting>) {
        let change = Edit::SetMouse {
            profile: id(profile),
            mouse: mouse(),
            settings,
        };
        ok(daemon, change);
    }

    #[test]
    fn child_override_then_reset() {
        let mut daemon = FakeDaemon::seeded();
        let stage = |daemon: &FakeDaemon| {
            let s = detail(daemon, "shooter").reply.resolved.mice[&mouse()].stages[&1].clone();
            (s.value, s.from)
        };
        let to = |dpi| vec![MouseSetting::DpiStage { stage: 1, dpi }];
        set(&mut daemon, "shooter", to(Some(1200)));
        assert_eq!(stage(&daemon), (1200, id("shooter")));
        set(&mut daemon, "shooter", to(None));
        assert_eq!(stage(&daemon), (400, id("default")));

        // The same for a zone's lighting and "disable lighting".
        set(
            &mut daemon,
            "shooter",
            vec![
                MouseSetting::Lighting {
                    zone: "logo".into(),
                    lighting: None,
                },
                MouseSetting::LightingOff(None),
            ],
        );
        let after = detail(&daemon, "shooter");
        assert_eq!(after.lighting["logo"].from, id("default"));
        assert_eq!(after.lighting_off, None);
    }

    #[test]
    fn delete_profile_moves_children_up() {
        let mut daemon = FakeDaemon::seeded();
        ok(
            &mut daemon,
            Edit::DeleteProfile {
                profile: id("games"),
            },
        );
        let after = profiles(&daemon);
        assert!(!after.details.contains_key(&id("games")));
        for child in ["shooter", "strategy", "racing"] {
            let summary = after.list.iter().find(|s| s.id == id(child)).unwrap();
            assert_eq!(summary.parent, Some(id("default")), "{child}");
        }
        let mice = &after.details[&id("shooter")].reply.resolved.mice;
        // `default` sets none, so nothing of Games' 1000 is left.
        assert_eq!(mice[&mouse()].report_rate, None);

        let default = Edit::DeleteProfile {
            profile: id("default"),
        };
        assert!(send(&mut daemon, Request::Edit(default)).is_err());
    }

    #[test]
    fn undo_restores_a_deleted_profile() {
        let mut daemon = FakeDaemon::seeded();
        let before = profiles(&daemon);
        ok(
            &mut daemon,
            Edit::DeleteProfile {
                profile: id("shooter"),
            },
        );
        assert_ne!(profiles(&daemon), before);
        let can = |can_undo, can_redo| HistoryStatus { can_undo, can_redo };
        assert_eq!(daemon.history, can(true, false));

        let out = daemon.handle(Request::Undo);
        assert!(out.contains(&Inbound::Update(Update::History(can(false, true)))));
        assert_eq!(profiles(&daemon), before);

        let reply = send(&mut daemon, Request::Redo);
        assert!(matches!(reply, Ok(Reply::Stepped(Some(_)))));
        assert!(!profiles(&daemon).details.contains_key(&id("shooter")));
        assert_eq!(daemon.history, can(true, false));
        assert_eq!(send(&mut daemon, Request::Redo), Ok(Reply::Stepped(None)));
    }

    #[test]
    fn broken_profile_refuses_changes() {
        let mut daemon = FakeDaemon::seeded();
        daemon.config.files.push(ConfigFileStatus {
            path: r"D:\Example\tavo\config\profiles\racing.toml".into(),
            diagnostics: Vec::new(),
            edits_refused: true,
            unsaved_changes: false,
        });
        let before = profiles(&daemon);
        for change in [
            Edit::RenameProfile {
                profile: id("racing"),
                name: "Rally".into(),
            },
            // It would move racing up.
            Edit::DeleteProfile {
                profile: id("games"),
            },
        ] {
            assert!(send(&mut daemon, Request::Edit(change)).is_err());
        }
        assert_eq!(profiles(&daemon), before);
        assert_eq!(daemon.history, HistoryStatus::default());
        set(
            &mut daemon,
            "shooter",
            vec![MouseSetting::ReportRate(Some(500))],
        );

        // Nor is a step undone into a file that has broken since.
        daemon.config.files[0].path = r"D:\Example\tavo\config\profiles\shooter.toml".into();
        let changed = profiles(&daemon);
        assert!(send(&mut daemon, Request::Undo).is_err());
        assert_eq!(profiles(&daemon), changed);
        assert!(daemon.history.can_undo && !daemon.history.can_redo);
        daemon.config.files.clear();
        undo(&mut daemon);
        assert_eq!(profiles(&daemon).details, before.details);
    }

    #[test]
    fn lock_does_not_change_a_profiles_own_lighting() {
        let mut daemon = FakeDaemon::seeded();
        let own = detail(&daemon, "racing").lighting;
        let lock = Edit::SetLightingLock {
            profile: Some(id("shooter")),
        };
        ok(&mut daemon, lock);
        assert_eq!(
            profiles(&daemon).settings.app.lighting_lock,
            Some(id("shooter"))
        );
        assert_eq!(detail(&daemon, "racing").lighting, own);
        assert_eq!(own["logo"].from, id("racing"));
        assert_ne!(
            own["logo"].value,
            detail(&daemon, "shooter").lighting["logo"].value
        );
    }

    #[test]
    fn moving_a_link_is_one_undo_step() {
        let mut daemon = FakeDaemon::seeded();
        let seeded = (vec![SHOOTER_EXE.to_owned()], vec![ARENA.to_owned()]);
        assert_eq!(apps(&daemon, "shooter"), seeded);

        // Between "in focus" and "while running".
        ok(
            &mut daemon,
            Edit::SetLinkWhen {
                profile: id("shooter"),
                app: SHOOTER_EXE.into(),
                when: LinkWhen::Running,
            },
        );
        assert_eq!(
            apps(&daemon, "shooter"),
            (vec![], vec![ARENA.to_owned(), SHOOTER_EXE.to_owned()])
        );
        undo(&mut daemon);
        assert_eq!(apps(&daemon, "shooter"), seeded);

        // The profile already has it, whichever list it's in.
        for app in [SHOOTER_EXE, ARENA] {
            let again = Edit::LinkApp {
                profile: id("shooter"),
                app: app.to_uppercase(),
                when: LinkWhen::Running,
            };
            assert!(send(&mut daemon, Request::Edit(again)).is_err());
        }
        assert_eq!(apps(&daemon, "shooter"), seeded);
        assert!(!daemon.history.can_undo);

        // Another profile may link it too, as the daemon allows.
        ok(
            &mut daemon,
            Edit::LinkApp {
                profile: id("racing"),
                app: ARENA.into(),
                when: LinkWhen::Focus,
            },
        );
        assert_eq!(apps(&daemon, "shooter"), seeded);
        assert_eq!(apps(&daemon, "racing"), (vec![ARENA.to_owned()], vec![]));
        undo(&mut daemon);

        // Unlinking takes it out of either list.
        let unlink = Edit::UnlinkApp {
            profile: id("shooter"),
            app: ARENA.into(),
        };
        assert_eq!(send(&mut daemon, Request::Edit(unlink)), Ok(Reply::Done));
        assert_eq!(apps(&daemon, "shooter"), (seeded.0, vec![]));
    }

    /// The rows "What X changes" shows: what the profile sets itself. The DPI stages are one row
    /// and the default stage another; a DPI-shift button's row has the shift value.
    fn rows(daemon: &FakeDaemon, profile: &str) -> usize {
        let (id, d) = (id(profile), detail(daemon, profile));
        let mine = |from: &ProfileId| *from == id;
        let mut rows = d.lighting.values().filter(|l| mine(&l.from)).count();
        rows += usize::from(d.lighting_off.is_some_and(|l| mine(&l.from)));
        for m in d.reply.resolved.mice.values() {
            rows += usize::from(m.stages.values().any(|s| mine(&s.from)));
            rows += usize::from(m.default_stage.as_ref().is_some_and(|s| mine(&s.from)));
            rows += usize::from(m.report_rate.as_ref().is_some_and(|s| mine(&s.from)));
            let buttons = m.buttons.values().chain(m.gshift.values());
            let own: Vec<_> = buttons.filter(|b| mine(&b.from)).collect();
            rows += own.len();
            let shift = ButtonAction::Dpi(DpiAction::Shift);
            rows += usize::from(
                m.shift.as_ref().is_some_and(|s| mine(&s.from))
                    && !own.iter().any(|b| b.value == shift),
            );
        }
        rows
    }

    #[test]
    fn seed_sets_the_designs_row_counts() {
        let daemon = FakeDaemon::seeded();
        let counts = [
            "default", "desktop", "browser", "games", "shooter", "strategy", "racing",
        ]
        .map(|p| (p, rows(&daemon, p)));
        assert_eq!(
            counts,
            [
                ("default", 12),
                ("desktop", 4),
                ("browser", 2),
                ("games", 3),
                ("shooter", 6),
                ("strategy", 5),
                ("racing", 4),
            ]
        );
    }

    #[test]
    fn seed_matches_the_screens() {
        let daemon = FakeDaemon::seeded();
        let all = profiles(&daemon);
        assert!(all.list.iter().all(|s| all.details.contains_key(&s.id)));

        let shooter = &all.details[&id("shooter")];
        assert_eq!(shooter.reply.resolved.problems, []);
        let m = &shooter.reply.resolved.mice[&mouse()];
        let shift = m.shift.as_ref().unwrap();
        assert_eq!((shift.value, shift.from.as_str()), (400, "shooter"));
        assert_eq!(m.report_rate.as_ref().unwrap().from, id("games"));
        let routes = &shooter.reply.routes[&mouse()];
        for n in 1..=11 {
            let route = if n == 9 {
                Route::Software
            } else {
                Route::Native
            };
            assert_eq!(routes[&format!("g{n}")], route, "g{n}");
        }

        let logo = &shooter.lighting["logo"];
        let breathing = ZoneLighting {
            effect: Effect::Breathing,
            rgb: [0xFF, 0x6B, 0x6B],
            period_ms: 4000,
            brightness: 80,
        };
        assert_eq!((logo.value, logo.from.as_str()), (breathing, "shooter"));
        let dpi_lights = &shooter.lighting["primary"];
        assert_eq!(dpi_lights.from, id("games"));
        let cycle = dpi_lights.value;
        assert_eq!(
            (cycle.effect, cycle.period_ms, cycle.brightness),
            (Effect::Cycle, 10_000, 50)
        );
        let on = shooter.lighting_off.as_ref().unwrap();
        assert_eq!((on.value, on.from.as_str()), (false, "shooter"));

        let slot = |onboard: Option<OnboardStatus>| onboard.map(|o| (o.slot, o.state));
        assert_eq!(slot(shooter.reply.onboard), Some((2, OnboardState::Saved)));
        assert_eq!(
            ago(shooter.saved_at.unwrap(), SystemTime::now()),
            "3 days ago"
        );
        let racing = &all.details[&id("racing")];
        let out_of_date = Some((3, OnboardState::OutOfDate));
        assert_eq!(slot(racing.reply.onboard), out_of_date);
        let summary = all.list.iter().find(|s| s.id == id("racing")).unwrap();
        assert_eq!(summary.onboard, racing.reply.onboard);
        assert_eq!(
            slot(all.details[&id("default")].reply.onboard),
            Some((1, OnboardState::Saved))
        );

        // Screen 15, as R2 and R3 have it.
        let macros = &shooter.reply.resolved.macros;
        let names: Vec<_> = macros.keys().map(String::as_str).collect();
        assert_eq!(
            names,
            [
                "Craft stack",
                "Hold sprint",
                "Ping spam",
                "Reload burst",
                "Signature"
            ]
        );
        assert!(macros.values().all(|m| m.from == id("default")));
        let MacroDef::WhileHeld { steps } = &macros["Reload burst"].value else {
            panic!("repeat while held");
        };
        assert_eq!(steps.len(), 5);
        assert!(matches!(macros["Ping spam"].value, MacroDef::Toggle { .. }));
        let MacroDef::Once { steps } = &macros["Signature"].value else {
            panic!("text");
        };
        assert!(steps.iter().all(|s| matches!(s, Step::Text(_))));

        // Screen 18b.
        let settings = &all.settings;
        assert_eq!(settings.daemon.backup_keep, 20);
        assert!(settings.daemon.lights_off_on_lock);
        assert_eq!(
            settings.daemon.never_switch_apps,
            ["ExampleOverlay.exe", "ExampleLauncher.exe"]
        );
        assert_eq!(daemon.backups.len(), 3);
        assert!(daemon.backups.iter().all(|b| b.settings && b.profiles == 7));
    }

    #[test]
    fn saving_to_the_mouse_and_going_out_of_date() {
        let mut daemon = FakeDaemon::seeded();
        let state = |daemon: &FakeDaemon, p: &str| detail(daemon, p).reply.onboard.unwrap().state;
        let saved = send(&mut daemon, Request::SaveToMouse(id("racing")));
        assert!(matches!(saved, Ok(Reply::Saved(_))), "{saved:?}");
        assert_eq!(state(&daemon, "racing"), OnboardState::Saved);
        let at = detail(&daemon, "racing").saved_at.unwrap();
        assert_eq!(ago(at, SystemTime::now()), "just now");
        // A flash write isn't a step to undo.
        assert!(!daemon.history.can_undo);

        set(
            &mut daemon,
            "racing",
            vec![MouseSetting::ReportRate(Some(125))],
        );
        assert_eq!(state(&daemon, "racing"), OnboardState::OutOfDate);
        undo(&mut daemon);
        assert_eq!(state(&daemon, "racing"), OnboardState::Saved);

        // Not on the mouse: nothing to save to.
        assert!(send(&mut daemon, Request::SaveToMouse(id("games"))).is_err());
        let slot = |profile, slot| Edit::SetOnboardSlot {
            profile: id(profile),
            slot,
        };
        assert!(send(&mut daemon, Request::Edit(slot("games", Some(6)))).is_err());
        assert!(send(&mut daemon, Request::Edit(slot("default", Some(2)))).is_err());
        ok(&mut daemon, slot("games", Some(4)));
        assert_eq!(state(&daemon, "games"), OnboardState::OutOfDate);
    }

    #[test]
    fn fake_diff_lists_what_changed_since_the_save() {
        let mut daemon = FakeDaemon::seeded();
        let diff = |daemon: &FakeDaemon| detail(daemon, "racing").reply.onboard_diff;
        assert!(diff(&daemon).is_some(), "racing has a slot");
        assert_eq!(detail(&daemon, "games").reply.onboard_diff, None);

        let saved = send(&mut daemon, Request::SaveToMouse(id("racing")));
        assert!(matches!(saved, Ok(Reply::Saved(_))), "{saved:?}");
        let d = diff(&daemon).unwrap();
        assert_eq!((d.rows.len(), d.matching), (0, 40), "{d:?}");
        assert!(d.read_at.is_some());
        assert!(!d.unread_bytes_differ);

        let stage = vec![
            MouseSetting::DpiStage {
                stage: 2,
                dpi: Some(1234),
            },
            MouseSetting::Shift(Some(400)),
        ];
        set(&mut daemon, "racing", stage);
        let d = diff(&daemon).unwrap();
        let rows: Vec<_> = d.rows.iter().map(|r| (&*r.setting, &*r.profile)).collect();
        // The shift is a DPI in the profile and a stage on the mouse, as the daemon words it.
        assert_eq!(
            rows,
            [("DPI stage 2", "1234"), ("Shift DPI stage", "stage 1")],
            "{d:?}"
        );
        assert_eq!(d.matching, 38);
        undo(&mut daemon);
        assert_eq!(diff(&daemon).unwrap().rows, []);

        // A button changed under G-Shift is a row of its own.
        let paste = tavo_core::config::parse_combo("ctrl+v").unwrap();
        let shifted = vec![MouseSetting::Button {
            button: 6,
            gshift: true,
            action: Some(tavo_core::config::ButtonAction::Key(paste)),
        }];
        set(&mut daemon, "racing", shifted);
        let d = diff(&daemon).unwrap();
        let rows: Vec<_> = d.rows.iter().map(|r| &*r.setting).collect();
        assert_eq!(rows, ["G-Shift G6 button"], "{d:?}");
        undo(&mut daemon);

        // Lighting isn't stored on the mouse: the slot stays saved and matches, as the daemon's does.
        let off = vec![MouseSetting::LightingOff(Some(true))];
        set(&mut daemon, "racing", off);
        let d = diff(&daemon).unwrap();
        assert_eq!(
            detail(&daemon, "racing").reply.onboard.unwrap().state,
            OnboardState::Saved
        );
        assert_eq!(d.rows, []);
        assert!(!d.unread_bytes_differ, "{d:?}");
    }

    #[test]
    fn the_other_changes() {
        let mut daemon = FakeDaemon::seeded();
        let refused = |daemon: &mut FakeDaemon, change| {
            let before = profiles(daemon);
            assert!(send(daemon, Request::Edit(change)).is_err());
            assert_eq!(profiles(daemon), before);
        };

        // A parent loop, and a batch with one bad profile, change nothing.
        let parent = |profile, parent| Edit::SetParent {
            profile: id(profile),
            parent: id(parent),
        };
        refused(&mut daemon, parent("games", "shooter"));
        refused(&mut daemon, parent("games", "games"));
        refused(&mut daemon, parent("default", "games"));
        ok(&mut daemon, parent("browser", "default"));
        let new = |profile: &str| NewProfile {
            id: id(profile),
            name: profile.into(),
            parent: id("games"),
            apps: vec![format!(r"D:\Games\{profile}\")],
        };
        let batch = |ids: [&str; 2]| Edit::CreateProfiles {
            profiles: ids.map(new).into(),
        };
        refused(&mut daemon, batch(["puzzle", "racing"]));
        ok(&mut daemon, batch(["puzzle", "arcade"]));
        assert_eq!(apps(&daemon, "arcade").0, [r"D:\Games\arcade\"]);
        undo(&mut daemon);
        assert!(!profiles(&daemon).details.contains_key(&id("puzzle")));

        // Macros: renaming takes the bindings along, and a taken name is refused.
        let rename = |from: &str, to: &str| Edit::RenameMacro {
            profile: id("default"),
            from: from.into(),
            to: to.into(),
        };
        refused(&mut daemon, rename("Reload burst", "Signature"));
        ok(&mut daemon, rename("Reload burst", "Reload"));
        let m = detail(&daemon, "shooter").reply.resolved.mice[&mouse()].clone();
        assert_eq!(m.buttons["g9"].value, ButtonAction::Macro("Reload".into()));

        let to_games = || Edit::MoveMacro {
            name: "Reload".into(),
            from: id("default"),
            to: id("games"),
        };
        ok(&mut daemon, to_games());
        let macros = detail(&daemon, "shooter").reply.resolved.macros;
        assert_eq!(macros["Reload"].from, id("games"));
        let copy = |def| Edit::SetMacro {
            profile: id("default"),
            name: "Reload".into(),
            def,
        };
        ok(&mut daemon, copy(Some(MacroDef::Once { steps: vec![] })));
        refused(
            &mut daemon,
            Edit::MoveMacro {
                name: "Reload".into(),
                from: id("default"),
                to: id("games"),
            },
        );
        ok(&mut daemon, copy(None));

        ok(
            &mut daemon,
            Edit::SetAutoSwitch {
                profile: id("shooter"),
                enabled: false,
            },
        );
        assert_eq!(profiles(&daemon).active.id, id("default"));

        let from = profiles(&daemon).settings;
        let mut settings = from.clone();
        settings.gui.notice_on_switch = false;
        let set = Request::Edit(Edit::SetSettings {
            from: Box::new(from),
            settings: Box::new(settings.clone()),
        });
        assert_eq!(send(&mut daemon, set), Ok(Reply::Done));
        assert_eq!(profiles(&daemon).settings, settings);

        let out = daemon.handle(Request::SetAutostart(false));
        assert_eq!(out[0], Inbound::Update(Update::Autostart(Some(false))));
        let out = daemon.handle(Request::ShutdownDaemon);
        assert!(matches!(out[0], Inbound::Link(LinkStatus::Stopped { .. })));
    }
}
