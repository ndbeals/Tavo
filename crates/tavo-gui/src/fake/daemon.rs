//! What the fake daemon holds, and how it answers requests.

use tavo_core::PRODUCT_NAME;
use std::collections::BTreeMap;
use std::time::SystemTime;

use tavo_core::config::{
    ActiveProfile, ActiveReason, ButtonAction, DpiAction, MouseButton, Profile, ProfileId,
    Resolved, ResolvedMouse, Route, Sourced, Tilt, action_text, model_key, onboard_slot, resolve,
};
use tavo_core::{DiffRow, OnboardDiff};
use tavo_ipc::{
    ConfigStatus, ErrorCode, HistoryStatus, OnboardState, OnboardStatus, ProfileReply,
    ProfileSummary, SaveReply,
};

use super::seed;
use crate::protocol::{
    Backup, DeviceKind, DeviceState, DpiOnSwitch, Game, GhubState, Inbound, LinkStatus,
    ProfileDetail, Profiles, Reply, Request, RequestError, Settings, Update, ZoneLighting,
};

/// A profile's settings core's `Profile` has no field for yet.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Extra {
    // shortcut: by zone only, as `ProfileDetail` has no mouse key; one mouse until D5.
    pub lighting: BTreeMap<String, ZoneLighting>,
    pub lighting_off: Option<bool>,
}

/// The config as one undo step keeps it.
pub(super) type Snapshot = (
    BTreeMap<ProfileId, Profile>,
    BTreeMap<ProfileId, Extra>,
    Settings,
);

/// What a profile would put on the mouse.
type Content = (
    Resolved,
    BTreeMap<String, Sourced<ZoneLighting>>,
    Option<Sourced<bool>>,
);

/// `resolved` as a slot stores it: without lighting.
fn without_lighting(resolved: &Resolved) -> Resolved {
    let mut stored = resolved.clone();
    for mouse in stored.mice.values_mut() {
        mouse.lighting.clear();
        mouse.lighting_off = None;
    }
    stored
}

/// A profile's last save to the mouse.
struct Written {
    at: Option<SystemTime>,
    content: Content,
}

/// A screen's setup changes these before the window connects.
pub struct FakeDaemon {
    /// How the window hears of the daemon on connecting.
    pub link: LinkStatus,
    pub devices: Vec<DeviceState>,
    pub ghub: GhubState,
    pub profiles: BTreeMap<ProfileId, Profile>,
    pub overlay: BTreeMap<ProfileId, Extra>,
    pub settings: Settings,
    pub config: ConfigStatus,
    /// What undo and redo can do, as reported; a screen may light them with nothing behind.
    pub history: HistoryStatus,
    pub(super) undo: Vec<(String, Snapshot)>,
    pub(super) redo: Vec<(String, Snapshot)>,
    written: BTreeMap<ProfileId, Written>,
    pub backups: Vec<Backup>,
    pub autostart: bool,
    /// What a game scan finds; `None` leaves a scan unanswered.
    pub games: Option<Vec<Game>>,
    /// The app in front.
    pub focused: Option<String>,
    /// The profile picked by hand.
    pub manual: Option<ProfileId>,
    /// Routes by button name (`g8`) that a screen forces: the fake finds only native and software.
    pub routes: BTreeMap<String, Route>,
    /// What a screen has the mouse report once testing starts: the buttons held, and when.
    pub presses: Vec<(Vec<u8>, SystemTime)>,
}

impl FakeDaemon {
    pub fn seeded() -> FakeDaemon {
        let mut daemon = FakeDaemon {
            link: LinkStatus::Connected,
            devices: seed::devices(),
            ghub: GhubState::NotRunning,
            profiles: seed::profiles(),
            overlay: seed::overlay(),
            settings: seed::settings(),
            config: ConfigStatus {
                config_dir: r"D:\Example\tavo\config".into(),
                problems: Vec::new(),
                files: Vec::new(),
            },
            history: HistoryStatus::default(),
            undo: Vec::new(),
            redo: Vec::new(),
            written: BTreeMap::new(),
            backups: seed::backups(),
            autostart: true,
            games: Some(seed::games()),
            focused: Some(seed::APP.into()),
            manual: None,
            routes: BTreeMap::new(),
            presses: Vec::new(),
        };
        // Racing has a slot and no entry here: out of date.
        daemon.save(&ProfileId::default_id(), None);
        daemon.save(&seed::id("shooter"), Some(seed::ago(3 * 24 * 60)));
        daemon
    }

    /// Everything a client learns on connecting. A window that never got through learns only why;
    /// a stopped daemon was there first.
    pub fn snapshot(&self) -> Vec<Inbound> {
        let stopped = matches!(self.link, LinkStatus::Stopped { .. });
        if self.link != LinkStatus::Connected && !stopped {
            return vec![Inbound::Link(self.link.clone())];
        }
        let mut out = vec![Inbound::Link(LinkStatus::Connected)];
        out.extend(
            [
                Update::Devices(self.devices.clone()),
                Update::Ghub(self.ghub.clone()),
                self.profiles_update(),
                Update::Config(self.config.clone()),
                Update::History(self.history),
                Update::Autostart(Some(self.autostart)),
            ]
            .map(Inbound::Update),
        );
        if stopped {
            out.push(Inbound::Link(self.link.clone()));
        }
        out
    }

    /// What `request` causes, in order, ending with its reply. The reply's id is 0: the
    /// connection puts the request's there.
    pub fn handle(&mut self, request: Request) -> Vec<Inbound> {
        let before = self.active().id;
        let held = self.bound(&before);
        let mut out = Vec::new();
        let result = match request {
            Request::UseProfile(id) => self.known(&id).map(|()| {
                self.manual = Some(id);
                out.push(Inbound::Update(self.profiles_update()));
                Reply::Done
            }),
            Request::Edit(edit) => self.commit(|d| d.edit(edit)).map(|()| {
                self.push_config(&mut out);
                Reply::Done
            }),
            Request::Undo | Request::Redo => {
                let step = self.step(request == Request::Redo);
                step.map(|label| {
                    if label.is_some() {
                        self.push_config(&mut out);
                    }
                    Reply::Stepped(label)
                })
            }
            Request::SaveToMouse(id) => self.save_to_mouse(&id).map(|reply| {
                out.push(Inbound::Update(self.profiles_update()));
                Reply::Saved(reply)
            }),
            Request::SetAutostart(on) => {
                self.autostart = on;
                out.push(Inbound::Update(Update::Autostart(Some(on))));
                Ok(Reply::Done)
            }
            Request::ShutdownDaemon => {
                out.push(Inbound::Link(LinkStatus::Stopped {
                    reason: format!("The {PRODUCT_NAME} daemon was stopped"),
                }));
                Ok(Reply::Done)
            }
            Request::Backups => Ok(Reply::Backups(self.backups.clone())),
            Request::RestoreBackup(name) => self.restore(&name).map(|()| {
                self.push_config(&mut out);
                Reply::Done
            }),
            Request::ResetBatteryHistory(id) => {
                if self.devices.iter().any(|d| d.info.id == id) {
                    Ok(Reply::Done)
                } else {
                    Err(refused("no such device".into()))
                }
            }
            Request::Diagnostics => Ok(Reply::Report(seed::REPORT.into())),
            Request::RunningApps => Ok(Reply::Apps(seed::running_apps())),
            Request::ScanGames => match &self.games {
                Some(games) => Ok(Reply::Games(
                    games.iter().map(|g| self.with_profile(g)).collect(),
                )),
                None => return out,
            },
            Request::ButtonTest { id, on } => {
                if self.devices.iter().any(|d| d.info.id == id) {
                    let presses = if on { self.presses.as_slice() } else { &[] };
                    out.extend(presses.iter().map(|(pressed, at)| {
                        Inbound::Update(Update::Buttons {
                            id: id.clone(),
                            pressed: pressed.clone(),
                            at: *at,
                        })
                    }));
                    Ok(Reply::Done)
                } else {
                    Err(refused("no such device".into()))
                }
            }
            Request::Rescan => {
                out.push(Inbound::Update(Update::Ghub(self.ghub.clone())));
                out.push(Inbound::Update(Update::Devices(self.devices.clone())));
                Ok(Reply::Done)
            }
            Request::QuitGhub => {
                self.ghub = GhubState::NotRunning;
                out.push(Inbound::Update(Update::Ghub(self.ghub.clone())));
                Ok(Reply::Done)
            }
            Request::StartDaemon => {
                self.link = LinkStatus::Connected;
                out = self.snapshot();
                Ok(Reply::Done)
            }
        };
        // A switch jumps to the default stage. So does the daemon when what it runs on the mouse
        // itself changes.
        let now = self.active().id;
        let rebound = self.bound(&now).is_some_and(|b| Some(b) != held);
        if (now != before || rebound) && self.apply_dpi(&now) {
            out.push(Inbound::Update(Update::Devices(self.devices.clone())));
        }
        out.push(Inbound::Reply { id: 0, result });
        out
    }

    /// `game` with the profile that links something in its folder.
    fn with_profile(&self, game: &Game) -> Game {
        let folder = format!(r"{}\", game.dir.display()).to_lowercase();
        let inside = |app: &String| app.to_lowercase().starts_with(&folder);
        let found = self
            .profiles
            .iter()
            .find(|(_, p)| p.apps.iter().any(inside));
        Game {
            profile: found.map(|(id, _)| id.clone()),
            ..game.clone()
        }
    }

    pub(super) fn known(&self, id: &ProfileId) -> Result<(), RequestError> {
        if self.profiles.contains_key(id) {
            Ok(())
        } else {
            Err(refused(format!("no profile {id}")))
        }
    }

    /// The fake keeps no backup contents: every backup holds the seed.
    fn restore(&mut self, name: &str) -> Result<(), RequestError> {
        if !self.backups.iter().any(|b| b.name == name) {
            return Err(refused(format!("there's no backup called {name}")));
        }
        self.commit(|d| {
            d.profiles = seed::profiles();
            d.overlay = seed::overlay();
            d.settings = seed::settings();
            Ok("Restored a backup".into())
        })
    }

    fn push_config(&self, out: &mut Vec<Inbound>) {
        out.push(Inbound::Update(self.profiles_update()));
        out.push(Inbound::Update(Update::History(self.history)));
    }

    fn save(&mut self, id: &ProfileId, at: Option<SystemTime>) {
        let content = self.content(id);
        self.written.insert(id.clone(), Written { at, content });
    }

    /// Writes no flash: it only remembers what a save would have written.
    fn save_to_mouse(&mut self, id: &ProfileId) -> Result<SaveReply, RequestError> {
        self.known(id)?;
        if self.ghub != GhubState::NotRunning {
            return Err(refused("G HUB is running".into()));
        }
        let Some(status) = self.onboard(id) else {
            return Err(refused(format!("{id} has no on-board slot")));
        };
        self.save(id, Some(SystemTime::now()));
        let sector = u16::from(status.slot);
        Ok(SaveReply {
            sectors: vec![sector],
            backups: vec![format!(r"D:\Example\tavo\backup-sector{sector}.hex")],
            warnings: Vec::new(),
        })
    }

    /// Resolved over the parent chain, without the lighting lock.
    fn content(&self, id: &ProfileId) -> Content {
        let resolved = resolve(&self.profiles, id, None);
        let (mut lighting, mut off) = (BTreeMap::new(), None);
        for from in resolved.chain.iter().rev() {
            let Some(extra) = self.overlay.get(from) else {
                continue;
            };
            for (zone, &value) in &extra.lighting {
                let from = from.clone();
                lighting.insert(zone.clone(), Sourced { value, from });
            }
            if let Some(value) = extra.lighting_off {
                let from = from.clone();
                off = Some(Sourced { value, from });
            }
        }
        (resolved, lighting, off)
    }

    fn onboard(&self, id: &ProfileId) -> Option<OnboardStatus> {
        let slot = if *id == ProfileId::default_id() {
            1
        } else {
            onboard_slot(&self.profiles, id)?
        };
        // What a slot stores: lighting isn't, so a lighting change leaves it saved.
        let held = self.written.get(id).map(|w| without_lighting(&w.content.0));
        let state = if held == Some(without_lighting(&self.content(id).0)) {
            OnboardState::Saved
        } else {
            OnboardState::OutOfDate
        };
        let saved_at = (self.written.get(id).and_then(|w| w.at))
            .and_then(|at| at.duration_since(SystemTime::UNIX_EPOCH).ok())
            .map(|at| at.as_secs());
        Some(OnboardStatus {
            slot,
            state,
            saved_at,
        })
    }

    /// What the slot holds against what a save would write now: the settings a slot stores
    /// (report rate, DPI stages, default and shift, G1-G16) that differ from the last save, each by
    /// its value; a profile never saved holds nothing. Lighting isn't stored, so a change to it only
    /// makes the state out of date.
    fn onboard_diff(&self, id: &ProfileId) -> Option<OnboardDiff> {
        let status = self.onboard(id)?;
        let (now, ..) = self.content(id);
        let held = self.written.get(id);
        // shortcut: the first mouse; the fake has one until D5
        let mouse = |r: &Resolved| r.mice.keys().next().cloned();
        let key = mouse(&now).or_else(|| held.and_then(|w| mouse(&w.content.0)))?;
        let empty = ResolvedMouse::default();
        let (new, old) = (
            now.mice.get(&key).unwrap_or(&empty),
            held.and_then(|w| w.content.0.mice.get(&key))
                .unwrap_or(&empty),
        );

        let mut rows = Vec::new();
        let mut compare = |setting: String, new: Option<String>, old: Option<String>| {
            if new != old {
                let text = |t: Option<String>| t.unwrap_or_else(|| "unset".to_owned());
                let (profile, mouse) = (text(new), text(old));
                rows.push(DiffRow {
                    setting,
                    profile,
                    mouse,
                });
            }
        };
        let hz = |m: &ResolvedMouse| m.report_rate.as_ref().map(|r| format!("{} Hz", r.value));
        compare("Report rate".into(), hz(new), hz(old));
        for stage in 1..=5 {
            let dpi = |m: &ResolvedMouse| m.stages.get(&stage).map(|d| d.value.to_string());
            compare(format!("DPI stage {stage}"), dpi(new), dpi(old));
        }
        let default =
            |m: &ResolvedMouse| (m.default_stage.as_ref()).map(|d| format!("stage {}", d.value));
        compare("Default DPI stage".into(), default(new), default(old));
        // A stage on the mouse, as the daemon words it; a DPI no stage has can't be stored.
        let shift = |m: &ResolvedMouse| {
            let dpi = m.shift.as_ref()?.value;
            let stage = m.stages.iter().find(|(_, d)| d.value == dpi);
            Some(stage.map_or_else(|| format!("{dpi} DPI"), |(n, _)| format!("stage {n}")))
        };
        compare("Shift DPI stage".into(), shift(new), shift(old));
        // The G-Shift layer is a button's own G-Shift setting, else the normal one.
        for (prefix, shifted) in [("", false), ("G-Shift ", true)] {
            for n in 1..=16 {
                let name = format!("g{n}");
                let button = |m: &ResolvedMouse| {
                    let own = shifted.then(|| m.gshift.get(&name)).flatten();
                    own.or(m.buttons.get(&name)).map(|b| action_text(&b.value))
                };
                compare(format!("{prefix}G{n} button"), button(new), button(old));
            }
        }

        let read_at = (held.and_then(|w| w.at))
            .and_then(|at| at.duration_since(SystemTime::UNIX_EPOCH).ok())
            .map(|at| at.as_secs());
        Some(OnboardDiff {
            matching: 40 - rows.len() as u32,
            unread_bytes_differ: status.state == OnboardState::OutOfDate && rows.is_empty(),
            rows,
            read_at,
            ..OnboardDiff::default()
        })
    }

    fn detail(&self, id: &ProfileId) -> ProfileDetail {
        let (resolved, lighting, lighting_off) = self.content(id);
        // Macros need the daemon; the mouse does the rest itself.
        let route = |action: &ButtonAction| match action {
            ButtonAction::Macro(_) | ButtonAction::Stop(_) => Route::Software,
            _ => Route::Native,
        };
        let forced = |(button, found): (String, Route)| {
            let route = self.routes.get(&button).copied().unwrap_or(found);
            (button, route)
        };
        let routes = resolved.mice.iter().map(|(mouse, m)| {
            let sets = [("", &m.buttons), ("gshift.", &m.gshift)];
            let buttons = sets.into_iter().flat_map(|(prefix, set)| {
                set.iter()
                    .map(move |(b, s)| (format!("{prefix}{b}"), route(&s.value)))
            });
            (mouse.clone(), buttons.map(forced).collect())
        });
        // The made-up mouse's own profile: G7 cycles DPI.
        let mouse_defaults = resolved.mice.keys().map(|mouse| {
            let g7 = ("g7".to_owned(), ButtonAction::Dpi(DpiAction::Cycle));
            (mouse.clone(), [g7].into())
        });
        // What the made-up mouse shipped with: the G502's, as its ROM profile holds them.
        let factory_defaults = resolved.mice.keys().map(|mouse| {
            let shipped = [
                ("g1", ButtonAction::Mouse(MouseButton::Left)),
                ("g2", ButtonAction::Mouse(MouseButton::Right)),
                ("g3", ButtonAction::Mouse(MouseButton::Middle)),
                ("g4", ButtonAction::Mouse(MouseButton::Back)),
                ("g5", ButtonAction::Mouse(MouseButton::Forward)),
                ("g6", ButtonAction::Dpi(DpiAction::Shift)),
                ("g7", ButtonAction::Dpi(DpiAction::Previous)),
                ("g8", ButtonAction::Dpi(DpiAction::Next)),
                ("g10", ButtonAction::Tilt(Tilt::Right)),
                ("g11", ButtonAction::Tilt(Tilt::Left)),
            ];
            (
                mouse.clone(),
                shipped.map(|(b, a)| (b.to_owned(), a)).into(),
            )
        });
        let running_apps = (self.profiles.get(id)).map(|p| p.running_apps.clone());
        ProfileDetail {
            reply: ProfileReply {
                routes: routes.collect(),
                mouse_defaults: mouse_defaults.collect(),
                factory_defaults: factory_defaults.collect(),
                onboard: self.onboard(id),
                onboard_diff: self.onboard_diff(id),
                resolved,
                // The pages read `lighting`, which the fake keeps as the window's own type.
                unlocked_lighting: BTreeMap::new(),
            },
            lighting,
            lighting_off,
            running_apps: running_apps.unwrap_or_default(),
            saved_at: self.written.get(id).and_then(|w| w.at),
        }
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
        let list = self.profiles.iter().map(|(id, p)| ProfileSummary {
            id: id.clone(),
            name: p.name.clone(),
            parent: p.parent.clone(),
            standalone: p.standalone,
            apps: p.apps.clone(),
            running_apps: p.running_apps.clone(),
            auto_switch: p.auto_switch,
            onboard: self.onboard(id),
        });
        Update::Profiles(Box::new(Profiles {
            list: list.collect(),
            active_app: self
                .focused
                .clone()
                .filter(|_| active.reason == ActiveReason::App),
            active,
            settings: self.settings.clone(),
            details: (self.profiles.keys())
                .map(|id| (id.clone(), self.detail(id)))
                .collect(),
        }))
    }

    /// What the daemon runs itself while `id` is active; `None` when the mouse runs an on-board
    /// slot, which only a save changes.
    fn bound(&self, id: &ProfileId) -> Option<Resolved> {
        let mut resolved = resolve(&self.profiles, id, None);
        // The report rate and lighting are written alone.
        for m in resolved.mice.values_mut() {
            m.report_rate = None;
            m.lighting.clear();
        }
        resolved.onboard.is_none().then_some(resolved)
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

pub(super) fn refused(message: String) -> RequestError {
    RequestError {
        message,
        code: Some(ErrorCode::Refused.code()),
    }
}

#[cfg(test)]
mod tests {
    use std::time::SystemTime;

    use tavo_core::ChargeStatus;
    use tavo_core::config::Edit;

    use super::*;
    use crate::model::ago;
    use crate::protocol::{MouseSetting, Presence};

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
            [r"D:\Games\ExampleShooter\ExampleShooter.exe"]
        );
        assert_eq!(p.details[&id("shooter")].running_apps, [r"D:\Games\Arena\"]);
    }

    /// The mouse runs an on-board slot by itself, so an edit reaches it only with a save.
    #[test]
    fn an_edit_moves_the_dpi_only_without_a_slot() {
        let stage_2 = |profile, dpi| {
            Request::Edit(Edit::SetMouse {
                profile: id(profile),
                mouse: model_key(seed::MOUSE),
                settings: vec![MouseSetting::DpiStage {
                    stage: 2,
                    dpi: Some(dpi),
                }],
            })
        };
        let mut daemon = FakeDaemon::seeded();
        // Shooter, on slot 2.
        assert_eq!(dpi(&daemon.handle(stage_2("shooter", 2000))), None);

        // Strategy has none: the daemon puts the mouse back on the default stage.
        daemon.handle(Request::UseProfile(id("strategy")));
        assert_eq!(dpi(&daemon.handle(stage_2("strategy", 1100))), Some(1100));
        assert_eq!(dpi(&daemon.handle(Request::Undo)), Some(800));
        let rate = Request::Edit(Edit::SetMouse {
            profile: id("strategy"),
            mouse: model_key(seed::MOUSE),
            settings: vec![MouseSetting::ReportRate(Some(125))],
        });
        assert_eq!(dpi(&daemon.handle(rate)), None);
    }

    #[test]
    fn backups_are_listed_and_restored_as_one_step() {
        let mut daemon = FakeDaemon::seeded();
        let out = daemon.handle(Request::Backups);
        let list = Ok(Reply::Backups(daemon.backups.clone()));
        assert_eq!(
            out,
            [Inbound::Reply {
                id: 0,
                result: list
            }]
        );

        let unknown = daemon.handle(Request::RestoreBackup("nope".into()));
        assert!(matches!(
            unknown[..],
            [Inbound::Reply { result: Err(_), .. }]
        ));

        // A restore puts the backed-up files back, and Undo takes it back.
        daemon.handle(Request::Edit(Edit::Pin {
            profile: Some(id("racing")),
        }));
        let out = daemon.handle(Request::RestoreBackup("backup-2".into()));
        assert_eq!(profiles(&out).settings.app.pinned, None);
        assert_eq!(out.last(), Some(&done()));
        let out = daemon.handle(Request::Undo);
        assert_eq!(profiles(&out).settings.app.pinned, Some(id("racing")));
    }

    #[test]
    fn battery_history_and_diagnostics_are_answered() {
        let mut daemon = FakeDaemon::seeded();
        let mouse = daemon.devices[0].info.id.clone();
        let out = daemon.handle(Request::ResetBatteryHistory(mouse));
        assert_eq!(out, [done()]);

        let out = daemon.handle(Request::Diagnostics);
        let [
            Inbound::Reply {
                result: Ok(Reply::Report(report)),
                ..
            },
        ] = &out[..]
        else {
            panic!("{out:?}");
        };
        // Made up, and no path in it.
        assert!(
            report.contains("Tavo") && !report.contains('\\'),
            "{report}"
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
        // Racing gets `default`'s stage 2; Shooter's own is 1600.
        let out = daemon.handle(Request::UseProfile(id("racing")));
        assert_eq!(dpi(&out), Some(800));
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
        assert!(profiles(&out).list[5].apps.is_empty());

        // An edit that makes no sense is refused and changes nothing.
        let out = daemon.handle(Request::Edit(Edit::CreateProfile {
            id: id("games"),
            name: None,
            parent: None,
        }));
        assert!(matches!(out[..], [Inbound::Reply { result: Err(_), .. }]));
    }
}
