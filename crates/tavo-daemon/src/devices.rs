//! The device manager: opens receivers and the devices behind them, lets go while G HUB runs,
//! polls batteries, and puts every device back in onboard mode at shutdown.

use std::collections::HashSet;
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use async_hid::HidBackend;
use futures_lite::{Stream, StreamExt};
use jsonrpsee::core::RpcResult;
use jsonrpsee::types::ErrorObjectOwned;
use tavo_core::{Battery, ChargeStatus, DeviceId, DeviceInfo, Link, Mode};
use tavo_hidpp::battery_curve::Curve;
use tavo_hidpp::feature_ids::MOUSE_BUTTON_SPY;
use tavo_hidpp::frame::Notification;
use tavo_hidpp::{Connection, Device, FlashWriter, HidppError, transport};
use tavo_ipc::{DevicesReply, ErrorCode, Event, Paths, Topic};
use tokio::sync::broadcast::{self, error::RecvError};
use tokio::sync::{Notify, watch};
use tokio::task::AbortHandle;
use tracing::{debug, info, warn};

use crate::battery_log::{self, BatteryLog};
use crate::ghub;

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;
pub type BoxStream<'a, T> = Pin<Box<dyn Stream<Item = T> + Send + 'a>>;

const LOGITECH: u16 = 0x046D;
/// The HID++ long-report collection (as in `tavo_hidpp::transport`).
const HIDPP_PAGE: u16 = 0xFF00;
const HIDPP_LONG: u16 = 0x0002;
const GHUB_CHECK: Duration = Duration::from_secs(2);
const BATTERY_POLL: Duration = Duration::from_secs(5 * 60);

/// Receivers (their devices sit at indexes 1-6), with the G HUB depot folder of their mouse's battery curve.
/// shortcut: one receiver, its mouse taken to be the G502; key the curve by the mouse's own wireless PID when
/// a second mouse is supported.
const RECEIVERS: [(u16, &str); 1] = [(0xC539, "g502_wireless")];

/// Index of a device plugged in by cable (it answers for itself, not through a receiver).
const WIRED: u8 = 0xFF;

fn known_receiver(pid: u16) -> bool {
    RECEIVERS.iter().any(|r| r.0 == pid)
}

/// Where the manager finds processes and devices: the OS, or a fake in tests.
pub trait Opener: Send + Sync {
    /// File names of the running processes.
    fn processes(&self) -> Vec<String>;
    /// Opens every Logitech HID++ receiver or wired device present: (product ID, connection).
    fn open_receivers(&self) -> BoxFuture<'_, Vec<(u16, Arc<Connection>)>>;
    /// One item each time a HID device arrives or leaves.
    fn changes(&self) -> BoxStream<'static, ()>;
}

/// One open device. Calls go through `device` (its safety gates), flash writes through `flash`.
pub struct ManagedDevice {
    pub device: Device,
    pub flash: tokio::sync::Mutex<FlashWriter>,
    /// An on-board profile moved it off slot 1: shutdown selects slot 1 again.
    pub slot_moved: AtomicBool,
}

struct Entry {
    info: DeviceInfo,
    /// Product ID of its receiver.
    pid: u16,
    managed: Arc<ManagedDevice>,
    log: BatteryLog,
    battery: Option<Battery>,
}

#[derive(Default)]
struct State {
    ghub_running: bool,
    devices: Vec<Entry>,
    /// Receivers whose connection failed; the next rescan closes them.
    failed: HashSet<u16>,
}

struct Inner {
    opener: Arc<dyn Opener>,
    events: broadcast::Sender<Event>,
    /// A device's radio link went down (false) or came back (true).
    links: broadcast::Sender<(DeviceId, bool)>,
    state: Mutex<State>,
    rescan: Notify,
    /// How often the batteries are read.
    battery_poll: watch::Sender<Duration>,
    data_dir: PathBuf,
    backup_dir: PathBuf,
    curves: fn(&str) -> Option<Curve>,
}

/// Cheap to clone: every clone is the same manager.
#[derive(Clone)]
pub struct DeviceManager {
    inner: Arc<Inner>,
    run: AbortHandle,
}

impl DeviceManager {
    /// Checks for G HUB, scans, then keeps watching. Battery logs go in the instance folder, flash
    /// backups in its backup folder; `curves` finds G HUB's discharge curve for a model folder.
    pub fn start(
        opener: Arc<dyn Opener>,
        events: broadcast::Sender<Event>,
        paths: &Paths,
        curves: fn(&str) -> Option<Curve>,
    ) -> DeviceManager {
        let inner = Arc::new(Inner {
            opener,
            events,
            links: broadcast::channel(16).0,
            state: Mutex::default(),
            rescan: Notify::new(),
            battery_poll: watch::channel(BATTERY_POLL).0,
            data_dir: paths.instance_dir.clone(),
            backup_dir: paths.backup_dir.clone(),
            curves,
        });
        let run = tokio::spawn(run(inner.clone())).abort_handle();
        DeviceManager { inner, run }
    }

    /// Reads the batteries every `every` from now on; the same value changes nothing.
    pub fn set_battery_poll(&self, every: Duration) {
        self.inner
            .battery_poll
            .send_if_modified(|held| std::mem::replace(held, every) != every);
    }

    pub fn subscribe(&self) -> broadcast::Receiver<Event> {
        self.inner.events.subscribe()
    }

    /// Each time a device behind a receiver loses its link (false: asleep, switched off) or gets it
    /// back (true: it may have forgotten everything it was sent).
    pub fn link_changes(&self) -> broadcast::Receiver<(DeviceId, bool)> {
        self.inner.links.subscribe()
    }

    pub fn get(&self, id: &DeviceId) -> Result<Arc<ManagedDevice>, ErrorCode> {
        let state = self.inner.state.lock().unwrap();
        if state.ghub_running {
            return Err(ErrorCode::GhubRunning);
        }
        if state.devices.is_empty() {
            // the mouse may have woken since the last scan
            self.inner.rescan.notify_one();
        }
        (state.devices.iter())
            .find(|e| e.info.id == *id)
            .map(|e| e.managed.clone())
            .ok_or(ErrorCode::DeviceNotFound)
    }

    /// Runs `f` on the device. HID++ errors become IPC errors; a failed connection makes a rescan.
    pub async fn call<T, F, Fut>(&self, id: &DeviceId, f: F) -> RpcResult<T>
    where
        F: FnOnce(Arc<ManagedDevice>) -> Fut,
        Fut: Future<Output = Result<T, HidppError>>,
    {
        let managed = self.get(id).map_err(|code| {
            code.error(match code {
                ErrorCode::GhubRunning => {
                    "G HUB is running; quit it (tray icon and lghub_agent.exe) first".to_owned()
                }
                _ => format!("no device {}", id.0),
            })
        })?;
        f(managed).await.map_err(|e| self.inner.failed(id, e))
    }

    /// Asks for a rescan when it finds nothing, as `get` does.
    pub fn list(&self) -> DevicesReply {
        let state = self.inner.state.lock().unwrap();
        if state.devices.is_empty() && !state.ghub_running {
            self.inner.rescan.notify_one();
        }
        DevicesReply {
            ghub_running: state.ghub_running,
            devices: state.devices.iter().map(|e| e.info.clone()).collect(),
        }
    }

    /// The current state for `topics`: each device and whether G HUB runs, and the last battery
    /// readings.
    pub fn snapshot(&self, topics: &[Topic]) -> Vec<Event> {
        let state = self.inner.state.lock().unwrap();
        let mut events = Vec::new();
        if topics.contains(&Topic::Devices) {
            events.extend(state.devices.iter().map(|e| Event::DeviceAdded {
                device: e.info.clone(),
            }));
            events.push(Event::GhubRunning {
                running: state.ghub_running,
            });
        }
        if topics.contains(&Topic::Battery) {
            events.extend(state.devices.iter().filter_map(|e| {
                Some(Event::Battery {
                    id: e.info.id.clone(),
                    battery: e.battery.clone()?,
                })
            }));
        }
        events
    }

    /// A fresh battery reading, with `percent` filled in.
    pub async fn battery(&self, id: &DeviceId) -> RpcResult<Battery> {
        let b = self
            .call(id, |d| async move { d.device.battery().await })
            .await?;
        Ok(self.inner.with_percent(id, b))
    }

    /// Forgets `id`'s battery readings, and with them its learned curve.
    pub fn reset_battery_history(&self, id: &DeviceId) -> RpcResult<()> {
        let mut state = self.inner.state.lock().unwrap();
        let entry = state.devices.iter_mut().find(|e| e.info.id == *id);
        let entry =
            entry.ok_or_else(|| ErrorCode::DeviceNotFound.error(format!("no device {}", id.0)))?;
        entry.log.reset().map_err(|e| {
            ErrorCode::Internal.error(format!("the battery history couldn't be removed: {e}"))
        })
    }

    /// The last battery reading of each device.
    pub fn last_batteries(&self) -> Vec<(DeviceInfo, Option<Battery>)> {
        let state = self.inner.state.lock().unwrap();
        (state.devices.iter())
            .map(|e| (e.info.clone(), e.battery.clone()))
            .collect()
    }

    /// Stops watching, then turns button reporting off, puts the factory remap table back, puts every
    /// device in onboard mode and back on slot 1 (if an on-board profile moved it).
    pub async fn shutdown(&self) {
        self.run.abort();
        let devices: Vec<_> = (self.inner.state.lock().unwrap().devices.drain(..))
            .map(|e| e.managed)
            .collect();
        for d in devices {
            // features a device lacks are refused without sending anything
            let _ = d.device.spy(false).await;
            if let Ok(table) = d.device.factory_remap_table().await {
                let _ = d.device.set_remap_table(&table).await;
            }
            let _ = d.device.set_mode(Mode::Onboard).await;
            // the mouse refuses setCurrentProfile in host mode, so slot 1 comes after onboard mode
            if d.slot_moved.load(Ordering::SeqCst) {
                let _ = d.device.set_current_profile(1).await;
            }
        }
    }
}

async fn run(inner: Arc<Inner>) {
    let mut changes = inner.opener.changes();
    inner.check_ghub();
    inner.rescan().await;
    // G HUB is checked beside the device work, so a slow rescan can't hold up letting go of the devices
    let ghub = async {
        let mut tick = tokio::time::interval(GHUB_CHECK);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tick.tick().await;
            inner.check_ghub();
        }
    };
    let devices = async {
        let mut every = inner.battery_poll.subscribe();
        let mut next = tokio::time::Instant::now() + *every.borrow_and_update();
        loop {
            tokio::select! {
                () = inner.rescan.notified() => inner.rescan().await,
                Some(()) = changes.next() => inner.rescan().await,
                Ok(()) = every.changed() => {
                    next = tokio::time::Instant::now() + *every.borrow_and_update();
                }
                () = tokio::time::sleep_until(next) => {
                    inner.poll_battery().await;
                    next = tokio::time::Instant::now() + *every.borrow();
                }
            }
        }
    };
    tokio::join!(ghub, devices);
}

impl Inner {
    fn emit(&self, event: Event) {
        let _ = self.events.send(event);
    }

    /// Lets go of every device when G HUB starts, without a word to them; asks for a rescan when it stops.
    fn check_ghub(&self) {
        let running = ghub::agent_running(&self.opener.processes());
        let removed = {
            let mut state = self.state.lock().unwrap();
            if running == state.ghub_running {
                return;
            }
            state.ghub_running = running;
            if running {
                std::mem::take(&mut state.devices)
            } else {
                Vec::new()
            }
        };
        if running {
            warn!("G HUB is running: letting go of every device until it stops");
        } else {
            info!("G HUB stopped");
        }
        for e in removed {
            self.emit(Event::DeviceRemoved { id: e.info.id });
        }
        self.emit(Event::GhubRunning { running });
        if !running {
            self.rescan.notify_one();
        }
    }

    /// Closes receivers that are gone or failed, and probes the ones not open yet.
    async fn rescan(&self) {
        if self.state.lock().unwrap().ghub_running {
            return;
        }
        let found = self.opener.open_receivers().await;
        let (removed, open) = {
            let mut state = self.state.lock().unwrap();
            let failed = std::mem::take(&mut state.failed);
            let (removed, kept): (Vec<_>, Vec<_>) = std::mem::take(&mut state.devices)
                .into_iter()
                .partition(|e| failed.contains(&e.pid) || !found.iter().any(|f| f.0 == e.pid));
            state.devices = kept;
            let open: HashSet<u16> = state.devices.iter().map(|e| e.pid).collect();
            (removed, open)
        };
        for e in removed {
            info!(id = %e.info.id.0, "device removed");
            self.emit(Event::DeviceRemoved { id: e.info.id });
        }
        // a receiver already open was opened again here; dropping the new connection closes it
        for (pid, conn) in found {
            if !open.contains(&pid) {
                self.probe(pid, conn).await;
            }
        }
    }

    /// Opens the wired device itself, or the devices behind a receiver (indexes 1-6). Only mice, trackpads
    /// and trackballs are kept; anything else (a keyboard, say) is closed without a mode change.
    /// shortcut: a receiver with nothing awake on it is closed again, so a mouse that wakes later shows up
    /// at the next HID change or when a client finds no devices (`get`/`list` ask for a rescan); listen
    /// for the receiver's device-arrival reports if that bites.
    async fn probe(&self, pid: u16, conn: Arc<Connection>) {
        // a receiver doesn't answer HID++ 2.0 at the wired index, so a failure there means "try the slots"
        let wired = match known_receiver(pid) {
            true => None,
            false => Device::open(conn.clone(), WIRED).await.ok(),
        };
        let mut found = Vec::new();
        match wired {
            Some(device) => found.push((WIRED, device)),
            None => {
                for index in 1..=6 {
                    match Device::open(conn.clone(), index).await {
                        Ok(device) => found.push((index, device)),
                        Err(error) => debug!(pid, index, %error, "no device"),
                    }
                }
            }
        }
        let mut opened = Vec::new();
        for (index, device) in found {
            if !device.is_pointer() {
                debug!(pid, index, "not a mouse; left alone");
                continue;
            }
            let id = DeviceId::new(LOGITECH, pid, index);
            let link = match index {
                WIRED => Link::Wired,
                _ => Link::Receiver { pid, index },
            };
            // the profile engine takes it into host mode, also when a crash left it there
            let info = device.info(id.clone(), link);
            if let Some(feature) = device.feature_index(MOUSE_BUTTON_SPY) {
                let notes = conn.notifications();
                tokio::spawn(forward_buttons(
                    notes,
                    index,
                    feature,
                    id.clone(),
                    self.events.clone(),
                ));
            }
            if index != WIRED {
                tokio::spawn(forward_links(
                    conn.link_changes(),
                    index,
                    id.clone(),
                    self.links.clone(),
                ));
            }
            let file = format!("battery-{LOGITECH:04x}-{pid:04x}-{index}.csv");
            let managed = Arc::new(ManagedDevice {
                device,
                flash: tokio::sync::Mutex::new(FlashWriter::new(self.backup_dir.clone())),
                slot_moved: AtomicBool::new(false),
            });
            opened.push(Entry {
                info,
                pid,
                managed,
                log: BatteryLog::open(self.data_dir.join(file)),
                battery: None,
            });
        }
        // announced once every slot has been asked, so a client's first call doesn't queue behind the probe
        let added: Vec<_> = opened.iter().map(|e| e.info.clone()).collect();
        {
            let mut state = self.state.lock().unwrap();
            if state.ghub_running {
                // G HUB started during the probe: let go without a word, as `check_ghub` does
                return;
            }
            state.devices.extend(opened);
        }
        for device in added {
            info!(id = %device.id.0, name = %device.name, "device added");
            self.emit(Event::DeviceAdded { device });
        }
    }

    /// An IPC error for `e`. A failed connection marks its receiver for closing and asks for a rescan.
    fn failed(&self, id: &DeviceId, e: HidppError) -> ErrorObjectOwned {
        let code = match &e {
            HidppError::Refused(_) | HidppError::NoFeature(_) => ErrorCode::Refused,
            HidppError::Protocol(_) => ErrorCode::Hidpp,
            HidppError::DeviceOffline | HidppError::Timeout => ErrorCode::DeviceOffline,
            HidppError::Disconnected => {
                let mut state = self.state.lock().unwrap();
                if let Some(e) = state.devices.iter().find(|e| e.info.id == *id) {
                    let pid = e.pid;
                    state.failed.insert(pid);
                }
                drop(state);
                self.rescan.notify_one();
                ErrorCode::DeviceOffline
            }
            HidppError::Io(_) => ErrorCode::Internal,
        };
        code.error(e.to_string())
    }

    /// `b` with `percent` from G HUB's curve for the model, else from the curve learned from the
    /// device's log. Only while discharging: the voltage reads high while charging.
    fn with_percent(&self, id: &DeviceId, mut b: Battery) -> Battery {
        if b.status != ChargeStatus::Discharging {
            return b;
        }
        // copied out so the curve is worked out with the lock released
        let found = (self.state.lock().unwrap().devices.iter())
            .find(|e| e.info.id == *id)
            .map(|e| (e.pid, e.log.samples.clone()));
        let Some((pid, samples)) = found else {
            return b;
        };
        let ghub = RECEIVERS
            .iter()
            .find(|r| r.0 == pid)
            .and_then(|r| (self.curves)(r.1));
        let curve = ghub.or_else(|| battery_log::learned_curve(&samples));
        b.percent = curve.map(|c| c.percent(b.millivolts));
        b
    }

    /// Reads, logs and announces every battery.
    async fn poll_battery(&self) {
        let devices: Vec<_> = (self.state.lock().unwrap().devices.iter())
            .filter(|e| e.info.capabilities.battery)
            .map(|e| (e.info.id.clone(), e.managed.clone()))
            .collect();
        for (id, d) in devices {
            let b = match d.device.battery().await {
                Ok(b) => self.with_percent(&id, b),
                Err(e) => {
                    debug!(id = %id.0, error = %e, "battery read failed");
                    self.failed(&id, e);
                    continue;
                }
            };
            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| d.as_secs());
            if let Some(e) =
                (self.state.lock().unwrap().devices.iter_mut()).find(|e| e.info.id == id)
            {
                e.log.record(now, &b);
                e.battery = Some(b.clone());
            }
            self.emit(Event::Battery { id, battery: b });
        }
    }
}

/// Turns MOUSE_BUTTON_SPY reports (`[mask u16 BE]`, bit n = G(n+1)) into `Buttons` events. Ends when
/// the connection closes.
async fn forward_buttons(
    mut notes: broadcast::Receiver<Notification>,
    index: u8,
    feature: u8,
    id: DeviceId,
    events: broadcast::Sender<Event>,
) {
    loop {
        let note = notes.recv().await;
        if let Ok(n) = &note {
            debug!(device = n.device, feature = n.feature_index, event = n.event, payload = ?&n.payload[..4], "notification");
        }
        match note {
            Ok(n) if n.device == index && n.feature_index == feature => {
                let mask = u16::from_be_bytes([n.payload[0], n.payload[1]]);
                let pressed = (0..16u8)
                    .filter(|b| mask & (1 << b) != 0)
                    .map(|b| b + 1)
                    .collect();
                let _ = events.send(Event::Buttons {
                    id: id.clone(),
                    pressed,
                });
            }
            Ok(_) | Err(RecvError::Lagged(_)) => {}
            Err(RecvError::Closed) => return,
        }
    }
}

/// Passes on the link changes of the device at `index` as `id`'s. Ends when the connection closes.
async fn forward_links(
    mut links: broadcast::Receiver<(u8, bool)>,
    index: u8,
    id: DeviceId,
    out: broadcast::Sender<(DeviceId, bool)>,
) {
    loop {
        match links.recv().await {
            Ok((device, up)) if device == index => {
                info!(id = %id.0, up, "link changed");
                let _ = out.send((id.clone(), up));
            }
            Ok(_) | Err(RecvError::Lagged(_)) => {}
            Err(RecvError::Closed) => return,
        }
    }
}

/// Finds nothing: for `--no-hid` and non-default instances.
pub struct NoDevices;

impl Opener for NoDevices {
    fn processes(&self) -> Vec<String> {
        Vec::new()
    }

    fn open_receivers(&self) -> BoxFuture<'_, Vec<(u16, Arc<Connection>)>> {
        Box::pin(async { Vec::new() })
    }

    fn changes(&self) -> BoxStream<'static, ()> {
        Box::pin(futures_lite::stream::pending())
    }
}

/// The real devices, through async-hid, and the real process list.
#[derive(Default)]
pub struct HidOpener(HidBackend);

impl Opener for HidOpener {
    fn processes(&self) -> Vec<String> {
        #[cfg(windows)]
        return crate::procs_win::names();
        #[cfg(not(windows))]
        Vec::new()
    }

    fn open_receivers(&self) -> BoxFuture<'_, Vec<(u16, Arc<Connection>)>> {
        Box::pin(async move {
            let devices: Vec<async_hid::Device> = match self.0.enumerate().await {
                Ok(found) => found.collect().await,
                Err(error) => {
                    warn!(%error, "listing HID devices failed");
                    return Vec::new();
                }
            };
            let mut pids: Vec<u16> = (devices.iter())
                .filter(|d| {
                    d.vendor_id == LOGITECH
                        && d.usage_page == HIDPP_PAGE
                        && d.usage_id == HIDPP_LONG
                })
                .map(|d| d.product_id)
                .collect();
            pids.sort_unstable();
            pids.dedup();
            let mut open = Vec::new();
            for pid in pids {
                match transport::open_receiver(&self.0, LOGITECH, pid).await {
                    Ok((long, short, write)) => {
                        open.push((pid, Arc::new(Connection::spawn(long, short, write))));
                    }
                    Err(error) => warn!(pid, %error, "could not open a HID++ device"),
                }
            }
            open
        })
    }

    fn changes(&self) -> BoxStream<'static, ()> {
        match self.0.watch() {
            Ok(events) => Box::pin(events.map(|_| ())),
            Err(error) => {
                warn!(%error, "cannot watch for HID devices; plugging one in needs a daemon restart");
                Box::pin(futures_lite::stream::pending())
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod testing {
    use tavo_hidpp::fake::{Collection, FakeControl};
    use tavo_hidpp::fixtures::{Exchange, g502_then};
    use tavo_hidpp::frame;

    use super::*;

    pub const PID: u16 = 0xC539;

    /// Hands out fixed receivers and process names; tests change them.
    #[derive(Default)]
    pub struct FakeOpener {
        pub processes: Mutex<Vec<String>>,
        pub receivers: Mutex<Vec<(u16, Arc<Connection>)>>,
        /// Each `notify_one` is a HID change, which makes the manager rescan.
        pub changed: Arc<tokio::sync::Notify>,
    }

    impl Opener for FakeOpener {
        fn processes(&self) -> Vec<String> {
            self.processes.lock().unwrap().clone()
        }

        fn open_receivers(&self) -> BoxFuture<'_, Vec<(u16, Arc<Connection>)>> {
            let receivers = self.receivers.lock().unwrap().clone();
            Box::pin(async move { receivers })
        }

        fn changes(&self) -> BoxStream<'static, ()> {
            let changed = self.changed.clone();
            Box::pin(futures_lite::stream::unfold(changed, |c| async move {
                c.notified().await;
                Some(((), c))
            }))
        }
    }

    /// The fixture mouse's id: slot 1 of receiver C539.
    pub fn id() -> DeviceId {
        DeviceId::new(LOGITECH, PID, 1)
    }

    /// Receiver C539 with the G502 fixture in slot 1, slots 2-6 empty, then `more`.
    pub fn g502_opener(more: Vec<Exchange>) -> (Arc<FakeOpener>, FakeControl) {
        let mut script: Vec<Exchange> = (2..=6).map(empty_slot).collect();
        script.extend(more);
        let (long, short, write, ctl) = g502_then(script);
        let opener = FakeOpener::default();
        let conn = Arc::new(Connection::spawn(long, short, write));
        opener.receivers.lock().unwrap().push((PID, conn));
        (Arc::new(opener), ctl)
    }

    /// The receiver's answer for an empty slot: a short "device offline" error.
    pub fn empty_slot(index: u8) -> Exchange {
        let ping = frame::request(index, 0, 1, &[0, 0, 0x5A]);
        let offline = vec![0x10, index, 0x8F, 0x00, 0x1B, 0x09, 0x00];
        (ping[..7].to_vec(), vec![(Collection::Short, offline)])
    }

    /// A manager over `opener` with its files in a fresh folder and no G HUB curve, and its events.
    pub fn start(
        opener: Arc<FakeOpener>,
    ) -> (DeviceManager, broadcast::Receiver<Event>, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let (events, rx) = broadcast::channel(64);
        let manager =
            DeviceManager::start(opener, events, &Paths::for_dir(dir.path().into()), |_| None);
        (manager, rx, dir)
    }

    /// The next event that `want` accepts.
    pub async fn next(rx: &mut broadcast::Receiver<Event>, want: impl Fn(&Event) -> bool) -> Event {
        let wait = async {
            loop {
                let event = rx.recv().await.expect("event channel open");
                if want(&event) {
                    return event;
                }
            }
        };
        tokio::time::timeout(Duration::from_secs(30), wait)
            .await
            .expect("no such event in time")
    }

    pub fn added(e: &Event) -> bool {
        matches!(e, Event::DeviceAdded { .. })
    }
}

#[cfg(test)]
mod tests {
    use tavo_hidpp::fixtures::{profiles_descr, reply};
    use tavo_hidpp::frame;

    use super::testing::*;
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn ghub_appearing_closes_devices() {
        let (opener, _ctl) = g502_opener(vec![]);
        let (manager, mut rx, _dir) = start(opener.clone());
        next(&mut rx, added).await;
        assert_eq!(manager.list().devices.len(), 1);

        opener
            .processes
            .lock()
            .unwrap()
            .push("lghub_agent.exe".into());
        let changed = tokio::time::Instant::now();
        let removed = next(&mut rx, |e| matches!(e, Event::DeviceRemoved { .. })).await;
        assert_eq!(removed, Event::DeviceRemoved { id: id() });
        let ghub = next(&mut rx, |e| matches!(e, Event::GhubRunning { .. })).await;
        assert_eq!(ghub, Event::GhubRunning { running: true });
        assert!(changed.elapsed() <= GHUB_CHECK, "{:?}", changed.elapsed());
        let list = manager.list();
        assert!(list.ghub_running && list.devices.is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn keyboard_is_left_alone() {
        // a keyboard in host mode on the receiver: never mode-switched, never listed
        let (long, short, write, ctl) = tavo_hidpp::fixtures::g502_as(
            tavo_hidpp::fixtures::KEYBOARD,
            (2..=6).map(empty_slot).collect(),
        );
        let opener = FakeOpener::default();
        let conn = Arc::new(Connection::spawn(long, short, write));
        opener.receivers.lock().unwrap().push((PID, conn));
        let (manager, _rx, _dir) = start(Arc::new(opener));
        let last_slot = frame::request(6, 0, 1, &[0, 0, 0x5A]).to_vec();
        let probed = async {
            while !ctl.writes().contains(&last_slot) {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        };
        tokio::time::timeout(Duration::from_secs(30), probed)
            .await
            .expect("slots probed");
        tokio::time::sleep(Duration::from_millis(10)).await;
        assert!(manager.list().devices.is_empty());
        assert!(
            ctl.writes().iter().all(|w| w[2] != 0x09),
            "touched onboard profiles"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn empty_list_asks_for_rescan() {
        let (opener, _ctl) = g502_opener(vec![]);
        // the mouse is asleep at start: no receiver to find
        let receiver = opener.receivers.lock().unwrap().pop().unwrap();
        let (manager, mut rx, _dir) = start(opener.clone());
        tokio::time::sleep(Duration::from_millis(1)).await;
        assert!(manager.list().devices.is_empty());

        opener.receivers.lock().unwrap().push(receiver);
        assert!(manager.list().devices.is_empty());
        next(&mut rx, added).await;
        assert_eq!(manager.list().devices.len(), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn unplug_removes_device() {
        let (opener, ctl) = g502_opener(vec![]);
        let (manager, mut rx, _dir) = start(opener);
        next(&mut rx, added).await;

        ctl.unplug();
        let error = manager
            .call(&id(), |d| async move { d.device.dpi().await })
            .await
            .unwrap_err();
        assert_eq!(error.code(), ErrorCode::DeviceOffline.code());
        let removed = next(&mut rx, |e| matches!(e, Event::DeviceRemoved { .. })).await;
        assert_eq!(removed, Event::DeviceRemoved { id: id() });
        assert!(manager.list().devices.is_empty());
    }

    /// A mouse left on an on-board slot goes back to slot 1 after onboard mode (the mouse refuses
    /// setCurrentProfile in host mode); one on slot 1 is not asked to select it again.
    #[tokio::test(start_paused = true)]
    async fn shutdown_restores_slot_1_only_when_moved() {
        for moved in [false, true] {
            let mut script = vec![
                reply(0x0A, 2, &[], &[]),
                profiles_descr(),
                reply(0x0A, 4, &[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11], &[]),
                reply(0x09, 1, &[1], &[]),
            ];
            if moved {
                script.push(reply(0x09, 3, &[0, 1], &[]));
            }
            let (opener, ctl) = g502_opener(script);
            let (manager, mut rx, _dir) = start(opener);
            next(&mut rx, added).await;
            let d = manager.get(&id()).unwrap();
            d.slot_moved.store(moved, Ordering::SeqCst);
            manager.shutdown().await;

            let slot1 = frame::request(1, 0x09, 3, &[0, 1]).to_vec();
            // spy off, the factory remap table (11 buttons), onboard mode, then slot 1 if moved
            let mut want = vec![
                frame::request(1, 0x0A, 2, &[]).to_vec(),
                frame::request(1, 0x09, 0, &[]).to_vec(),
                frame::request(1, 0x0A, 4, &[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11]).to_vec(),
                frame::request(1, 0x09, 1, &[1]).to_vec(),
            ];
            if moved {
                want.push(slot1.clone());
            }
            let writes = ctl.writes();
            assert!(writes.ends_with(&want), "moved {moved}: {writes:02x?}");
            assert_eq!(writes.contains(&slot1), moved);
        }
    }
}
