//! The real connection to `tavod`: a thread with its own tokio runtime.
//!
//! One loop, one thing at a time: a request is sent, the state it may have changed is fetched and
//! reported, and only then is the request answered. Only the first attempt, and one the user asked
//! to start, may start the daemon.

use std::collections::BTreeMap;
use std::io;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};
use tavo_core::PRODUCT_NAME;

use jsonrpsee::core::ClientError;
use jsonrpsee::core::client::Subscription;
use tavo_core::config::{ActiveReason, Edit, ProfileId, Sourced, model_key};
use tavo_core::{DeviceId, Lighting};
use tavo_ipc::autostart::{autostart_task_exists, set_autostart};
use tavo_ipc::lifecycle::{
    CompatError, StartOptions, connect_or_start, daemon_exe, ensure_compatible,
};
use tavo_ipc::{
    Client, ConfigStatus, ConnectError, DeviceEntry, DevicesReply, ErrorCode, Event, HistoryStatus,
    Instance, Paths, ProfileReply, ProfilesReply, SaveReply, TavoApiClient as _, Topic,
};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::time::Instant;

use super::Connection;
use crate::protocol::{
    Backup, BatteryReading, DeviceKind, DeviceState, Effect, Envelope, Game, GhubState, Inbound,
    LinkStatus, Presence, ProfileDetail, Profiles, Reply, Request, RequestError, RunningApp,
    Update, ZoneLighting,
};

/// How long after an attempt the next one is made.
const RETRY: Duration = Duration::from_secs(1);
const LOST: &str = concat!(
    "Lost connection to the ",
    tavo_core::product_name!(),
    " daemon"
);
const STOPPED: &str = concat!("The ", tavo_core::product_name!(), " daemon was stopped");

/// Start with Windows, passed in so tests change nothing.
#[derive(Clone, Copy)]
struct Autostart {
    /// Asks for administrator permission, so it can take as long as the user does.
    set: fn(bool) -> io::Result<()>,
    exists: fn() -> bool,
}

/// The task runs the default instance's daemon, so only that instance's window may change it.
fn autostart_for(instance: &Instance, autostart: Autostart) -> Option<Autostart> {
    instance.is_default().then_some(autostart)
}

/// How the loop reaches a daemon.
trait Connector {
    type Daemon: Daemon;

    /// Connects, checks the protocol and subscribes. Only with `start` may it start the daemon.
    /// The error is the link to report.
    async fn connect(&mut self, start: bool) -> Result<Self::Daemon, LinkStatus>;
}

/// The daemon calls the window makes.
trait Daemon {
    /// The next event; `None` once the subscription has ended.
    async fn event(&mut self) -> Option<Event>;
    /// Subscribes again; `false` if the connection is gone.
    async fn resubscribe(&mut self) -> bool;
    fn connected(&self) -> bool;
    async fn devices(&self) -> Result<DevicesReply, RequestError>;
    async fn dpi(&self, id: DeviceId) -> Result<u16, RequestError>;
    async fn profiles(&self) -> Result<ProfilesReply, RequestError>;
    async fn profile(&self, id: ProfileId) -> Result<ProfileReply, RequestError>;
    async fn problems(&self) -> Result<ConfigStatus, RequestError>;
    async fn use_profile(&self, id: ProfileId) -> Result<(), RequestError>;
    async fn edit(&self, edit: Edit) -> Result<(), RequestError>;
    async fn undo(&self) -> Result<Option<String>, RequestError>;
    async fn redo(&self) -> Result<Option<String>, RequestError>;
    /// Writes flash.
    async fn save(&self, id: ProfileId) -> Result<SaveReply, RequestError>;
    async fn shutdown(&self) -> Result<(), RequestError>;
    async fn backups(&self) -> Result<Vec<Backup>, RequestError>;
    async fn restore(&self, name: String) -> Result<(), RequestError>;
    async fn reset_battery_history(&self, id: DeviceId) -> Result<(), RequestError>;
    async fn diagnostics(&self) -> Result<String, RequestError>;
    async fn running_apps(&self) -> Result<Vec<RunningApp>, RequestError>;
    async fn scan_games(&self) -> Result<Vec<Game>, RequestError>;
    async fn quit_ghub(&self) -> Result<(), RequestError>;
    async fn button_test(&self, id: DeviceId, on: bool) -> Result<(), RequestError>;
}

/// Connects to `instance`'s daemon, starting it if it isn't running, and follows it from a
/// thread of its own until the window drops the connection.
pub fn connect(instance: Instance, cx: &mut gpui_kit::App) -> Connection {
    let (outbound, requests) = unbounded_channel();
    let (out, inbound) = unbounded_channel();
    let (config_dir, heard) = tokio::sync::oneshot::channel::<String>();
    // Themes live in the daemon's config folder, which only the daemon names.
    cx.spawn(async move |cx| {
        if let Ok(dir) = heard.await {
            cx.update(|cx| crate::theme::watch(PathBuf::from(dir).join("themes"), cx));
        }
    })
    .detach();
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build();
        match runtime {
            Ok(runtime) => {
                let pipe = Pipe { instance };
                let config_dir = Some(config_dir);
                let autostart = autostart_for(&pipe.instance, WINDOWS);
                runtime.block_on(run(pipe, autostart, requests, out, config_dir));
            }
            // Dropping the channels reads as a stopped daemon.
            Err(error) => tracing::error!(%error, "could not start the connection's runtime"),
        }
    });
    Connection { outbound, inbound }
}

type ConfigDir = Option<tokio::sync::oneshot::Sender<String>>;

fn send(out: &UnboundedSender<Inbound>, message: Inbound) {
    // Fails only once the window is gone, and then the requests close too.
    let _ = out.send(message);
}

fn update(out: &UnboundedSender<Inbound>, update: Update) {
    send(out, Inbound::Update(update));
}

fn reply(out: &UnboundedSender<Inbound>, id: u64, result: Result<Reply, RequestError>) {
    send(out, Inbound::Reply { id, result });
}

/// Answers a request there is no daemon for. Nothing is kept to be sent later. `Some` asks for an
/// attempt now: `true` for one that may start the daemon.
fn offline(envelope: Envelope, out: &UnboundedSender<Inbound>) -> Option<bool> {
    let (result, attempt) = match envelope.request {
        Request::StartDaemon => (Ok(Reply::Done), Some(true)),
        Request::Rescan => (Ok(Reply::Done), Some(false)),
        _ => {
            let error = RequestError {
                message: format!("Not connected to the {PRODUCT_NAME} daemon"),
                code: Some(ErrorCode::NotAvailable.code()),
            };
            (Err(error), None)
        }
    };
    reply(out, envelope.id, result);
    attempt
}

/// Why serving a daemon ended.
enum End {
    /// The window dropped the connection.
    Closed,
    /// The daemon is gone; `Link(Stopped)` has been sent.
    Lost,
}

async fn run<C: Connector>(
    mut connector: C,
    autostart: Option<Autostart>,
    mut requests: UnboundedReceiver<Envelope>,
    out: UnboundedSender<Inbound>,
    mut config_dir: ConfigDir,
) {
    let mut start = true;
    // Whether this attempt's failure is news: the first one, or one the user asked for. A
    // background retry keeps the reason already shown.
    let mut asked = true;
    // Whether to retry in the background; not against a daemon of the wrong version.
    let mut retry = true;
    loop {
        // Set by a "Start" pressed while this attempt is under way.
        let mut start_again = false;
        let result = {
            let attempt = connector.connect(start);
            tokio::pin!(attempt);
            loop {
                tokio::select! {
                    result = &mut attempt => break result,
                    envelope = requests.recv() => {
                        let Some(envelope) = envelope else { return };
                        start_again |= offline(envelope, &out) == Some(true);
                    }
                }
            }
        };
        match result {
            Ok(daemon) => {
                // Asked of a daemon that wasn't there: never sent on.
                while let Ok(envelope) = requests.try_recv() {
                    offline(envelope, &out);
                }
                match serve(daemon, autostart, &mut requests, &out, &mut config_dir).await {
                    End::Closed => return,
                    End::Lost => {
                        while let Ok(envelope) = requests.try_recv() {
                            offline(envelope, &out);
                        }
                        retry = true;
                    }
                }
            }
            Err(link) => {
                tracing::debug!(?link, "could not connect");
                let incompatible = matches!(link, LinkStatus::Incompatible { .. });
                if asked || incompatible {
                    tracing::info!(?link, "not connected");
                    retry = !incompatible;
                    send(&out, Inbound::Link(link));
                }
                if start_again && !start {
                    send(&out, Inbound::Link(LinkStatus::Connecting));
                    (start, asked) = (true, true);
                    continue;
                }
            }
        }
        // One deadline per wait: requests coming in don't push it back.
        let deadline = Instant::now() + RETRY;
        (start, asked) = loop {
            tokio::select! {
                () = tokio::time::sleep_until(deadline), if retry => break (false, false),
                envelope = requests.recv() => {
                    let Some(envelope) = envelope else { return };
                    if let Some(start) = offline(envelope, &out) {
                        if start {
                            send(&out, Inbound::Link(LinkStatus::Connecting));
                        }
                        break (start, true);
                    }
                }
            }
        };
    }
}

fn lost(out: &UnboundedSender<Inbound>) {
    tracing::info!("lost the daemon");
    let reason = STOPPED.into();
    send(out, Inbound::Link(LinkStatus::Stopped { reason }));
}

async fn serve(
    mut daemon: impl Daemon,
    autostart: Option<Autostart>,
    requests: &mut UnboundedReceiver<Envelope>,
    out: &UnboundedSender<Inbound>,
    config_dir: &mut ConfigDir,
) -> End {
    let mut mirror = Mirror::default();
    // Everything first, so the window never draws a connection with nothing in it.
    mirror.refresh_all(&daemon, out).await;
    if !daemon.connected() {
        lost(out);
        return End::Lost;
    }
    match autostart {
        // Reads the task list, off this thread; it changes nothing.
        Some(autostart) => {
            if let Ok(on) = tokio::task::spawn_blocking(autostart.exists).await {
                update(out, Update::Autostart(Some(on)));
            }
        }
        None => update(out, Update::Autostart(None)),
    }
    if let Some(dir) = mirror.config_dir.take()
        && let Some(heard) = config_dir.take()
    {
        // Fails only once the window is gone.
        let _ = heard.send(dir);
    }
    send(out, Inbound::Link(LinkStatus::Connected));
    tracing::info!("connected");
    loop {
        tokio::select! {
            event = daemon.event() => match event {
                Some(event) => mirror.event(&daemon, event, out).await,
                None if daemon.resubscribe().await => mirror.refresh_all(&daemon, out).await,
                None => {
                    lost(out);
                    return End::Lost;
                }
            },
            envelope = requests.recv() => {
                let Some(Envelope { id, request }) = envelope else {
                    return End::Closed;
                };
                if let Request::SetAutostart(on) = request {
                    match autostart {
                        Some(autostart) => set_start_with_windows(autostart, on, id, out.clone()),
                        None => reply(out, id, Err(not_default())),
                    }
                    continue;
                }
                let result = mirror.handle(&daemon, request, out).await;
                let gone = !daemon.connected();
                // A failure is told from the lost link, so that goes first; after a request that
                // did what it asked (quitting the daemon), the answer does.
                if gone && result.is_err() {
                    lost(out);
                }
                let done = result.is_ok();
                reply(out, id, result);
                if gone {
                    if done {
                        lost(out);
                    }
                    return End::Lost;
                }
            }
        }
    }
}

fn not_default() -> RequestError {
    RequestError {
        message: "Only the default instance starts with Windows".into(),
        code: Some(ErrorCode::NotAvailable.code()),
    }
}

/// On a thread of its own: it waits for the user at the UAC prompt, and events keep coming.
fn set_start_with_windows(autostart: Autostart, on: bool, id: u64, out: UnboundedSender<Inbound>) {
    std::thread::spawn(move || {
        let result = (autostart.set)(on);
        // Whatever happened, the switch shows what the system holds now.
        update(&out, Update::Autostart(Some((autostart.exists)())));
        let result = result.map(|()| Reply::Done).map_err(|error| {
            tracing::warn!(%error, "could not change autostart");
            RequestError {
                message: error.to_string(),
                code: Some(ErrorCode::Internal.code()),
            }
        });
        reply(&out, id, result);
    });
}

/// What has been heard of the devices, which events change a part of.
#[derive(Default)]
struct Mirror {
    devices: Vec<DeviceState>,
    config_dir: Option<String>,
    /// As the last device list said.
    ghub_running: bool,
    /// The app behind the active profile, which only the event says.
    active_app: Option<String>,
}

impl Mirror {
    /// Takes in a listed device, keeping what events said of it.
    fn upsert(&mut self, entry: DeviceEntry) {
        let DeviceEntry {
            info,
            kind,
            presence,
        } = entry;
        match self.devices.iter_mut().find(|d| d.info.id == info.id) {
            Some(device) => {
                (device.info, device.kind, device.presence) = (info, kind, presence);
            }
            None => self.devices.push(DeviceState {
                info,
                kind,
                presence,
                battery: None,
                dpi: None,
            }),
        }
    }

    async fn refresh_dpi(&mut self, daemon: &impl Daemon) {
        for device in &mut self.devices {
            // a sleeping mouse would only hold up the loop
            if device.kind == DeviceKind::Mouse && device.presence == Presence::Connected {
                device.dpi = daemon.dpi(device.info.id.clone()).await.ok();
            }
        }
    }

    fn report_devices(&self, out: &UnboundedSender<Inbound>) {
        update(out, Update::Devices(self.devices.clone()));
    }

    async fn refresh_devices(
        &mut self,
        daemon: &impl Daemon,
        out: &UnboundedSender<Inbound>,
    ) -> Result<(), RequestError> {
        let reply = daemon.devices().await?;
        self.devices
            .retain(|d| reply.devices.iter().any(|new| new.info.id == d.info.id));
        for entry in reply.devices {
            self.upsert(entry);
        }
        self.refresh_dpi(daemon).await;
        self.report_devices(out);
        self.ghub_running = reply.ghub_running;
        let ghub = ghub(reply.ghub_running, reply.ghub_restarted);
        update(out, Update::Ghub(ghub));
        Ok(())
    }

    async fn refresh_profiles(&self, daemon: &impl Daemon, out: &UnboundedSender<Inbound>) {
        let mouse = self.devices.iter().find(|d| d.kind == DeviceKind::Mouse);
        let mouse = mouse.map(|d| model_key(&d.info.name));
        match profiles(daemon, mouse.as_deref()).await {
            Ok((mut profiles, history)) => {
                if profiles.active.reason == ActiveReason::App {
                    profiles.active_app.clone_from(&self.active_app);
                }
                update(out, Update::Profiles(Box::new(profiles)));
                update(out, Update::History(history));
            }
            Err(error) => tracing::warn!(error = %error.message, "could not read the profiles"),
        }
    }

    async fn refresh_config(&mut self, daemon: &impl Daemon, out: &UnboundedSender<Inbound>) {
        self.refresh_profiles(daemon, out).await;
        match daemon.problems().await {
            Ok(status) => {
                self.config_dir = Some(status.config_dir.clone());
                update(out, Update::Config(status));
            }
            Err(error) => tracing::warn!(error = %error.message, "could not read the problems"),
        }
    }

    async fn refresh_all(&mut self, daemon: &impl Daemon, out: &UnboundedSender<Inbound>) {
        if let Err(error) = self.refresh_devices(daemon, out).await {
            tracing::warn!(error = %error.message, "could not list the devices");
        }
        self.refresh_config(daemon, out).await;
    }

    async fn event(&mut self, daemon: &impl Daemon, event: Event, out: &UnboundedSender<Inbound>) {
        match event {
            // the list says what it is and whether it can be reached
            Event::DeviceAdded { .. } | Event::DeviceRemoved { .. } | Event::Presence { .. } => {
                if let Err(error) = self.refresh_devices(daemon, out).await {
                    tracing::warn!(error = %error.message, "could not list the devices");
                }
            }
            Event::Dpi { id, dpi } => {
                if let Some(device) = self.devices.iter_mut().find(|d| d.info.id == id) {
                    device.dpi = Some(dpi);
                    self.report_devices(out);
                }
            }
            Event::WriteFailed { what, .. } => {
                let text = format!("Couldn't apply {what}: the mouse didn't take it");
                update(out, Update::WriteFailed(text));
            }
            Event::GhubRunning { running, restarted } => {
                self.ghub_running = running;
                update(out, Update::Ghub(ghub(running, restarted)));
            }
            Event::Battery {
                id,
                battery,
                read_at,
            } => {
                if let Some(device) = self.devices.iter_mut().find(|d| d.info.id == id) {
                    device.battery = Some(BatteryReading { battery, read_at });
                    self.report_devices(out);
                }
            }
            Event::Buttons { id, pressed } => {
                let at = SystemTime::now();
                update(out, Update::Buttons { id, pressed, at });
            }
            Event::Macro { .. } => {}
            Event::ActiveProfile { app, .. } => {
                self.active_app = app;
                self.refresh_profiles(daemon, out).await;
                self.refresh_dpi(daemon).await;
                self.report_devices(out);
            }
            Event::ConfigProblems { status } => {
                update(out, Update::Config(status));
                self.refresh_profiles(daemon, out).await;
            }
            Event::ConfigChanged => self.refresh_profiles(daemon, out).await,
            Event::History { status } => update(out, Update::History(status)),
        }
    }

    async fn handle(
        &mut self,
        daemon: &impl Daemon,
        request: Request,
        out: &UnboundedSender<Inbound>,
    ) -> Result<Reply, RequestError> {
        let done = |()| Reply::Done;
        let result = match request {
            Request::UseProfile(id) => daemon.use_profile(id).await.map(done),
            Request::Edit(edit) => daemon.edit(edit).await.map(done),
            Request::Undo => daemon.undo().await.map(Reply::Stepped),
            Request::Redo => daemon.redo().await.map(Reply::Stepped),
            Request::SaveToMouse(id) => daemon.save(id).await.map(Reply::Saved),
            Request::RestoreBackup(name) => daemon.restore(name).await.map(done),
            // These change nothing the window mirrors.
            Request::RunningApps => return daemon.running_apps().await.map(Reply::Apps),
            Request::ScanGames => return daemon.scan_games().await.map(Reply::Games),
            Request::Backups => return daemon.backups().await.map(Reply::Backups),
            Request::Diagnostics => return daemon.diagnostics().await.map(Reply::Report),
            Request::ResetBatteryHistory(id) => {
                return daemon.reset_battery_history(id).await.map(done);
            }
            Request::ShutdownDaemon => {
                return match daemon.shutdown().await {
                    // Gone before it could answer, which is what was asked.
                    Err(error) if error.code.is_none() && !daemon.connected() => Ok(Reply::Done),
                    result => result.map(done),
                };
            }
            Request::Rescan => {
                return self.refresh_devices(daemon, out).await.map(done);
            }
            Request::QuitGhub => {
                let result = daemon.quit_ghub().await.map(done);
                if daemon.connected() {
                    if let Err(error) = self.refresh_devices(daemon, out).await {
                        tracing::warn!(error = %error.message, "could not list the devices");
                    }
                    // The page says why, as long as G HUB is still there.
                    if let Err(error) = &result
                        && self.ghub_running
                    {
                        let why = error.message.clone();
                        update(out, Update::Ghub(GhubState::QuitFailed(why)));
                    }
                }
                return result;
            }
            Request::ButtonTest { id, on } => {
                return daemon.button_test(id, on).await.map(done);
            }
            // Already running.
            Request::StartDaemon => return Ok(Reply::Done),
            // Sent on a thread of its own, before this.
            Request::SetAutostart(_) => return Err(not_default()),
        };
        // Whether or not it took, what holds now goes before the answer.
        if daemon.connected() {
            self.refresh_config(daemon, out).await;
        }
        result
    }
}

fn ghub(running: bool, restarted: bool) -> GhubState {
    match (running, restarted) {
        (true, true) => GhubState::Restarted,
        (true, false) => GhubState::Running,
        (false, _) => GhubState::NotRunning,
    }
}

/// `profiles.list`, every profile in full, and the history the list came with.
async fn profiles(
    daemon: &impl Daemon,
    mouse: Option<&str>,
) -> Result<(Profiles, HistoryStatus), RequestError> {
    let reply = daemon.profiles().await?;
    let mut details = BTreeMap::new();
    for summary in &reply.profiles {
        match daemon.profile(summary.id.clone()).await {
            Ok(profile) => {
                let mut detail = detail(profile, mouse);
                detail.running_apps.clone_from(&summary.running_apps);
                details.insert(summary.id.clone(), detail);
            }
            // Deleted since it was listed.
            Err(error) if error.code == Some(ErrorCode::Refused.code()) => {}
            Err(error) => return Err(error),
        }
    }
    let profiles = Profiles {
        list: reply.profiles,
        active: reply.active,
        active_app: None,
        settings: reply.settings,
        details,
    };
    Ok((profiles, reply.history))
}

/// One profile as the pages read it, but for `running_apps`, which the list has. `mouse` is the
/// connected mouse's model key, which edits go to.
fn detail(reply: ProfileReply, mouse: Option<&str>) -> ProfileDetail {
    let mut mice: Vec<_> = reply.unlocked_lighting.iter().collect();
    // The connected mouse's last, so its zones win over another model's of the same name.
    mice.sort_by_key(|(key, _)| Some(key.as_str()) == mouse);
    // Only the connected mouse's disable counts; with none connected, any model's.
    let lighting_off = (mice.iter().rev())
        .filter(|(key, _)| mouse.is_none_or(|mouse| key.as_str() == mouse))
        .find_map(|(_, settings)| settings.off.clone());
    let lighting = (mice.into_iter())
        .flat_map(|(_, settings)| &settings.zones)
        .map(|(zone, set)| {
            let (effect, rgb, period_ms, brightness) = match set.value {
                Lighting::Off => (Effect::Off, [0; 3], 0, 100),
                Lighting::Fixed { rgb, brightness } => (Effect::Fixed, rgb, 0, brightness),
                Lighting::Cycle {
                    period_ms,
                    brightness,
                } => (Effect::Cycle, [0; 3], period_ms, brightness),
                Lighting::Breathing {
                    rgb,
                    period_ms,
                    brightness,
                } => (Effect::Breathing, rgb, period_ms, brightness),
            };
            let value = ZoneLighting {
                effect,
                rgb,
                period_ms,
                brightness,
            };
            let from = set.from.clone();
            (zone.clone(), Sourced { value, from })
        })
        .collect();
    let saved_at = (reply.onboard.and_then(|o| o.saved_at))
        .map(|secs| SystemTime::UNIX_EPOCH + Duration::from_secs(secs));
    ProfileDetail {
        lighting,
        lighting_off,
        running_apps: Vec::new(),
        saved_at,
        reply,
    }
}

/// The scheduled task, which always runs the default instance's daemon.
const WINDOWS: Autostart = Autostart {
    set: |on| set_autostart(on, &daemon_exe(&StartOptions::default())),
    exists: autostart_task_exists,
};

/// The real daemon, over its pipe.
struct Pipe {
    instance: Instance,
}

impl Pipe {
    fn failed(&self, error: impl std::fmt::Display) -> LinkStatus {
        LinkStatus::Failed {
            error: error.to_string(),
            log_dir: Paths::for_instance(&self.instance)
                .map(|p| p.log_dir)
                .unwrap_or_default(),
        }
    }
}

impl Connector for Pipe {
    type Daemon = Rpc;

    async fn connect(&mut self, start: bool) -> Result<Rpc, LinkStatus> {
        let client = if start {
            let options = StartOptions::default();
            (connect_or_start(&self.instance, &options).await).map_err(|e| self.failed(e))?
        } else {
            let connected = tavo_ipc::connect(&self.instance).await;
            connected.map_err(|e| match e {
                ConnectError::NotRunning => LinkStatus::Stopped {
                    reason: format!("The {PRODUCT_NAME} daemon isn't running"),
                },
                e => self.failed(e),
            })?
        };
        match ensure_compatible(&client).await {
            Ok(_) => {}
            Err(CompatError::Incompatible(e)) => {
                return Err(LinkStatus::Incompatible { daemon: e.daemon });
            }
            Err(e) => return Err(self.failed(e)),
        }
        let events = subscribe(&client).await.map_err(|e| self.failed(e))?;
        Ok(Rpc { client, events })
    }
}

struct Rpc {
    client: Client,
    events: Subscription<Event>,
}

async fn subscribe(client: &Client) -> Result<Subscription<Event>, ClientError> {
    let topics = [
        Topic::Devices,
        Topic::Battery,
        Topic::Buttons,
        Topic::Profiles,
    ];
    client.subscribe_events(topics.to_vec()).await
}

/// The daemon's own error carries its code; anything else means no answer came.
fn call<T>(result: Result<T, ClientError>) -> Result<T, RequestError> {
    result.map_err(|error| match error {
        ClientError::Call(e) => RequestError {
            message: e.message().to_owned(),
            code: Some(e.code()),
        },
        error => {
            tracing::warn!(%error, "a call got no answer");
            let message = match error {
                ClientError::RequestTimeout => &format!("The {PRODUCT_NAME} daemon didn't answer"),
                _ => LOST,
            };
            RequestError {
                message: message.into(),
                code: None,
            }
        }
    })
}

impl Daemon for Rpc {
    async fn event(&mut self) -> Option<Event> {
        loop {
            match self.events.next().await? {
                Ok(event) => return Some(event),
                Err(error) => tracing::warn!(%error, "an event this window can't read"),
            }
        }
    }

    async fn resubscribe(&mut self) -> bool {
        match subscribe(&self.client).await {
            Ok(events) => {
                self.events = events;
                true
            }
            Err(_) => false,
        }
    }

    fn connected(&self) -> bool {
        self.client.is_connected()
    }

    async fn devices(&self) -> Result<DevicesReply, RequestError> {
        call(self.client.devices_list().await)
    }

    async fn dpi(&self, id: DeviceId) -> Result<u16, RequestError> {
        call(self.client.device_dpi(id).await)
    }

    async fn profiles(&self) -> Result<ProfilesReply, RequestError> {
        call(self.client.profiles_list().await)
    }

    async fn profile(&self, id: ProfileId) -> Result<ProfileReply, RequestError> {
        call(self.client.profile_get(id).await)
    }

    async fn problems(&self) -> Result<ConfigStatus, RequestError> {
        call(self.client.config_problems().await)
    }

    async fn use_profile(&self, id: ProfileId) -> Result<(), RequestError> {
        call(self.client.profile_use(id).await).map(drop)
    }

    async fn edit(&self, edit: Edit) -> Result<(), RequestError> {
        call(self.client.config_edit(edit).await)
    }

    async fn undo(&self) -> Result<Option<String>, RequestError> {
        call(self.client.config_undo().await)
    }

    async fn redo(&self) -> Result<Option<String>, RequestError> {
        call(self.client.config_redo().await)
    }

    async fn save(&self, id: ProfileId) -> Result<SaveReply, RequestError> {
        call(self.client.profile_save(id).await)
    }

    async fn shutdown(&self) -> Result<(), RequestError> {
        call(self.client.daemon_shutdown().await)
    }

    async fn backups(&self) -> Result<Vec<Backup>, RequestError> {
        call(self.client.config_backups().await)
    }

    async fn restore(&self, name: String) -> Result<(), RequestError> {
        call(self.client.config_restore(name).await).map(drop)
    }

    async fn reset_battery_history(&self, id: DeviceId) -> Result<(), RequestError> {
        call(self.client.device_reset_battery_history(id).await)
    }

    async fn diagnostics(&self) -> Result<String, RequestError> {
        call(self.client.daemon_diagnostics().await)
    }

    async fn running_apps(&self) -> Result<Vec<RunningApp>, RequestError> {
        call(self.client.apps_running().await)
    }

    async fn scan_games(&self) -> Result<Vec<Game>, RequestError> {
        call(self.client.games_scan().await)
    }

    async fn quit_ghub(&self) -> Result<(), RequestError> {
        call(self.client.ghub_quit().await)
    }

    async fn button_test(&self, id: DeviceId, on: bool) -> Result<(), RequestError> {
        call(self.client.device_button_test(id, on).await)
    }
}

#[cfg(test)]
#[path = "ipc_tests.rs"]
mod tests;
