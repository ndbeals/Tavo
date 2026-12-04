//! The profile engine: picks the active profile when focus, the config or the mice change, and
//! writes what changed to each mouse on its own task.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use jsonrpsee::core::RpcResult;
use tavo_core::DeviceInfo;
use tavo_core::config::{
    ActiveProfile, ProfileId, ProfileProblem, Resolved, model_key, resolve, slot_problems, zone_key,
};
use tavo_ipc::{ErrorCode, Event, Topic};
use tokio::sync::broadcast::{self, error::RecvError};
use tokio::sync::{Notify, watch};
use tokio::task::JoinHandle;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;
use tracing::{info, warn};

use super::{Applied, Switcher, Write, duplicate_links, plan_writes};
use crate::config::Config;
use crate::devices::{DeviceManager, ManagedDevice};

/// How long focus must stay put before the engine acts: alt-tab passes through several apps.
const FOCUS_SETTLE: Duration = Duration::from_millis(200);
/// How soon a mouse whose write failed gets the active profile again.
const RETRY: Duration = Duration::from_secs(5);

struct Shared {
    switcher: Switcher,
    active: ActiveProfile,
}

pub struct ProfileEngine {
    shared: Arc<Mutex<Shared>>,
    config: watch::Receiver<Arc<Config>>,
    focus: watch::Receiver<Option<String>>,
    devices: DeviceManager,
    picked: Arc<Notify>,
    stop: CancellationToken,
    runner: Mutex<Option<JoinHandle<()>>>,
}

impl ProfileEngine {
    /// Applies the active profile now and whenever `config`, `focus` (the full path of the app in
    /// front) or the mice change. Announces each change of the active profile on `events`.
    pub fn start(
        config: watch::Receiver<Arc<Config>>,
        focus: watch::Receiver<Option<String>>,
        devices: DeviceManager,
        events: broadcast::Sender<Event>,
    ) -> ProfileEngine {
        let mut switcher = Switcher::default();
        let active = {
            let c = config.borrow();
            switcher.choose(&c.settings, &c.profiles, focus.borrow().as_deref())
        };
        let shared = Arc::new(Mutex::new(Shared { switcher, active }));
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
        }
    }

    /// Stops writing to the mice: returns once the write in flight, if any, is done and no other
    /// will start. The active profile is still chosen and shown, just not applied.
    pub async fn stop(&self) {
        self.stop.cancel();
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
            s.active = (s.switcher).choose(&config.settings, &config.profiles, focus.as_deref());
            s.active.clone()
        };
        self.picked.notify_one();
        Ok(active)
    }

    pub fn active(&self) -> ActiveProfile {
        self.shared.lock().unwrap().active.clone()
    }

    /// Broken references and duplicate links in the config, and, as warnings, settings a
    /// connected mouse can't do. Every profile is checked, not only the active one.
    pub fn problems(&self) -> Vec<ProfileProblem> {
        let config = self.config.borrow().clone();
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
            for p in resolved.problems.iter().cloned().chain(unsupported) {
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

/// A connected mouse, as the engine sees it.
struct Mouse {
    info: DeviceInfo,
    /// The DPI it falls back to when no profile sets one.
    onboard_dpi: Option<u16>,
    applied: Applied,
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
                    self.mice.clear();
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
                self.mice.retain(|m| m.info.id != device.id);
                let onboard_dpi = onboard_dpi(&self.devices, &device).await;
                self.mice.push(Mouse {
                    info: device,
                    onboard_dpi,
                    applied: Applied::default(),
                    retry: false,
                });
                true
            }
            Event::DeviceRemoved { id } => {
                self.mice.retain(|m| m.info.id != id);
                false
            }
            Event::GhubRunning { running } => !running,
            _ => false,
        }
    }

    /// Chooses the active profile and writes what changed to each mouse.
    async fn apply(&mut self) {
        let config = self.config.borrow_and_update().clone();
        let focus = self.focus.borrow_and_update().clone();
        let active = {
            let mut s = self.shared.lock().unwrap();
            s.active = (s.switcher).choose(&config.settings, &config.profiles, focus.as_deref());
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
        for mouse in &mut self.mice {
            mouse.retry = false;
            let settings = resolved.mice.get(&model_key(&mouse.info.name));
            let caps = &mouse.info.capabilities;
            for w in plan_writes(settings, caps, mouse.onboard_dpi, &mouse.applied) {
                if self.stop.is_cancelled() {
                    return;
                }
                match write(&self.devices, &mouse.info, w.clone()).await {
                    Ok(()) => mouse.applied.record(w),
                    Err(e) if e.code() == ErrorCode::GhubRunning.code() => {
                        // G HUB may change anything before we get the mouse back
                        mouse.applied = Applied::default();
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
                        break;
                    }
                    // the mouse answered, so trying again wouldn't help
                    Err(e) => {
                        warn!(id = %mouse.info.id.0, write = ?w, error = %e.message(), "write failed")
                    }
                }
            }
        }
    }
}

async fn write(devices: &DeviceManager, mouse: &DeviceInfo, w: Write) -> RpcResult<()> {
    match w {
        Write::Dpi(dpi) => {
            let set = |d: Arc<ManagedDevice>| async move { d.device.set_dpi(dpi).await };
            devices.call(&mouse.id, set).await.map(drop)
        }
        Write::Lighting { zone, lighting } => {
            let set =
                |d: Arc<ManagedDevice>| async move { d.device.set_lighting(zone, lighting).await };
            devices.call(&mouse.id, set).await
        }
    }
}

/// The DPI of the enabled onboard profile's default stage; None when it can't be read.
async fn onboard_dpi(devices: &DeviceManager, mouse: &DeviceInfo) -> Option<u16> {
    if !mouse.capabilities.onboard_profiles {
        return None;
    }
    let read = |d: Arc<ManagedDevice>| async move {
        let slots = d.device.profile_directory().await?;
        let Some(slot) = slots.into_iter().find(|s| s.enabled) else {
            return Ok(None);
        };
        let p = d.device.onboard_profile(slot.sector).await?;
        Ok(p.dpi_stages.get(p.default_stage as usize).copied())
    };
    devices
        .call(&mouse.id, read)
        .await
        .inspect_err(
            |e| warn!(id = %mouse.id.0, error = %e.message(), "could not read the onboard DPI"),
        )
        .ok()
        .flatten()
}
