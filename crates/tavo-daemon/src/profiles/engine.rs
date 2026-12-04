//! The profile engine: picks the active profile when focus, the config or the mice change, and
//! writes what changed to each mouse on its own task.

use std::collections::BTreeMap;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use jsonrpsee::core::RpcResult;
use tavo_core::config::{
    ActiveProfile, MacroDef, ProfileAction, ProfileId, ProfileProblem, Resolved, ResolvedMouse, button_number,
    model_key, resolve, slot_problems, zone_key,
};
use tavo_core::{DeviceId, DeviceInfo, OnboardProfile};
use tavo_ipc::{ErrorCode, Event, Topic};
use tokio::sync::broadcast::{self, error::RecvError};
use tokio::sync::{Notify, watch};
use tokio::task::JoinHandle;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;
use tracing::{info, warn};

use super::{
    Applied, Switcher, Target, Write, duplicate_links, linked, effective, fallback_action, host_bindings,
    plan_writes, remap, zones,
};
use crate::buttons::{Bindings, ButtonEngine, DpiSink, DpiStages};
use crate::config::Config;
use crate::devices::{DeviceManager, ManagedDevice};

/// How long focus must stay put before the engine acts: alt-tab passes through several apps.
const FOCUS_SETTLE: Duration = Duration::from_millis(200);
/// How soon a mouse whose write failed gets the active profile again.
const RETRY: Duration = Duration::from_secs(5);
/// The longest remap table: what a mouse's table is taken to be before it's read.
const REMAP_MAX: usize = 16;

struct Shared {
    switcher: Switcher,
    active: ActiveProfile,
    /// The profile active before `active`, for the Previous button; runtime only.
    previous: Option<ProfileId>,
    /// Each connected mouse's model key and slot-1 profile, for [`ProfileEngine::problems`].
    slot1: Vec<(DeviceId, String, OnboardProfile)>,
}

impl Shared {
    fn set_active(&mut self, a: ActiveProfile) {
        if a.id != self.active.id {
            self.previous = Some(self.active.id.clone());
        }
        self.active = a;
    }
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
            switcher.choose(&c.settings, &c.profiles, focus.borrow().as_deref())
        };
        let shared = Arc::new(Mutex::new(Shared {
            switcher,
            active,
            previous: None,
            slot1: Vec::new(),
        }));
        let picked = Arc::new(Notify::new());
        // subscribed before the snapshot in `run`, so no device is missed
        let device_events = devices.subscribe();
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
        };
        let runner = tokio::spawn(runner.run(device_events));
        ProfileEngine {
            shared,
            config,
            focus,
            devices,
            picked,
            stop,
            runner: Mutex::new(Some(runner)),
            buttons,
        }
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
            let chosen = (s.switcher).choose(&config.settings, &config.profiles, focus.as_deref());
            s.set_active(chosen);
            s.active.clone()
        };
        self.picked.notify_one();
        Ok(active)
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

    /// Broken references and duplicate links in the config, and, as warnings, settings a
    /// connected mouse can't do and buttons left to a firmware macro. Every profile is checked, not
    /// only the active one.
    pub fn problems(&self) -> Vec<ProfileProblem> {
        let config = self.config.borrow().clone();
        let slot1 = self.shared.lock().unwrap().slot1.clone();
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
            let resolved = resolve(profiles, &id, settings.lighting_lock.as_ref());
            let unsupported = mice.iter().flat_map(|m| unsupported(&resolved, m));
            let firmware = firmware_macros(&resolved, &slot1);
            for p in (resolved.problems.iter().cloned())
                .chain(unsupported)
                .chain(firmware)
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
        if let Some(profile) = missing(&settings.pinned) {
            out.push(ProfileProblem::MissingPinned { profile });
        }
        if let Some(profile) = missing(&settings.lighting_lock) {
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
        if !caps.lighting.iter().any(|z| zone_key(&z.location) == *zone) {
            out.push(ProfileProblem::UnsupportedZone {
                profile: l.from.clone(),
                mouse: key.clone(),
                zone: zone.clone(),
            });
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

/// In a host-mode profile, the buttons it leaves unset whose slot-1 binding is a firmware macro:
/// they do nothing, since the daemon doesn't run firmware macros.
fn firmware_macros(
    resolved: &Resolved,
    slot1: &[(DeviceId, String, OnboardProfile)],
) -> Vec<ProfileProblem> {
    if resolved.onboard.is_some() {
        return Vec::new();
    }
    let mut out = Vec::new();
    for (_, key, profile) in slot1 {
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
    /// Slot 1's on-board profile: what unset buttons and DPI stages fall back to.
    slot1: Option<OnboardProfile>,
    /// The remap table's length, once read.
    remap_len: Option<usize>,
    applied: Applied,
    /// The profile and bindings the button engine last got; `None` when it runs nothing for it.
    bound: Option<(ProfileId, Bindings)>,
    /// A write failed as if it were asleep: the active profile goes again after [`RETRY`].
    retry: bool,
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
    announced: Option<ActiveProfile>,
    stop: CancellationToken,
    buttons: Arc<ButtonEngine>,
}

impl Runner {
    async fn run(mut self, mut device_events: broadcast::Receiver<Event>) {
        // Waiting and reading may be cut off by `stop`; a write never is: `apply` checks before each.
        let stop = self.stop.clone();
        tokio::select! {
            biased;
            () = stop.cancelled() => return,
            () = self.add_known_mice() => {}
        }
        loop {
            self.apply().await;
            let retry_at = Instant::now() + RETRY;
            loop {
                // checked each time round, so a mouse removed meanwhile stops asking
                let retry = self.mice.iter().any(|m| m.retry).then_some(retry_at);
                tokio::select! {
                    biased;
                    () = stop.cancelled() => return,
                    changed = self.changed(&mut device_events, retry) => if changed { break },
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
        retry: Option<Instant>,
    ) -> bool {
        tokio::select! {
            () = tokio::time::sleep_until(retry.unwrap_or_else(Instant::now)), if retry.is_some() => true,
            Ok(()) = self.config.changed() => true,
            Ok(()) = self.focus.changed() => {
                while let Ok(Ok(())) = tokio::time::timeout(FOCUS_SETTLE, self.focus.changed()).await {}
                true
            }
            () = self.picked.notified() => true,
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
                let slot1 = read_slot1(&self.devices, &device).await;
                if let Some(p) = &slot1 {
                    let key = model_key(&device.name);
                    let entry = (device.id.clone(), key, p.clone());
                    self.shared.lock().unwrap().slot1.push(entry);
                }
                self.mice.push(Mouse {
                    info: device,
                    slot1,
                    remap_len: None,
                    applied: Applied::default(),
                    bound: None,
                    retry: false,
                });
                true
            }
            Event::DeviceRemoved { id } => {
                self.forget(&id);
                false
            }
            Event::GhubRunning { running: true } => {
                // its devices were let go of: nothing of theirs may stay held down
                for mouse in &mut self.mice {
                    if mouse.bound.take().is_some() {
                        self.buttons.set_bindings(mouse.info.id.clone(), None);
                    }
                }
                false
            }
            Event::GhubRunning { running: false } => true,
            _ => false,
        }
    }

    /// Drops a mouse, and with it its slot 1 and everything the button engine holds for it.
    fn forget(&mut self, id: &DeviceId) {
        self.mice.retain(|m| m.info.id != *id);
        self.shared.lock().unwrap().slot1.retain(|(m, ..)| m != id);
        self.buttons.set_bindings(id.clone(), None);
    }

    /// Chooses the active profile and writes what changed to each mouse.
    async fn apply(&mut self) {
        let config = self.config.borrow_and_update().clone();
        let focus = self.focus.borrow_and_update().clone();
        let active = {
            let mut s = self.shared.lock().unwrap();
            let chosen = (s.switcher).choose(&config.settings, &config.profiles, focus.as_deref());
            s.set_active(chosen);
            s.active.clone()
        };
        if self.announced.as_ref() != Some(&active) {
            info!(profile = %active.id, reason = ?active.reason, "active profile");
            let _ = self.events.send(Event::ActiveProfile {
                active: active.clone(),
            });
            self.announced = Some(active.clone());
        }
        let resolved = resolve(
            &config.profiles,
            &active.id,
            config.settings.lighting_lock.as_ref(),
        );
        let macros: BTreeMap<String, MacroDef> = (resolved.macros.iter())
            .map(|(name, m)| (name.clone(), m.value.clone()))
            .collect();
        let empty = ResolvedMouse::default();
        for mouse in &mut self.mice {
            mouse.retry = false;
            let settings = (resolved.mice.get(&model_key(&mouse.info.name))).unwrap_or(&empty);
            let caps = &mouse.info.capabilities;
            let slot1 = mouse.slot1.as_ref();
            let onboard_slot = resolved.onboard.filter(|_| caps.onboard_profiles);
            let dpi = dpi_stages(settings, slot1);
            let (normal, gshift) = effective(settings, slot1);
            let target = Target {
                onboard_slot,
                dpi: dpi.stages.get(dpi.default_index).copied(),
                report_rate: settings.report_rate.as_ref().map(|r| r.value),
                remap: Some(remap(&normal, mouse.remap_len.unwrap_or(REMAP_MAX))),
                lighting: zones(settings, caps),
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
            if onboard_slot.is_none() && mouse.bound.as_ref() != Some(&bindings(mouse.remap_len)) {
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
                        if let Write::Remap(table) = &w {
                            mouse.remap_len = Some(table.len());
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
                        // goes again. shortcut: a power cycle with no failed write is not noticed
                        // until the receiver's connection notification is handled.
                        mouse.applied = Applied::default();
                        mouse.retry = true;
                        done = false;
                        break;
                    }
                    // the mouse answered, so trying again wouldn't help
                    Err(e) => {
                        warn!(id = %mouse.info.id.0, write = ?w, error = %e.message(), "write failed")
                    }
                }
            }
            if !done {
                continue;
            }
            let id = mouse.info.id.clone();
            if onboard_slot.is_some() {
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
    }
}

/// Sends `w`; returns what was written (a remap table cut to the mouse's length).
async fn write(devices: &DeviceManager, mouse: &DeviceInfo, w: Write) -> RpcResult<Write> {
    let send = |d: Arc<ManagedDevice>| async move {
        let device = &d.device;
        match &w {
            Write::Dpi(dpi) => {
                device.set_dpi(*dpi).await?;
            }
            Write::Lighting { zone, lighting } => {
                device.set_lighting(*zone, lighting.clone()).await?
            }
            Write::Mode(mode) => device.set_mode(mode.clone()).await?,
            Write::Slot(slot) => {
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

/// Slot 1's profile (the directory's first entry), whatever slot is current; None when it can't be
/// read.
async fn read_slot1(devices: &DeviceManager, mouse: &DeviceInfo) -> Option<OnboardProfile> {
    if !mouse.capabilities.onboard_profiles {
        return None;
    }
    let read = |d: Arc<ManagedDevice>| async move {
        let slots = d.device.profile_directory().await?;
        let Some(slot) = slots.first() else {
            return Ok(None);
        };
        d.device.onboard_profile(slot.sector).await.map(Some)
    };
    devices
        .call(&mouse.id, read)
        .await
        .inspect_err(|e| warn!(id = %mouse.id.0, error = %e.message(), "could not read slot 1"))
        .ok()
        .flatten()
}

/// Sends the button engine's DPI changes to the mice, each mouse on its own task: while one write
/// is in flight only the latest value waits.
pub struct DeviceDpi {
    devices: DeviceManager,
    mice: Mutex<Vec<(DeviceId, watch::Sender<u16>)>>,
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
    fn set_dpi(&self, id: &DeviceId, dpi: u16) {
        let mut mice = self.mice.lock().unwrap();
        if let Some((_, tx)) = mice.iter().find(|(m, _)| m == id) {
            tx.send_replace(dpi);
            return;
        }
        let (tx, mut rx) = watch::channel(dpi);
        rx.mark_changed();
        let (devices, mouse) = (self.devices.clone(), id.clone());
        // shortcut: one task per mouse ever seen, kept for the daemon's life; fine for a few mice
        tokio::spawn(async move {
            while rx.changed().await.is_ok() {
                let dpi = *rx.borrow_and_update();
                let set = |d: Arc<ManagedDevice>| async move { d.device.set_dpi(dpi).await };
                if let Err(e) = devices.call(&mouse, set).await {
                    warn!(id = %mouse.0, dpi, error = %e.message(), "DPI button: write failed");
                }
            }
        });
        mice.push((id.clone(), tx));
    }
}
