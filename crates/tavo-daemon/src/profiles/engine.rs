//! The profile engine: picks the active profile when focus, the config or the mice change, and
//! writes what changed to each mouse on its own task.

use std::collections::BTreeMap;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use jsonrpsee::ConnectionId;
use jsonrpsee::core::RpcResult;
use tavo_core::config::{
    ActiveProfile, ActiveReason, ButtonAction, DpiOnSwitch, MacroDef, ProfileAction, ProfileId,
    ProfileProblem, Resolved, ResolvedMouse, Route, button_number, model_key, resolve,
    slot_problems, zone_key,
};
use tavo_core::{
    DeviceId, DeviceInfo, Lighting, LightingZone, OnboardDiff, OnboardProfile, ProfileSlot,
};
use tavo_hidpp::decode;
use tavo_ipc::transport::Peer;
use tavo_ipc::{ErrorCode, Event, OnboardState, Topic};
use tokio::sync::broadcast::{self, error::RecvError};
use tokio::sync::{Notify, mpsc, watch};
use tokio::task::JoinHandle;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;
use tracing::{info, warn};

use super::{
    Applied, Process, Switcher, Target, Write, duplicate_links, effective, fallback_action,
    host_bindings, linked, plan_writes, remap, route, running_linked, supports, zones,
};
use crate::buttons::{Bindings, ButtonEngine, DpiSink, DpiStages};
use crate::config::Config;
use crate::devices::{DeviceManager, ManagedDevice};
use crate::onboard::{HeldSlot, diff, image, onboard_slots, pointed_macro_sectors};

/// How soon a mouse whose write failed gets the active profile again.
const RETRY: Duration = Duration::from_secs(5);
/// The longest remap table: what a mouse's table is taken to be before it's read.
const REMAP_MAX: usize = 16;
/// An erased G502 sector, and the sector count taken with it: what `routes` compiles an on-board
/// profile over when no mouse of its model is connected.
const BLANK: ([u8; 255], u8) = ([0xFF; 255], 16);

/// What the engine read from a mouse's flash.
#[derive(Clone)]
struct Flash {
    id: DeviceId,
    /// The mouse's model key.
    key: String,
    directory: Vec<ProfileSlot>,
    /// Slot 1's profile: what unset buttons and DPI stages fall back to.
    slot1: OnboardProfile,
    /// Slot 1's sector as read: what a save is compiled over.
    base: Vec<u8>,
    /// The profile the mouse shipped with, from its ROM; `None` when it can't be read.
    factory: Option<OnboardProfile>,
    sector_count: u8,
}

struct Shared {
    switcher: Switcher,
    active: ActiveProfile,
    /// The file name of the app behind `active`, when an app chose it.
    app: Option<String>,
    /// The profile active before `active`, for the Previous button; runtime only.
    previous: Option<ProfileId>,
    /// What was read from each connected mouse's flash, for [`ProfileEngine::problems`].
    flash: Vec<Flash>,
    /// Each on-board profile's state on the first mouse with on-board profiles.
    onboard: BTreeMap<ProfileId, OnboardState>,
    /// What each of those slots holds against what saving would write; replaced with `onboard`.
    diffs: BTreeMap<ProfileId, OnboardDiff>,
    /// The remap table's length by model key, once read.
    remap_len: BTreeMap<String, usize>,
    /// The mice under the button tester, each with the connection that asked.
    tests: Vec<(DeviceId, ConnectionId)>,
    locked: bool,
    suspended: bool,
    /// The processes some "while running" link fits, as [`follow_running`] last saw them.
    running: Vec<Process>,
}

impl Shared {
    fn choose(&mut self, config: &Config, focused: Option<&str>) -> ActiveProfile {
        let (settings, profiles) = (&config.settings, &config.profiles);
        (self.switcher).choose(settings, profiles, focused, &self.running)
    }
}

impl Shared {
    fn set_active(&mut self, a: ActiveProfile) {
        let path = (a.reason == ActiveReason::App).then(|| self.switcher.app());
        let name = |p: &str| p.rsplit(['\\', '/']).next().unwrap_or(p).to_owned();
        self.app = path.flatten().map(name);
        if a.id != self.active.id {
            self.previous = Some(self.active.id.clone());
        }
        self.active = a;
    }
}

/// How often the processes are listed while a "while running" link could match.
// Polled on purpose: Windows' process start events need admin (`Win32_ProcessStartTrace`, ETW), and
// WMI's unprivileged `__InstanceCreationEvent` polls underneath, at more cost than this listing.
const RUNNING_POLL: Duration = Duration::from_secs(2);

/// Lists the processes every [`RUNNING_POLL`] while some profile has a "while running" link and
/// switching is on, and not at all otherwise; hands `set` the ones a link fits.
pub async fn follow_running(
    mut config: watch::Receiver<Arc<Config>>,
    list: impl Fn() -> Vec<Process> + Send + Sync + 'static,
    set: impl Fn(Vec<Process>),
) {
    let list = Arc::new(list);
    loop {
        let now = config.borrow_and_update().clone();
        let wanted = now.settings.app.auto_switch
            && (now.profiles.values()).any(|p| p.auto_switch && !p.running_apps.is_empty());
        let running = match wanted {
            true => {
                let list = list.clone();
                // a listing that panicked just finds nothing this time
                let listed = tokio::task::spawn_blocking(move || list()).await;
                running_linked(&now.profiles, listed.unwrap_or_default())
            }
            false => Vec::new(),
        };
        set(running);
        let changed = tokio::select! {
            changed = config.changed() => changed,
            () = tokio::time::sleep(RUNNING_POLL), if wanted => Ok(()),
        };
        if changed.is_err() {
            return;
        }
    }
}

/// What the lights follow, with `lights_off_on_lock`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionEvent {
    Lock,
    Unlock,
    Suspend,
    Resume,
}

pub struct ProfileEngine {
    shared: Arc<Mutex<Shared>>,
    config: watch::Receiver<Arc<Config>>,
    focus: watch::Receiver<Option<String>>,
    devices: DeviceManager,
    picked: Arc<Notify>,
    stop: CancellationToken,
    runner: Mutex<Option<JoinHandle<()>>>,
    buttons: Arc<ButtonEngine>,
    saved: mpsc::UnboundedSender<DeviceId>,
}

impl ProfileEngine {
    /// Applies the active profile now and whenever `config`, `focus` (the full path of the app in
    /// front) or the mice change. Announces each change of the active profile on `events`. A
    /// host-mode profile's software bindings go to `buttons`.
    pub fn start(
        config: watch::Receiver<Arc<Config>>,
        focus: watch::Receiver<Option<String>>,
        devices: DeviceManager,
        events: broadcast::Sender<Event>,
        buttons: Arc<ButtonEngine>,
    ) -> ProfileEngine {
        let mut switcher = Switcher::default();
        let active = {
            let c = config.borrow();
            switcher.choose(&c.settings, &c.profiles, focus.borrow().as_deref(), &[])
        };
        let shared = Arc::new(Mutex::new(Shared {
            switcher,
            active,
            app: None,
            previous: None,
            flash: Vec::new(),
            onboard: BTreeMap::new(),
            diffs: BTreeMap::new(),
            remap_len: BTreeMap::new(),
            tests: Vec::new(),
            locked: false,
            suspended: false,
            running: Vec::new(),
        }));
        let (saved, saved_rx) = mpsc::unbounded_channel();
        let picked = Arc::new(Notify::new());
        // subscribed before the snapshot in `run`, so no device is missed
        let device_events = devices.subscribe();
        let links = devices.link_changes();
        let stop = CancellationToken::new();
        let runner = Runner {
            shared: shared.clone(),
            config: config.clone(),
            focus: focus.clone(),
            devices: devices.clone(),
            events,
            picked: picked.clone(),
            mice: Vec::new(),
            announced: None,
            stop: stop.clone(),
            buttons: buttons.clone(),
            saved: saved_rx,
            dimmed: Vec::new(),
        };
        let runner = tokio::spawn(runner.run(device_events, links));
        ProfileEngine {
            shared,
            config,
            focus,
            devices,
            picked,
            stop,
            runner: Mutex::new(Some(runner)),
            buttons,
            saved,
        }
    }

    pub fn config(&self) -> Arc<Config> {
        self.config.borrow().clone()
    }

    /// A save to `id`'s flash is done: the engine reads its flash again and sends it everything again.
    pub fn saved(&self, id: &DeviceId) {
        // a stopped engine has nothing to redo
        let _ = self.saved.send(id.clone());
    }

    /// The sector of each on-board slot, slot 1's first, on the mouse the on-board status is read
    /// from; empty with none read.
    pub fn slot_sectors(&self) -> Vec<u16> {
        let s = self.shared.lock().unwrap();
        (s.flash.first())
            .map(|f| f.directory.iter().map(|slot| slot.sector).collect())
            .unwrap_or_default()
    }

    /// Each on-board profile's state; one missing from it is unknown.
    pub fn onboard_status(&self) -> BTreeMap<ProfileId, OnboardState> {
        self.shared.lock().unwrap().onboard.clone()
    }

    /// Each on-board profile's state and diff as one pass left them, under one lock.
    pub fn onboard_view(
        &self,
    ) -> (
        BTreeMap<ProfileId, OnboardState>,
        BTreeMap<ProfileId, OnboardDiff>,
    ) {
        let s = self.shared.lock().unwrap();
        (s.onboard.clone(), s.diffs.clone())
    }

    /// How each button `resolved` sets runs, by model key, then button name (G-Shift ones as
    /// `gshift.g4`). An on-board profile's buttons run on the mouse unless saving leaves them out; a
    /// host-mode profile's mouse buttons within the remap table are native (see [`route`]), the
    /// rest the daemon's.
    pub fn routes(&self, resolved: &Resolved) -> BTreeMap<String, BTreeMap<String, Route>> {
        let config = self.config();
        let (flash, remap_len) = {
            let s = self.shared.lock().unwrap();
            (s.flash.clone(), s.remap_len.clone())
        };
        let mut out = BTreeMap::new();
        for (key, m) in &resolved.mice {
            let problems = resolved.onboard.map_or_else(Vec::new, |slot| {
                let (base, count) = (flash.iter().find(|f| f.key == *key))
                    .map_or((&BLANK.0[..], BLANK.1), |f| (&f.base[..], f.sector_count));
                (image(&config, &resolved.profile, key, slot, base, count))
                    .map_or_else(|_| Vec::new(), |c| c.problems)
            });
            let len = remap_len.get(key).copied().unwrap_or(REMAP_MAX);
            let slot1 = flash.iter().find(|f| f.key == *key).map(|f| &f.slot1);
            let (normal, gshift) = effective(m, slot1);
            let mut routes = BTreeMap::new();
            for (shifted, set) in [(false, &m.buttons), (true, &m.gshift)] {
                for (button, a) in set {
                    let Some(g) = button_number(button) else {
                        continue;
                    };
                    let a = &a.value;
                    let r = match resolved.onboard {
                        Some(_) if left_out(&problems, key, g, a) => Route::NotOnboard,
                        Some(_) => Route::Native,
                        // a G-Shift action is native only as the native normal action it repeats
                        None if shifted && normal.get(&g) != Some(a) => Route::Software,
                        None => route(g, a, gshift.get(&g), len),
                    };
                    let name = if shifted {
                        format!("gshift.{button}")
                    } else {
                        button.clone()
                    };
                    routes.insert(name, r);
                }
            }
            out.insert(key.clone(), routes);
        }
        out
    }

    /// What each button does with no profile setting it, by model key, then button name: slot 1's
    /// binding, as the daemon runs it. A firmware macro isn't shown (the daemon can't run it).
    pub fn mouse_defaults(&self) -> BTreeMap<String, BTreeMap<String, ButtonAction>> {
        let flash = self.shared.lock().unwrap().flash.clone();
        let buttons = |f: &Flash| {
            (f.slot1.buttons.iter())
                .map(|b| (format!("g{}", b.button), fallback_action(&b.binding)))
                .filter_map(|(name, (action, is_macro))| (!is_macro).then_some((name, action)))
                .collect()
        };
        flash.iter().map(|f| (f.key.clone(), buttons(f))).collect()
    }

    /// What each button did as the mouse left the factory, by model key, then button name: its ROM
    /// profile's bindings. A button whose factory action the daemon has no name for (the G502's
    /// battery indicator) is left out.
    pub fn factory_defaults(&self) -> BTreeMap<String, BTreeMap<String, ButtonAction>> {
        let flash = self.shared.lock().unwrap().flash.clone();
        let buttons = |f: &Flash| {
            let factory = f.factory.iter().flat_map(|p| p.buttons.iter());
            (factory.map(|b| (format!("g{}", b.button), fallback_action(&b.binding).0)))
                .filter(|(_, action)| *action != ButtonAction::Off)
                .collect()
        };
        flash.iter().map(|f| (f.key.clone(), buttons(f))).collect()
    }

    /// Stops writing to the mice: returns once the write in flight, if any, is done and no other
    /// will start, and the button engine has let go of every key. The active profile is still
    /// chosen and shown, just not applied.
    pub async fn stop(&self) {
        self.stop.cancel();
        // First, so a write stuck on a wedged mouse can't keep keys held.
        self.buttons.stop().await;
        let runner = self.runner.lock().unwrap().take();
        if let Some(runner) = runner {
            let _ = runner.await;
        }
    }

    /// A manual pick. It holds until focus moves to an app linked to another profile.
    pub fn pick(&self, id: ProfileId) -> Result<ActiveProfile, String> {
        let config = self.config.borrow().clone();
        if !config.profiles.contains_key(&id) {
            return Err(format!("no profile {id}"));
        }
        let focus = self.focus.borrow().clone();
        let active = {
            let mut s = self.shared.lock().unwrap();
            s.switcher.pick(id);
            let chosen = s.choose(&config, focus.as_deref());
            s.set_active(chosen);
            s.active.clone()
        };
        self.picked.notify_one();
        Ok(active)
    }

    /// The running processes "while running" links go by.
    pub fn set_running(&self, running: Vec<Process>) {
        let mut s = self.shared.lock().unwrap();
        if s.running != running {
            s.running = running;
            drop(s);
            self.picked.notify_one();
        }
    }

    /// The session was locked or unlocked, or the computer is suspending or has resumed.
    pub fn session(&self, event: SessionEvent) {
        let mut s = self.shared.lock().unwrap();
        match event {
            SessionEvent::Lock => s.locked = true,
            SessionEvent::Unlock => s.locked = false,
            SessionEvent::Suspend => s.suspended = true,
            SessionEvent::Resume => s.suspended = false,
        }
        drop(s);
        self.picked.notify_one();
    }

    /// The button tester on `id`: while on, only left click reaches apps and no binding or macro
    /// runs, with button reports still coming. `on` is the asking connection: its closing, the
    /// mouse's link dropping or the daemon stopping ends it too. All of it is RAM.
    pub fn button_test(&self, id: &DeviceId, on: Option<Peer>) -> Result<(), String> {
        let mut s = self.shared.lock().unwrap();
        if on.is_some() {
            let config = self.config.borrow().clone();
            let lock = config.settings.app.lighting_lock.as_ref();
            // leaving and re-entering the slot would take 0x8100 calls, one of which may persist
            if resolve(&config.profiles, &s.active.id, lock)
                .onboard
                .is_some()
            {
                return Err(
                    "This profile runs from the mouse's own memory. Switch to another \
                            profile, then open this page again."
                        .into(),
                );
            }
        }
        s.tests.retain(|(tested, _)| tested != id);
        if let Some(peer) = on {
            s.tests.push((id.clone(), peer.id));
            let (shared, picked, id) = (self.shared.clone(), self.picked.clone(), id.clone());
            tokio::spawn(async move {
                peer.closed.cancelled().await;
                let mut s = shared.lock().unwrap();
                let held = s.tests.len();
                s.tests.retain(|t| *t != (id.clone(), peer.id));
                if s.tests.len() != held {
                    picked.notify_one();
                }
            });
        }
        drop(s);
        self.picked.notify_one();
        Ok(())
    }

    /// A profile button: each is a manual pick.
    pub fn profile_action(&self, a: ProfileAction) {
        let config = self.config.borrow().clone();
        let (current, previous) = {
            let s = self.shared.lock().unwrap();
            (s.active.id.clone(), s.previous.clone())
        };
        let target = match a {
            ProfileAction::Select(id) => Some(id),
            ProfileAction::Previous => previous,
            ProfileAction::Cycle => {
                let focus = self.focus.borrow().clone();
                let mut ring = focus.map_or_else(Vec::new, |f| linked(&config.profiles, &f));
                let default = ProfileId::default_id();
                ring.retain(|i| *i != default);
                ring.push(default);
                let next = ring.iter().position(|i| *i == current).map_or(0, |i| i + 1);
                Some(ring[next % ring.len()].clone())
            }
        };
        if let Some(Err(e)) = target.map(|id| self.pick(id)) {
            warn!(error = %e, "profile button");
        }
    }

    pub fn active(&self) -> ActiveProfile {
        self.shared.lock().unwrap().active.clone()
    }

    /// The file name of the app behind the active profile.
    pub fn active_app(&self) -> Option<String> {
        self.shared.lock().unwrap().app.clone()
    }

    /// Broken references and duplicate links in the config, and, as warnings, settings a
    /// connected mouse can't do and buttons left to a firmware macro. Every profile is checked, not
    /// only the active one.
    pub fn problems(&self) -> Vec<ProfileProblem> {
        let config = self.config.borrow().clone();
        let flash = self.shared.lock().unwrap().flash.clone();
        let slots = onboard_slots(&config);
        let (profiles, settings) = (&config.profiles, &config.settings);
        let mice: Vec<DeviceInfo> = (self.devices.snapshot(&[Topic::Devices]).into_iter())
            .filter_map(|e| match e {
                Event::DeviceAdded { device } => Some(device),
                _ => None,
            })
            .collect();
        let mut out = Vec::new();
        let ids = std::iter::once(ProfileId::default_id()).chain(profiles.keys().cloned());
        for id in ids {
            let resolved = resolve(profiles, &id, settings.app.lighting_lock.as_ref());
            let unsupported = mice.iter().flat_map(|m| unsupported(&resolved, m));
            let firmware = firmware_macros(&resolved, &flash);
            // what saving it to its slot would leave out, on each mouse
            let compiled = (slots.get(&id).into_iter())
                .flat_map(|&slot| flash.iter().map(move |f| (slot, f)))
                .filter_map(|(slot, f)| {
                    image(&config, &id, &f.key, slot, &f.base, f.sector_count).ok()
                })
                .flat_map(|c| c.problems);
            for p in (resolved.problems.iter().cloned())
                .chain(unsupported)
                .chain(firmware)
                .chain(compiled)
            {
                if !out.contains(&p) {
                    out.push(p);
                }
            }
        }
        out.extend(slot_problems(profiles));
        out.extend(
            (duplicate_links(profiles).into_iter())
                .map(|(profile, app)| ProfileProblem::DuplicateLink { profile, app }),
        );
        let missing = |id: &Option<ProfileId>| id.clone().filter(|id| !profiles.contains_key(id));
        if let Some(profile) = missing(&settings.app.pinned) {
            out.push(ProfileProblem::MissingPinned { profile });
        }
        if let Some(profile) = missing(&settings.app.lighting_lock) {
            out.push(ProfileProblem::MissingLightingLock { profile });
        }
        out
    }
}

/// The resolved settings `mouse` can't do: zones it lacks, DPIs (stages and shift) it can't take.
fn unsupported(resolved: &Resolved, mouse: &DeviceInfo) -> Vec<ProfileProblem> {
    let key = model_key(&mouse.name);
    let Some(m) = resolved.mice.get(&key) else {
        return Vec::new();
    };
    let caps = &mouse.capabilities;
    let mut out = Vec::new();
    for (zone, l) in &m.lighting {
        match caps
            .lighting
            .iter()
            .find(|z| zone_key(&z.location) == *zone)
        {
            None => out.push(ProfileProblem::UnsupportedZone {
                profile: l.from.clone(),
                mouse: key.clone(),
                zone: zone.clone(),
            }),
            Some(found) if !supports(found, &l.value) => {
                out.push(ProfileProblem::UnsupportedEffect {
                    profile: l.from.clone(),
                    mouse: key.clone(),
                    zone: zone.clone(),
                    effect: l.value.effect(),
                });
            }
            Some(_) => {}
        }
    }
    for dpi in m.stages.values().chain(&m.shift) {
        if !caps
            .dpi
            .as_ref()
            .is_some_and(|c| c.values.contains(&dpi.value))
        {
            out.push(ProfileProblem::UnsupportedDpi {
                profile: dpi.from.clone(),
                mouse: key.clone(),
                dpi: dpi.value,
            });
        }
    }
    out
}

/// Whether saving leaves out button G`g` of mouse `key`, bound to `a`, by `problems`.
fn left_out(problems: &[ProfileProblem], key: &str, g: u8, a: &ButtonAction) -> bool {
    problems.iter().any(|p| match p {
        ProfileProblem::NotOnboard { mouse, button, .. } => {
            mouse == key && button_number(button) == Some(g)
        }
        ProfileProblem::ToggleWithoutStop { name, .. } => *a == ButtonAction::Macro(name.clone()),
        _ => false,
    })
}

/// In a host-mode profile, the buttons it leaves unset whose slot-1 binding is a firmware macro:
/// they do nothing, since the daemon doesn't run firmware macros.
fn firmware_macros(resolved: &Resolved, flash: &[Flash]) -> Vec<ProfileProblem> {
    if resolved.onboard.is_some() {
        return Vec::new();
    }
    let mut out = Vec::new();
    for Flash {
        key,
        slot1: profile,
        ..
    } in flash
    {
        let set = |g| {
            (resolved.mice.get(key))
                .is_some_and(|m| m.buttons.keys().any(|k| button_number(k) == Some(g)))
        };
        for b in &profile.buttons {
            if fallback_action(&b.binding).1 && !set(b.button) {
                out.push(ProfileProblem::FirmwareMacroButton {
                    mouse: key.clone(),
                    button: format!("g{}", b.button),
                });
            }
        }
    }
    out
}

/// A connected mouse, as the engine sees it.
struct Mouse {
    info: DeviceInfo,
    /// What was read from its flash; `None` when it has no on-board profiles or couldn't be read.
    flash: Option<Flash>,
    /// Sectors read for the on-board status, by number, slot 1's included, each with the unix
    /// second it was read; emptied by a save.
    sectors: BTreeMap<u16, (Vec<u8>, u64)>,
    /// The remap table's length, once read.
    remap_len: Option<usize>,
    applied: Applied,
    /// The profile and bindings the button engine last got; `None` when it runs nothing for it.
    bound: Option<(ProfileId, Bindings)>,
    /// A write failed as if it were asleep: the active profile goes again after [`RETRY`].
    retry: bool,
    /// Its radio link is down: failures then are expected, and not counted.
    asleep: bool,
    /// Passes in a row that ended in a write to try again.
    failures: u32,
    /// What it has refused that clients were told about, until it takes it.
    told: Vec<&'static str>,
}

/// The engine's task.
struct Runner {
    shared: Arc<Mutex<Shared>>,
    config: watch::Receiver<Arc<Config>>,
    focus: watch::Receiver<Option<String>>,
    devices: DeviceManager,
    events: broadcast::Sender<Event>,
    picked: Arc<Notify>,
    mice: Vec<Mouse>,
    /// The active profile last announced.
    announced: Option<(ActiveProfile, Option<String>)>,
    stop: CancellationToken,
    buttons: Arc<ButtonEngine>,
    saved: mpsc::UnboundedReceiver<DeviceId>,
    /// The zones turned off for a lock or sleep, by mouse, with what each showed. Kept apart from
    /// `mice`, so a receiver that re-enumerates on resume still gets its lights back.
    dimmed: Vec<(DeviceId, BTreeMap<u8, Lighting>)>,
}

impl Runner {
    async fn run(
        mut self,
        device_events: broadcast::Receiver<Event>,
        links: broadcast::Receiver<(DeviceId, bool)>,
    ) {
        self.follow(device_events, links).await;
        // stopping while locked: the lights must not stay off
        for (id, zones) in std::mem::take(&mut self.dimmed) {
            for (zone, lighting) in zones {
                let send = |d: Arc<ManagedDevice>| async move {
                    d.device.set_lighting(zone, lighting).await
                };
                if let Err(e) = self.devices.call(&id, send).await {
                    warn!(id = %id.0, error = %e.message(), "could not turn the lights back on");
                }
            }
        }
    }

    /// Applies, then waits for the next change, until stopped.
    async fn follow(
        &mut self,
        mut device_events: broadcast::Receiver<Event>,
        mut links: broadcast::Receiver<(DeviceId, bool)>,
    ) {
        // Waiting and reading may be cut off by `stop`; a write never is: `apply` checks before each.
        let stop = self.stop.clone();
        tokio::select! {
            biased;
            () = stop.cancelled() => return,
            () = self.add_known_mice() => {}
        }
        loop {
            self.apply().await;
            tokio::select! {
                biased;
                () = stop.cancelled() => return,
                () = self.refresh_onboard() => {}
            }
            let retry_at = Instant::now() + RETRY;
            loop {
                // checked each time round, so a mouse removed meanwhile stops asking
                let retry = self.mice.iter().any(|m| m.retry).then_some(retry_at);
                tokio::select! {
                    biased;
                    () = stop.cancelled() => return,
                    changed = self.changed(&mut device_events, &mut links, retry) => if changed { break },
                }
            }
        }
    }

    /// Waits for the next event; true when it can change what to write. Watch channels keep only
    /// the latest value, so a burst of changes makes one pass; focus changes wait for focus to
    /// settle for [`FOCUS_SETTLE`]. `retry`, if any, ends the wait too, but never cuts off a handler
    /// already running (a mouse half added), since only the waiting races it.
    async fn changed(
        &mut self,
        device_events: &mut broadcast::Receiver<Event>,
        links: &mut broadcast::Receiver<(DeviceId, bool)>,
        retry: Option<Instant>,
    ) -> bool {
        tokio::select! {
            () = tokio::time::sleep_until(retry.unwrap_or_else(Instant::now)), if retry.is_some() => true,
            Ok(()) = self.config.changed() => true,
            // alt-tab passes through several apps: wait for focus to stay put
            Ok(()) = self.focus.changed() => {
                let delay = self.config.borrow().settings.daemon.switch_delay_ms;
                let delay = Duration::from_millis(delay.into());
                while let Ok(Ok(())) = tokio::time::timeout(delay, self.focus.changed()).await {}
                true
            }
            () = self.picked.notified() => true,
            Some(id) = self.saved.recv() => {
                self.reread(&id).await;
                true
            }
            // a lagged or closed channel just waits for the next event
            Ok((id, up)) = links.recv() => self.link(&id, up).await,
            event = device_events.recv() => match event {
                Ok(event) => self.device_event(event).await,
                Err(RecvError::Lagged(_)) => {
                    for id in self.mice.iter().map(|m| m.info.id.clone()).collect::<Vec<_>>() {
                        self.forget(&id);
                    }
                    self.add_known_mice().await;
                    true
                }
                Err(RecvError::Closed) => unreachable!("the engine's DeviceManager holds the sender"),
            },
        }
    }

    async fn add_known_mice(&mut self) {
        for event in self.devices.snapshot(&[Topic::Devices]) {
            self.device_event(event).await;
        }
    }

    /// Follows the mice; true when the event calls for a pass.
    async fn device_event(&mut self, event: Event) -> bool {
        match event {
            // also in the snapshot taken at start
            Event::DeviceAdded { device } if self.mice.iter().any(|m| m.info == device) => false,
            Event::DeviceAdded { device } => {
                self.forget(&device.id);
                let flash = read_flash(&self.devices, &device).await;
                self.shared.lock().unwrap().flash.extend(flash.clone());
                if flash.is_some() {
                    // a window asks for the profiles again: what unset buttons fall back to is known now
                    let _ = self.events.send(Event::ConfigChanged);
                }
                self.mice.push(Mouse {
                    info: device,
                    sectors: slot1_sector(&flash),
                    flash,
                    remap_len: None,
                    applied: Applied::default(),
                    bound: None,
                    retry: false,
                    asleep: false,
                    failures: 0,
                    told: Vec::new(),
                });
                true
            }
            Event::DeviceRemoved { id } => {
                self.forget(&id);
                false
            }
            Event::GhubRunning { running: true, .. } => {
                // its devices were let go of: nothing of theirs may stay held down
                for mouse in &mut self.mice {
                    if mouse.bound.take().is_some() {
                        self.buttons.set_bindings(mouse.info.id.clone(), None);
                    }
                }
                false
            }
            Event::GhubRunning { running: false, .. } => true,
            _ => false,
        }
    }

    /// Drops a mouse, and with it its slot 1 and everything the button engine holds for it.
    fn forget(&mut self, id: &DeviceId) {
        self.mice.retain(|m| m.info.id != *id);
        {
            let mut s = self.shared.lock().unwrap();
            s.flash.retain(|f| f.id != *id);
            s.tests.retain(|(tested, _)| tested != id);
        }
        self.buttons.set_bindings(id.clone(), None);
    }

    /// A mouse's link went down: nothing of it may stay held down. Back up: it may have been power
    /// cycled, losing host mode, the remap table, the spy and the DPI, so it gets everything again
    /// as on a fresh add. True when that calls for a pass.
    async fn link(&mut self, id: &DeviceId, up: bool) -> bool {
        if let Some(mouse) = self.mice.iter_mut().find(|m| m.info.id == *id) {
            (mouse.asleep, mouse.failures) = (!up, 0);
        }
        if up {
            self.reread(id).await;
            return true;
        }
        self.shared.lock().unwrap().tests.retain(|t| t.0 != *id);
        if let Some(mouse) = self.mice.iter_mut().find(|m| m.info.id == *id)
            && mouse.bound.take().is_some()
        {
            self.buttons.set_bindings(id.clone(), None);
        }
        false
    }

    /// After a save to mouse `id`: its flash is read again, and it gets everything again.
    async fn reread(&mut self, id: &DeviceId) {
        let Some(mouse) = self.mice.iter_mut().find(|m| m.info.id == *id) else {
            return;
        };
        let flash = read_flash(&self.devices, &mouse.info).await;
        let mut s = self.shared.lock().unwrap();
        s.flash.retain(|f| f.id != *id);
        s.flash.extend(flash.clone());
        mouse.sectors = slot1_sector(&flash);
        let read = flash.is_some();
        mouse.flash = flash;
        mouse.applied = Applied::default();
        drop(s);
        if read {
            let _ = self.events.send(Event::ConfigChanged);
        }
        // the next pass binds it again, which puts the button engine back on the default DPI stage
        if mouse.bound.take().is_some() {
            self.buttons.set_bindings(id.clone(), None);
        }
    }

    /// Each on-board profile's state on the first mouse with on-board profiles: whether its slot
    /// holds what saving the profile would write now. A sector is read once, until a save.
    async fn refresh_onboard(&mut self) {
        let config = self.config.borrow().clone();
        let mut status = BTreeMap::new();
        let mut diffs = BTreeMap::new();
        // shortcut: the first mouse with on-board profiles; key by device if anyone has two
        if let Some(mouse) = self.mice.iter_mut().find(|m| m.flash.is_some()) {
            let flash = mouse.flash.clone().expect("found by it");
            for (id, slot) in onboard_slots(&config) {
                let slot_sector = flash.directory.get(usize::from(slot) - 1).map(|s| s.sector);
                let compiled = image(
                    &config,
                    &id,
                    &flash.key,
                    slot,
                    &flash.base,
                    flash.sector_count,
                );
                let (Some(sector), Ok(c)) = (slot_sector, compiled.clone()) else {
                    let why = match compiled {
                        Err(e) => e,
                        Ok(_) => format!("the mouse has no sector for slot {slot}"),
                    };
                    let cannot = OnboardDiff {
                        cannot_compare: Some(why),
                        ..OnboardDiff::default()
                    };
                    diffs.insert(id.clone(), cannot);
                    status.insert(id, OnboardState::Unknown);
                    continue;
                };
                let mut want = c.image.macros.clone();
                want.push((sector, c.image.profile.clone()));
                let mut state = OnboardState::Saved;
                for (sector, data) in want {
                    match held(&self.devices, mouse, sector).await {
                        None => state = OnboardState::Unknown,
                        Some(held) if held != data => state = OnboardState::OutOfDate,
                        Some(_) => continue,
                    }
                    break;
                }
                let (held, read_at) =
                    held_slot(&self.devices, mouse, sector, slot, flash.sector_count).await;
                let mut d = diff(&held, &c, slot, flash.sector_count);
                if state == OnboardState::Unknown && d.cannot_compare.is_none() {
                    // The byte test couldn't finish, so a list of rows would claim too much.
                    d.rows.clear();
                    d.cannot_compare = Some("a sector on the mouse couldn't be read".to_owned());
                }
                d.unread_bytes_differ = state == OnboardState::OutOfDate
                    && d.rows.is_empty()
                    && d.cannot_compare.is_none();
                d.read_at = read_at;
                diffs.insert(id.clone(), d);
                status.insert(id, state);
            }
        }
        let changed = {
            let mut s = self.shared.lock().unwrap();
            let changed = s.onboard != status || s.diffs != diffs;
            s.onboard = status;
            s.diffs = diffs;
            changed
        };
        // A window fetches the profile on `ConfigChanged`, ahead of this pass: tell it to fetch again,
        // or it keeps the old diff (and a "matches" that no longer holds).
        if changed {
            let _ = self.events.send(Event::ConfigChanged);
        }
    }

    /// Chooses the active profile and writes what changed to each mouse.
    async fn apply(&mut self) {
        let config = self.config.borrow_and_update().clone();
        let focus = self.focus.borrow_and_update().clone();
        let (active, app) = {
            let mut s = self.shared.lock().unwrap();
            let chosen = s.choose(&config, focus.as_deref());
            s.set_active(chosen);
            (s.active.clone(), s.app.clone())
        };
        let became = self.announced.as_ref().map(|a| &a.0.id) != Some(&active.id);
        let now = (active.clone(), app.clone());
        if self.announced.as_ref() != Some(&now) {
            info!(profile = %active.id, reason = ?active.reason, "active profile");
            let _ = self.events.send(Event::ActiveProfile {
                active: active.clone(),
                app,
            });
            self.announced = Some(now);
        }
        let resolved = resolve(
            &config.profiles,
            &active.id,
            config.settings.app.lighting_lock.as_ref(),
        );
        let out_of_date = || self.shared.lock().unwrap().onboard.get(&active.id).copied();
        if became && resolved.onboard.is_some() && out_of_date() == Some(OnboardState::OutOfDate) {
            warn!(profile = %active.id, "the mouse holds an older save of this on-board profile, which it runs; `tavo profile save` updates it");
        }
        let macros: BTreeMap<String, MacroDef> = (resolved.macros.iter())
            .map(|(name, m)| (name.clone(), m.value.clone()))
            .collect();
        let empty = ResolvedMouse::default();
        let dark = config.settings.daemon.lights_off_on_lock && {
            let s = self.shared.lock().unwrap();
            s.locked || s.suspended
        };
        for mouse in &mut self.mice {
            mouse.retry = false;
            // slot 1 couldn't be read (the mouse not answering yet after a reconnect): try again
            if mouse.flash.is_none() && mouse.info.capabilities.onboard_profiles {
                match read_flash(&self.devices, &mouse.info).await {
                    Some(flash) => {
                        let mut s = self.shared.lock().unwrap();
                        s.flash.retain(|f| f.id != mouse.info.id);
                        s.flash.push(flash.clone());
                        mouse.sectors = slot1_sector(&Some(flash.clone()));
                        mouse.flash = Some(flash);
                        drop(s);
                        let _ = self.events.send(Event::ConfigChanged);
                    }
                    None => mouse.retry = true,
                }
            }
            let settings = (resolved.mice.get(&model_key(&mouse.info.name))).unwrap_or(&empty);
            let caps = &mouse.info.capabilities;
            let slot1 = mouse.flash.as_ref().map(|f| &f.slot1);
            let testing = (self.shared.lock().unwrap().tests.iter()).any(|t| t.0 == mouse.info.id);
            // under test it stays in host mode, whatever profile becomes active meanwhile
            let onboard_slot = (resolved.onboard).filter(|_| caps.onboard_profiles && !testing);
            let keep = config.settings.daemon.dpi_on_switch == DpiOnSwitch::KeepStage;
            let dpi = DpiStages {
                keep,
                ..dpi_stages(settings, slot1)
            };
            // the stage the buttons are on now, if it's to be kept; else the default one
            let stage = (dpi
                .keep
                .then(|| self.buttons.stage(&mouse.info.id))
                .flatten())
            .map_or(dpi.default_index, |s| {
                s.min(dpi.stages.len().saturating_sub(1))
            });
            let (normal, gshift) = effective(settings, slot1);
            let id = mouse.info.id.clone();
            let at = match self.dimmed.iter().position(|d| d.0 == id) {
                Some(at) => at,
                None => {
                    self.dimmed.push((id, BTreeMap::new()));
                    self.dimmed.len() - 1
                }
            };
            let lighting = darken(
                dark,
                zones(settings, caps).into_iter().collect(),
                &mouse.applied.lighting,
                &mut self.dimmed[at].1,
                &caps.lighting,
            );
            let target = Target {
                onboard_slot,
                dpi: dpi.stages.get(stage).copied(),
                report_rate: settings.report_rate.as_ref().map(|r| r.value),
                remap: Some(match testing {
                    true => left_click_only(mouse.remap_len.unwrap_or(REMAP_MAX)),
                    false => remap(&normal, &gshift, mouse.remap_len.unwrap_or(REMAP_MAX)),
                }),
                lighting,
            };
            let bindings = |len: Option<usize>| {
                let (normal, gshift, macros) = (normal.clone(), gshift.clone(), macros.clone());
                let b = host_bindings(
                    normal,
                    gshift,
                    macros,
                    dpi.clone(),
                    len.unwrap_or(REMAP_MAX),
                );
                (active.id.clone(), b)
            };
            if onboard_slot.is_none()
                && !testing
                && mouse.bound.as_ref() != Some(&bindings(mouse.remap_len))
            {
                // new bindings put the button engine back on the default stage: send its DPI
                mouse.applied.dpi = None;
            }
            let slot_moved = (self.devices.get(&mouse.info.id))
                .is_ok_and(|d| d.slot_moved.load(Ordering::SeqCst));
            let mut done = true;
            for w in plan_writes(&target, slot_moved, &mouse.applied) {
                if self.stop.is_cancelled() {
                    return;
                }
                match write(&self.devices, &mouse.info, w.clone()).await {
                    Ok(w) => {
                        mouse.told.retain(|what| *what != w.what());
                        if matches!(w, Write::Dpi(_)) {
                            self.devices.show_dpi_level(&mouse.info.id, stage).await;
                        }
                        if let Write::Remap(table) = &w {
                            mouse.remap_len = Some(table.len());
                            let key = model_key(&mouse.info.name);
                            self.shared
                                .lock()
                                .unwrap()
                                .remap_len
                                .insert(key, table.len());
                            // as soon as the table is in, even if a later write fails; not before,
                            // or a software-run left click would be lost with the table unchanged
                            if testing {
                                mouse.bound = None;
                                self.buttons.set_bindings(mouse.info.id.clone(), None);
                            }
                        }
                        mouse.applied.record(w);
                    }
                    Err(e) if e.code() == ErrorCode::GhubRunning.code() => {
                        // G HUB may change anything before we get the mouse back
                        mouse.applied = Applied::default();
                        done = false;
                        break;
                    }
                    Err(e)
                        if e.code() == ErrorCode::DeviceOffline.code()
                            || e.code() == ErrorCode::Internal.code() =>
                    {
                        warn!(id = %mouse.info.id.0, write = ?w, error = %e.message(), "write failed; trying again soon");
                        // Asleep, or woken from a power cycle that lost what it was given: it all
                        // goes again, the button engine's DPI stage with it.
                        mouse.applied = Applied::default();
                        mouse.bound = None;
                        mouse.retry = true;
                        done = false;
                        // once, when the third retry fails too
                        if !mouse.asleep {
                            mouse.failures += 1;
                            if mouse.failures == 4 {
                                self.devices.write_failed(&mouse.info.id, w.what());
                            }
                        }
                        break;
                    }
                    // the mouse answered, so trying again wouldn't help
                    Err(e) => {
                        warn!(id = %mouse.info.id.0, write = ?w, error = %e.message(), "write failed");
                        if !mouse.told.contains(&w.what()) {
                            mouse.told.push(w.what());
                            self.devices.write_failed(&mouse.info.id, w.what());
                        }
                    }
                }
            }
            if !done {
                continue;
            }
            mouse.failures = 0;
            let id = mouse.info.id.clone();
            if !dark {
                // all given back
                self.dimmed.retain(|d| d.0 != id);
            }
            if testing {
                mouse.bound = None;
                self.buttons.set_bindings(id, None);
            } else if onboard_slot.is_some() {
                // the mouse runs its own buttons on its slot
                if mouse.bound.take().is_some() {
                    self.buttons.set_bindings(id, None);
                }
            } else {
                let b = bindings(mouse.remap_len);
                if mouse.bound.as_ref() != Some(&b) {
                    self.buttons.set_bindings(id, Some(b.1.clone()));
                    mouse.bound = Some(b);
                }
            }
        }
    }
}

/// What each zone gets. While `dark`, every zone the daemon lights (in `target`, or `sent` before)
/// goes off and `back` keeps what it showed; otherwise a zone not in `target` gets that back.
// shortcut: a zone the daemon never sent anything stays lit, as what it shows isn't known (slot 1's
// LED bytes aren't decoded) and so couldn't be given back.
fn darken(
    dark: bool,
    mut target: BTreeMap<u8, Lighting>,
    sent: &BTreeMap<u8, Lighting>,
    back: &mut BTreeMap<u8, Lighting>,
    zones: &[LightingZone],
) -> Vec<(u8, Lighting)> {
    if dark {
        for (zone, lighting) in sent {
            back.entry(*zone).or_insert_with(|| lighting.clone());
        }
        back.extend(target.clone());
        back.retain(|index, lighting| {
            let zone = zones.iter().find(|z| z.index == *index);
            *lighting != Lighting::Off && zone.is_some_and(|z| supports(z, &Lighting::Off))
        });
        for zone in back.keys() {
            target.insert(*zone, Lighting::Off);
        }
    } else {
        for (zone, lighting) in back {
            target.entry(*zone).or_insert_with(|| lighting.clone());
        }
    }
    target.into_iter().collect()
}

/// The button tester's remap table: G1 stays left click and every other button is taken out.
fn left_click_only(len: usize) -> Vec<u8> {
    (0..len).map(|i| u8::from(i == 0)).collect()
}

/// The DPI stages by number: slot 1's, with the profile's over them. The default and shift stages
/// are the profile's, else slot 1's.
fn dpi_stages(settings: &ResolvedMouse, slot1: Option<&OnboardProfile>) -> DpiStages {
    let mut stages: BTreeMap<u8, u16> = (slot1.into_iter())
        .flat_map(|p| p.dpi_stages.iter().enumerate())
        .filter(|(_, dpi)| **dpi != 0)
        .map(|(i, dpi)| (i as u8 + 1, *dpi))
        .collect();
    stages.extend(settings.stages.iter().map(|(n, dpi)| (*n, dpi.value)));
    let default =
        (settings.default_stage.as_ref().map(|d| d.value)).or(slot1.map(|p| p.default_stage + 1));
    let shift = (settings.shift.as_ref().map(|s| s.value))
        .or_else(|| slot1.and_then(|p| p.dpi_stages.get(usize::from(p.shift_stage)).copied()));
    DpiStages {
        default_index: (stages.keys())
            .position(|n| Some(*n) == default)
            .unwrap_or(0),
        stages: stages.into_values().collect(),
        shift,
        keep: false,
    }
}

/// Sends `w`; returns what was written (a remap table cut to the mouse's length).
async fn write(devices: &DeviceManager, mouse: &DeviceInfo, w: Write) -> RpcResult<Write> {
    if let Write::Dpi(dpi) = w {
        devices.set_dpi(&mouse.id, dpi).await?;
        return Ok(w);
    }
    let send = |d: Arc<ManagedDevice>| async move {
        let device = &d.device;
        match &w {
            Write::Dpi(_) => unreachable!("sent above, to be announced"),
            Write::Lighting { zone, lighting } => {
                device.set_lighting(*zone, lighting.clone()).await?
            }
            // 0x8100 calls wait for a save in flight, so they can't interleave with its writes
            Write::Mode(mode) => {
                let _flash = d.flash.lock().await;
                device.set_mode(mode.clone()).await?
            }
            Write::Slot(slot) => {
                let _flash = d.flash.lock().await;
                device.set_current_profile(*slot).await?;
                d.slot_moved.store(*slot != 1, Ordering::SeqCst);
            }
            Write::Remap(table) => {
                let len = device.remap_table().await?.len();
                let table = table[..len.min(table.len())].to_vec();
                device.set_remap_table(&table).await?;
                return Ok(Write::Remap(table));
            }
            Write::Spy(on) => device.spy(*on).await?,
            Write::ReportRate(hz) => {
                device.set_report_rate(*hz).await?;
            }
        }
        Ok(w)
    };
    devices.call(&mouse.id, send).await
}

/// The directory, slot 1 (the directory's first entry, whatever slot is current) and the sector
/// count; None when the mouse has no on-board profiles or they can't be read. Also notes whether
/// the mouse sits on a slot other than 1, so host mode selects slot 1 first.
async fn read_flash(devices: &DeviceManager, mouse: &DeviceInfo) -> Option<Flash> {
    if !mouse.capabilities.onboard_profiles {
        return None;
    }
    let (id, key) = (mouse.id.clone(), model_key(&mouse.name));
    let read = |d: Arc<ManagedDevice>| async move {
        let _flash = d.flash.lock().await;
        // in host mode the mouse reports slot 0 (hardware check, 2026-12-05): that's no slot, not a move
        if let Ok(slot @ 1..=5) = d.device.current_profile().await {
            d.slot_moved.store(slot != 1, Ordering::SeqCst);
        }
        let directory = d.device.profile_directory().await?;
        let Some(sector) = directory.first().map(|s| s.sector) else {
            return Ok(None);
        };
        let base = d.device.read_sector(sector).await?;
        let factory = (d.device.factory_profile().await)
            .inspect_err(|e| info!(id = %id.0, error = %e, "no factory profile in ROM"))
            .ok();
        Ok(Some(Flash {
            id,
            key,
            slot1: decode::onboard_profile(sector, &base),
            factory,
            directory,
            base,
            sector_count: d.device.sector_count().await?,
        }))
    };
    devices
        .call(&mouse.id, read)
        .await
        .inspect_err(|e| warn!(id = %mouse.id.0, error = %e.message(), "could not read slot 1"))
        .ok()
        .flatten()
}

/// Slot 1's sector by number, from `flash`: the first entry of [`Mouse::sectors`].
fn slot1_sector(flash: &Option<Flash>) -> BTreeMap<u16, (Vec<u8>, u64)> {
    (flash.iter())
        .map(|f| (f.slot1.sector, (f.base.clone(), unix_now())))
        .collect()
}

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Sector `sector` as `mouse` holds it, read once until a save; None when it can't be read.
async fn held(devices: &DeviceManager, mouse: &mut Mouse, sector: u16) -> Option<Vec<u8>> {
    if let Some((s, _)) = mouse.sectors.get(&sector) {
        return Some(s.clone());
    }
    let read = |d: Arc<ManagedDevice>| async move {
        let _flash = d.flash.lock().await;
        d.device.read_sector(sector).await
    };
    let s = (devices.call(&mouse.info.id, read).await)
        .inspect_err(|e| warn!(id = %mouse.info.id.0, sector, error = %e.message(), "could not read a sector"))
        .ok()?;
    mouse.sectors.insert(sector, (s.clone(), unix_now()));
    Some(s)
}

/// What `mouse` holds for the slot whose profile is in `sector`: that sector and the macro sectors
/// its buttons point at (see [`pointed_macro_sectors`]), and when the oldest of them was read.
async fn held_slot(
    devices: &DeviceManager,
    mouse: &mut Mouse,
    sector: u16,
    slot: u8,
    sector_count: u8,
) -> (HeldSlot, Option<u64>) {
    let profile = held(devices, mouse, sector).await;
    let pointed = (profile.as_deref())
        .map(|p| pointed_macro_sectors(p, slot, sector_count))
        .unwrap_or_default();
    let mut macros = BTreeMap::new();
    for s in pointed {
        macros.insert(s, held(devices, mouse, s).await);
    }
    let read_at = std::iter::once(&sector)
        .chain(macros.keys())
        .filter_map(|s| mouse.sectors.get(s).map(|(_, at)| *at))
        .min();
    (HeldSlot { profile, macros }, read_at)
}

/// Sends the button engine's DPI changes to the mice, each mouse on its own task: while one write
/// is in flight only the latest value waits.
pub struct DeviceDpi {
    devices: DeviceManager,
    mice: Mutex<Vec<(DeviceId, watch::Sender<(u16, Option<usize>)>)>>,
}

impl DeviceDpi {
    pub fn new(devices: DeviceManager) -> DeviceDpi {
        DeviceDpi {
            devices,
            mice: Mutex::default(),
        }
    }
}

impl DpiSink for DeviceDpi {
    fn set_dpi(&self, id: &DeviceId, dpi: u16, stage: Option<usize>) {
        let mut mice = self.mice.lock().unwrap();
        // A mouse that's gone has its sender dropped, which ends its task.
        mice.retain(|(m, _)| m == id || self.devices.get(m).is_ok());
        if let Some((_, tx)) = mice.iter().find(|(m, _)| m == id) {
            tx.send_replace((dpi, stage));
            return;
        }
        let (tx, mut rx) = watch::channel((dpi, stage));
        rx.mark_changed();
        let (devices, mouse) = (self.devices.clone(), id.clone());
        tokio::spawn(async move {
            while rx.changed().await.is_ok() {
                let (dpi, stage) = *rx.borrow_and_update();
                match devices.set_dpi(&mouse, dpi).await {
                    Ok(_) => {
                        if let Some(stage) = stage {
                            devices.show_dpi_level(&mouse, stage).await;
                        }
                    }
                    Err(e) => {
                        warn!(id = %mouse.0, dpi, error = %e.message(), "DPI button: write failed");
                        devices.write_failed(&mouse, "DPI");
                    }
                }
            }
        });
        mice.push((id.clone(), tx));
    }

    fn show_battery(&self, id: &DeviceId, stage: usize) {
        let (devices, mouse) = (self.devices.clone(), id.clone());
        tokio::spawn(async move { devices.show_battery(&mouse, Some(stage)).await });
    }
}
