//! What the fake daemon holds, and how it answers requests.

use std::collections::BTreeMap;

use tavo_core::config::{
    ActiveProfile, ActiveReason, Edit, Profile, ProfileId, default_profile, model_key,
    onboard_slot, resolve,
};
use tavo_ipc::{
    ConfigStatus, ErrorCode, HistoryStatus, OnboardState, OnboardStatus, ProfileSummary,
};

use super::seed;
use crate::protocol::{
    DeviceKind, DeviceState, DpiOnSwitch, GhubState, Inbound, LinkStatus, Profiles, Reply, Request,
    RequestError, Settings, Update,
};

/// A screen's setup changes these before the window connects.
pub struct FakeDaemon {
    pub devices: Vec<DeviceState>,
    pub ghub: GhubState,
    pub profiles: BTreeMap<ProfileId, Profile>,
    pub settings: Settings,
    pub config: ConfigStatus,
    pub history: HistoryStatus,
    pub autostart: bool,
    /// The app in front.
    pub focused: Option<String>,
    /// The profile picked by hand.
    pub manual: Option<ProfileId>,
}

impl FakeDaemon {
    pub fn seeded() -> FakeDaemon {
        FakeDaemon {
            devices: seed::devices(),
            ghub: GhubState::NotRunning,
            profiles: seed::profiles(),
            settings: Settings::default(),
            config: ConfigStatus {
                config_dir: r"D:\Example\tavo\config".into(),
                problems: Vec::new(),
                files: Vec::new(),
            },
            history: HistoryStatus::default(),
            autostart: true,
            focused: Some(seed::APP.into()),
            manual: None,
        }
    }

    /// Everything a client learns on connecting.
    pub fn snapshot(&self) -> Vec<Inbound> {
        let mut out = vec![Inbound::Link(LinkStatus::Connected)];
        out.extend(
            [
                Update::Devices(self.devices.clone()),
                Update::Ghub(self.ghub.clone()),
                self.profiles_update(),
                Update::Config(self.config.clone()),
                Update::History(self.history),
                Update::Autostart(self.autostart),
            ]
            .map(Inbound::Update),
        );
        out
    }

    /// What `request` causes, in order, ending with its reply. The reply's id is 0: the
    /// connection puts the request's there.
    pub fn handle(&mut self, request: Request) -> Vec<Inbound> {
        let before = self.active().id;
        let mut out = Vec::new();
        let result = match request {
            Request::UseProfile(id) => self.known(&id).map(|()| {
                self.manual = Some(id);
                out.push(Inbound::Update(self.profiles_update()));
                Reply::Done
            }),
            Request::Edit(edit) => self.edit(edit).map(|()| {
                out.push(Inbound::Update(self.profiles_update()));
                Reply::Done
            }),
            // No history yet.
            Request::Undo | Request::Redo => Ok(Reply::Stepped(None)),
            Request::Rescan => {
                out.push(Inbound::Update(Update::Devices(self.devices.clone())));
                Ok(Reply::Done)
            }
            Request::StartDaemon => {
                out = self.snapshot();
                Ok(Reply::Done)
            }
        };
        let now = self.active().id;
        if now != before && self.apply_dpi(&now) {
            out.push(Inbound::Update(Update::Devices(self.devices.clone())));
        }
        out.push(Inbound::Reply { id: 0, result });
        out
    }

    fn known(&self, id: &ProfileId) -> Result<(), RequestError> {
        if self.profiles.contains_key(id) {
            Ok(())
        } else {
            Err(refused(format!("no profile {id}")))
        }
    }

    fn edit(&mut self, edit: Edit) -> Result<(), RequestError> {
        match edit {
            Edit::Pin { profile } => {
                if let Some(id) = &profile {
                    self.known(id)?;
                }
                self.settings.app.pinned = profile;
            }
            Edit::LinkApp { profile, app } => {
                self.known(&profile)?;
                let apps = &mut self.profiles.get_mut(&profile).expect("known").apps;
                if !apps.contains(&app) {
                    apps.push(app);
                }
            }
            // Every list of links the profile has loses it; today that is `apps`.
            Edit::UnlinkApp { profile, app } => {
                self.known(&profile)?;
                let apps = &mut self.profiles.get_mut(&profile).expect("known").apps;
                apps.retain(|a| *a != app);
            }
            Edit::CreateProfile { id, name, parent } => {
                if self.profiles.contains_key(&id) {
                    return Err(refused(format!("profile {id} already exists")));
                }
                if let Some(parent) = &parent {
                    self.known(parent)?;
                }
                let profile = Profile {
                    name: name.unwrap_or_else(|| id.to_string()),
                    parent,
                    ..default_profile()
                };
                self.profiles.insert(id, profile);
            }
        }
        Ok(())
    }

    /// The daemon's order: the pin, the pick, the focused app's profile, `default`.
    fn active(&self) -> ActiveProfile {
        let known = |id: &&ProfileId| self.profiles.contains_key(*id);
        let pinned = self.settings.app.pinned.as_ref().filter(known);
        let app = || {
            let focused = self.focused.as_deref()?;
            let linked = |p: &Profile| {
                p.apps
                    .iter()
                    .any(|a| a.rsplit('\\').next() == Some(focused))
            };
            self.settings.app.auto_switch.then_some(())?;
            self.profiles
                .iter()
                .find(|(_, p)| p.auto_switch && linked(p))
                .map(|(id, _)| id)
        };
        let (id, reason) = if let Some(id) = pinned {
            (id.clone(), ActiveReason::Pinned)
        } else if let Some(id) = self.manual.as_ref().filter(known) {
            (id.clone(), ActiveReason::Manual)
        } else if let Some(id) = app() {
            (id.clone(), ActiveReason::App)
        } else {
            (ProfileId::default_id(), ActiveReason::Default)
        };
        ActiveProfile { id, reason }
    }

    fn profiles_update(&self) -> Update {
        let active = self.active();
        let list = self.profiles.iter().map(|(id, p)| {
            let slot = if *id == ProfileId::default_id() {
                Some(1)
            } else {
                onboard_slot(&self.profiles, id)
            };
            ProfileSummary {
                id: id.clone(),
                name: p.name.clone(),
                parent: p.parent.clone(),
                apps: p.apps.clone(),
                auto_switch: p.auto_switch,
                onboard: slot.map(|slot| OnboardStatus {
                    slot,
                    state: OnboardState::Saved,
                }),
            }
        });
        Update::Profiles(Box::new(Profiles {
            list: list.collect(),
            active_app: self
                .focused
                .clone()
                .filter(|_| active.reason == ActiveReason::App),
            active,
            settings: self.settings.clone(),
        }))
    }

    /// Jumps each mouse to `id`'s default stage, as a switch does; whether any DPI changed.
    fn apply_dpi(&mut self, id: &ProfileId) -> bool {
        if self.settings.daemon.dpi_on_switch == DpiOnSwitch::KeepStage {
            return false;
        }
        let resolved = resolve(&self.profiles, id, self.settings.app.lighting_lock.as_ref());
        let mut changed = false;
        for device in &mut self.devices {
            let settings = resolved.mice.get(&model_key(&device.info.name));
            if device.kind == DeviceKind::Mouse
                && let Some(dpi) = settings.and_then(|m| m.applied_dpi())
            {
                changed |= device.dpi.replace(dpi) != Some(dpi);
            }
        }
        changed
    }
}

fn refused(message: String) -> RequestError {
    RequestError {
        message,
        code: Some(ErrorCode::Refused.code()),
    }
}

#[cfg(test)]
mod tests {
    use std::time::SystemTime;

    use tavo_core::ChargeStatus;

    use super::*;
    use crate::model::ago;
    use crate::protocol::Presence;

    fn id(s: &str) -> ProfileId {
        ProfileId::new(s).unwrap()
    }

    /// The last profiles update in `out`.
    fn profiles(out: &[Inbound]) -> &Profiles {
        out.iter()
            .rev()
            .find_map(|m| match m {
                Inbound::Update(Update::Profiles(p)) => Some(&**p),
                _ => None,
            })
            .expect("a profiles update")
    }

    /// The mouse's DPI, if `out` updates the devices.
    fn dpi(out: &[Inbound]) -> Option<u16> {
        out.iter().find_map(|m| match m {
            Inbound::Update(Update::Devices(devices)) => devices[0].dpi,
            _ => None,
        })
    }

    fn done() -> Inbound {
        Inbound::Reply {
            id: 0,
            result: Ok(Reply::Done),
        }
    }

    #[test]
    fn fake_snapshot_has_the_design_data() {
        let out = FakeDaemon::seeded().snapshot();
        assert_eq!(out[0], Inbound::Link(LinkStatus::Connected));
        let Inbound::Update(Update::Devices(devices)) = &out[1] else {
            panic!("devices first: {:?}", out[1]);
        };
        let names: Vec<_> = devices.iter().map(|d| (&*d.info.name, d.kind)).collect();
        assert_eq!(
            names,
            [
                ("G502 LIGHTSPEED", DeviceKind::Mouse),
                ("G915 TKL", DeviceKind::Keyboard),
                ("PRO X Headset", DeviceKind::Headset),
            ]
        );
        let reading = devices[0].battery.as_ref().unwrap();
        assert_eq!(reading.battery.percent, Some(78));
        assert_eq!(reading.battery.millivolts, 4020);
        assert_eq!(reading.battery.status, ChargeStatus::NotCharging);
        assert_eq!(ago(reading.read_at, SystemTime::now()), "3 min ago");
        assert_eq!(devices[0].dpi, Some(3200));
        assert_eq!(
            devices[1].battery.as_ref().unwrap().battery.percent,
            Some(41)
        );
        let Presence::Offline { last_seen } = devices[2].presence else {
            panic!("the headset is offline");
        };
        assert_eq!(ago(last_seen, SystemTime::now()), "40 min ago");

        let p = profiles(&out);
        let tree: Vec<_> = (p.list.iter())
            .map(|s| (s.id.as_str(), s.parent.as_ref().map(ProfileId::as_str)))
            .collect();
        assert_eq!(
            tree,
            [
                ("browser", Some("desktop")),
                ("default", None),
                ("desktop", None),
                ("games", None),
                ("racing", Some("games")),
                ("shooter", Some("games")),
                ("strategy", Some("games")),
            ]
        );
        assert_eq!(p.active.id, id("shooter"));
        assert_eq!(p.active.reason, ActiveReason::App);
        assert_eq!(p.active_app.as_deref(), Some("ExampleShooter.exe"));
        assert_eq!(
            p.list[5].apps,
            [
                r"D:\Games\ExampleShooter\ExampleShooter.exe",
                r"D:\Games\Arena\"
            ]
        );
    }

    #[test]
    fn use_profile_emits_new_active() {
        let out = FakeDaemon::seeded().handle(Request::UseProfile(id("racing")));
        let active = &profiles(&out).active;
        assert_eq!(active.id, id("racing"));
        assert_eq!(active.reason, ActiveReason::Manual);
        assert_eq!(profiles(&out).active_app, None);
        assert_eq!(out.last(), Some(&done()));
    }

    #[test]
    fn switches_pins_and_links_follow_the_daemon() {
        let mut daemon = FakeDaemon::seeded();
        // Racing sets no stages, so the DPI stays; Shooter's default stage is 2.
        let out = daemon.handle(Request::UseProfile(id("racing")));
        assert_eq!(dpi(&out), None);
        let out = daemon.handle(Request::UseProfile(id("shooter")));
        assert_eq!(dpi(&out), Some(1600));

        // A pin wins over a pick.
        let pin = |profile| Request::Edit(Edit::Pin { profile });
        daemon.handle(pin(Some(id("games"))));
        let out = daemon.handle(Request::UseProfile(id("racing")));
        assert_eq!(profiles(&out).active.id, id("games"));
        assert_eq!(profiles(&out).active.reason, ActiveReason::Pinned);
        assert_eq!(profiles(&out).settings.app.pinned, Some(id("games")));
        let out = daemon.handle(pin(None));
        assert_eq!(profiles(&out).active.id, id("racing"));

        // With no pick, unlinking the focused app leaves `default`.
        let mut daemon = FakeDaemon::seeded();
        let out = daemon.handle(Request::Edit(Edit::UnlinkApp {
            profile: id("shooter"),
            app: r"D:\Games\ExampleShooter\ExampleShooter.exe".into(),
        }));
        assert_eq!(profiles(&out).active.reason, ActiveReason::Default);
        assert_eq!(profiles(&out).list[5].apps, [r"D:\Games\Arena\"]);

        // An edit that makes no sense is refused and changes nothing.
        let out = daemon.handle(Request::Edit(Edit::CreateProfile {
            id: id("games"),
            name: None,
            parent: None,
        }));
        assert!(matches!(out[..], [Inbound::Reply { result: Err(_), .. }]));
    }
}
