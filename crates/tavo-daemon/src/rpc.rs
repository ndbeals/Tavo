//! The daemon's JSON-RPC API over the device manager.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Instant;

use jsonrpsee::core::server::TrySendError;
use jsonrpsee::core::{RpcResult, SubscriptionError, SubscriptionResult};
use jsonrpsee::types::ErrorObjectOwned;
use jsonrpsee::{Extensions, PendingSubscriptionSink, RpcModule};
use tavo_core::config::{ActiveProfile, Edit, ProfileId, ResolvedMouse, resolve};
use tavo_core::{Battery, DeviceId, Lighting, Mode};
use tavo_hidpp::HidppError;
use tavo_hidpp::feature_ids::MOUSE_BUTTON_SPY;
use tavo_ipc::transport::Peer;
use tavo_ipc::{
    Backup, ConfigStatus, DaemonInfo, DevicesReply, ErrorCode, Event, Game, TavoApiServer,
    MouseLighting, OnboardReply, OnboardState, OnboardStatus, PROTOCOL_VERSION, ProfileReply,
    ProfileSummary, ProfilesReply, RunningApp, SaveReply, Topic, openrpc_document,
};
use tokio::sync::broadcast::error::RecvError;
use tokio_util::sync::CancellationToken;

use crate::config::{Config, ConfigStore, EditError, StoreError};
use crate::config_edit::apply_edit;
use crate::devices::DeviceManager;
use crate::diagnostics;
use crate::games;
use crate::ghub::{self, Quitter};
use crate::onboard::{last_written, onboard_slots, save};
use crate::profiles::{ProfileEngine, config_problems};

/// Serves the IPC API; `shutdown` is cancelled by `daemon.shutdown`.
pub struct DaemonRpc {
    devices: DeviceManager,
    store: ConfigStore,
    engine: Arc<ProfileEngine>,
    quitter: Arc<Quitter>,
    started: Instant,
    shutdown: CancellationToken,
}

impl DaemonRpc {
    pub fn new(
        devices: DeviceManager,
        store: ConfigStore,
        engine: Arc<ProfileEngine>,
        quitter: Arc<Quitter>,
        shutdown: CancellationToken,
    ) -> DaemonRpc {
        DaemonRpc {
            devices,
            store,
            engine,
            quitter,
            started: Instant::now(),
            shutdown,
        }
    }
}

impl DaemonRpc {
    /// Each on-board profile's slot, its state (unknown until read) and when it was last saved.
    fn onboard(
        &self,
        config: &Config,
        status: &BTreeMap<ProfileId, OnboardState>,
    ) -> BTreeMap<ProfileId, OnboardStatus> {
        let sectors = self.engine.slot_sectors();
        let files: Vec<String> = (std::fs::read_dir(self.devices.backup_dir()).into_iter())
            .flatten()
            .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
            .collect();
        (onboard_slots(config).into_iter())
            .map(|(id, slot)| {
                let state = status.get(&id).copied().unwrap_or(OnboardState::Unknown);
                let sector = sectors.get(usize::from(slot) - 1);
                let saved_at = sector.and_then(|sector| last_written(&files, *sector));
                let status = OnboardStatus {
                    slot,
                    state,
                    saved_at,
                };
                (id, status)
            })
            .collect()
    }
}

#[jsonrpsee::core::async_trait]
impl TavoApiServer for DaemonRpc {
    async fn daemon_info(&self) -> RpcResult<DaemonInfo> {
        Ok(DaemonInfo {
            version: env!("CARGO_PKG_VERSION").to_owned(),
            protocol_version: PROTOCOL_VERSION.to_owned(),
            pid: std::process::id(),
            uptime_secs: self.started.elapsed().as_secs(),
            elevated: tavo_ipc::is_elevated(),
        })
    }

    async fn daemon_shutdown(&self) -> RpcResult<()> {
        self.shutdown.cancel();
        Ok(())
    }

    async fn devices_list(&self) -> RpcResult<DevicesReply> {
        Ok(self.devices.list())
    }

    async fn device_dpi(&self, id: DeviceId) -> RpcResult<u16> {
        (self.devices)
            .call(&id, |d| async move { d.device.dpi().await })
            .await
    }

    async fn device_set_dpi(&self, id: DeviceId, dpi: u16) -> RpcResult<u16> {
        self.devices.set_dpi(&id, dpi).await
    }

    async fn device_report_rate(&self, id: DeviceId) -> RpcResult<u16> {
        (self.devices)
            .call(&id, |d| async move { d.device.report_rate_hz().await })
            .await
    }

    async fn device_set_report_rate(&self, id: DeviceId, hz: u16) -> RpcResult<u16> {
        (self.devices)
            .call(&id, |d| async move {
                // the mouse rejects a rate change in onboard mode
                if d.device.mode().await? == Mode::Onboard {
                    d.device.set_mode(Mode::Host).await?;
                }
                d.device.set_report_rate(hz).await
            })
            .await
    }

    async fn device_mode(&self, id: DeviceId) -> RpcResult<Mode> {
        (self.devices)
            .call(&id, |d| async move { d.device.mode().await })
            .await
    }

    async fn device_set_mode(&self, id: DeviceId, mode: Mode) -> RpcResult<()> {
        (self.devices)
            .call(&id, |d| async move { d.device.set_mode(mode).await })
            .await
    }

    async fn device_set_lighting(
        &self,
        id: DeviceId,
        zone: u8,
        lighting: Lighting,
    ) -> RpcResult<()> {
        (self.devices)
            .call(&id, |d| async move {
                d.device.set_lighting(zone, lighting).await
            })
            .await
    }

    async fn device_battery(&self, id: DeviceId) -> RpcResult<Battery> {
        self.devices.battery(&id).await
    }

    async fn device_onboard_profile(
        &self,
        id: DeviceId,
        sector: Option<u16>,
    ) -> RpcResult<OnboardReply> {
        (self.devices)
            .call(&id, |d| async move {
                let directory = d.device.profile_directory().await?;
                let enabled = directory.iter().find(|slot| slot.enabled);
                let sector = sector
                    .or(enabled.map(|slot| slot.sector))
                    .ok_or_else(|| HidppError::Refused("no enabled profile".into()))?;
                let profile = d.device.onboard_profile(sector).await?;
                Ok(OnboardReply { directory, profile })
            })
            .await
    }

    async fn device_button_test(
        &self,
        ext: &Extensions,
        id: DeviceId,
        enabled: bool,
    ) -> RpcResult<()> {
        let on = match enabled {
            true => {
                (self.devices)
                    .call(&id, |d| async move {
                        match d.device.feature_index(MOUSE_BUTTON_SPY) {
                            Some(_) => Ok(()),
                            None => Err(HidppError::Refused(
                                "this mouse can't report its buttons".into(),
                            )),
                        }
                    })
                    .await?;
                // without it nothing would end the test if the client went away
                let peer = ext.get::<Peer>().cloned();
                Some(peer.ok_or_else(|| ErrorCode::Internal.error("no connection to follow"))?)
            }
            false => None,
        };
        (self.engine.button_test(&id, on)).map_err(|e| ErrorCode::Refused.error(e))
    }

    /// Button reporting is always on while the daemon has the mouse (the profile engine starts it
    /// with host mode), so this accepts the call and sends nothing.
    async fn device_spy(&self, _: &Extensions, _: DeviceId, _: bool) -> RpcResult<()> {
        Ok(())
    }

    async fn debug_macro_write(&self, id: DeviceId, sector: u16, body: Vec<u8>) -> RpcResult<()> {
        (self.devices)
            .call(&id, |d| async move {
                let mut flash = d.flash.lock().await;
                flash.write_macro(&d.device, sector, &body).await
            })
            .await
    }

    async fn debug_bind(&self, id: DeviceId, button: u8, binding: [u8; 4]) -> RpcResult<String> {
        (self.devices)
            .call(&id, |d| async move {
                let mut flash = d.flash.lock().await;
                let backup = flash.set_binding(&d.device, button, binding).await?;
                Ok(backup.display().to_string())
            })
            .await
    }

    async fn profiles_list(&self) -> RpcResult<ProfilesReply> {
        let config = self.store.config().borrow().clone();
        let onboard = self.onboard(&config, &self.engine.onboard_status());
        let profiles = (config.profiles.iter())
            .map(|(id, p)| ProfileSummary {
                id: id.clone(),
                name: p.name.clone(),
                parent: p.parent.clone(),
                standalone: p.standalone,
                apps: p.apps.clone(),
                running_apps: p.running_apps.clone(),
                auto_switch: p.auto_switch,
                onboard: onboard.get(id).copied(),
            })
            .collect();
        Ok(ProfilesReply {
            profiles,
            active: self.engine.active(),
            settings: config.settings.clone(),
            history: *self.store.history().borrow(),
        })
    }

    async fn profile_get(&self, id: ProfileId) -> RpcResult<ProfileReply> {
        let config = self.store.config().borrow().clone();
        if !config.profiles.contains_key(&id) {
            return Err(ErrorCode::Refused.error(format!("no profile {id}")));
        }
        // One view, so the tag and the diff come from the same pass.
        let (state, diffs) = self.engine.onboard_view();
        let lock = config.settings.app.lighting_lock.as_ref();
        let resolved = resolve(&config.profiles, &id, lock);
        let unlocked = resolve(&config.profiles, &id, None).mice;
        let lighting = |(mouse, m): (String, ResolvedMouse)| {
            let own = MouseLighting {
                zones: m.lighting,
                off: m.lighting_off,
            };
            (mouse, own)
        };
        Ok(ProfileReply {
            unlocked_lighting: unlocked.into_iter().map(lighting).collect(),
            routes: self.engine.routes(&resolved),
            mouse_defaults: self.engine.mouse_defaults(),
            factory_defaults: self.engine.factory_defaults(),
            onboard: self.onboard(&config, &state).remove(&id),
            onboard_diff: diffs.get(&id).cloned(),
            resolved,
        })
    }

    async fn profile_save(&self, id: ProfileId) -> RpcResult<SaveReply> {
        save(&self.devices, &self.engine, &id).await
    }

    async fn profile_use(&self, id: ProfileId) -> RpcResult<ActiveProfile> {
        self.engine
            .pick(id)
            .map_err(|e| ErrorCode::Refused.error(e))
    }

    async fn config_backups(&self) -> RpcResult<Vec<Backup>> {
        let backups = self.store.backups().await.map_err(store_error)?;
        Ok((backups.into_iter())
            .map(|b| Backup {
                settings: b.profile.is_none(),
                profiles: u32::from(b.profile.is_some()),
                name: b.name,
                taken: b.at,
            })
            .collect())
    }

    async fn config_restore(&self, name: String) -> RpcResult<Option<String>> {
        let result = self.store.restore_backup(name).await;
        self.store.published().await;
        result.map_err(store_error)
    }

    async fn device_reset_battery_history(&self, id: DeviceId) -> RpcResult<()> {
        self.devices.reset_battery_history(&id)
    }

    async fn daemon_diagnostics(&self) -> RpcResult<String> {
        let config = self.store.config().borrow().clone();
        let status = config_problems(&self.store, &self.engine).await;
        Ok(diagnostics::report(&diagnostics::Report {
            uptime_secs: self.started.elapsed().as_secs(),
            elevated: tavo_ipc::is_elevated(),
            ghub_running: self.devices.list().ghub_running,
            devices: &self.devices.last_batteries(),
            config: &config,
            status: &status,
        }))
    }

    // Each waits until its change is published, so a client that reads right after sees it.
    async fn config_edit(&self, edit: Edit) -> RpcResult<()> {
        let result = apply_edit(&self.store, edit).await;
        self.store.published().await;
        result.map_err(store_error)
    }

    async fn config_undo(&self) -> RpcResult<Option<String>> {
        let result = self.store.undo().await;
        self.store.published().await;
        result.map_err(store_error)
    }

    async fn config_redo(&self) -> RpcResult<Option<String>> {
        let result = self.store.redo().await;
        self.store.published().await;
        result.map_err(store_error)
    }

    async fn config_problems(&self) -> RpcResult<ConfigStatus> {
        Ok(config_problems(&self.store, &self.engine).await)
    }

    async fn apps_running(&self) -> RpcResult<Vec<RunningApp>> {
        #[cfg(windows)]
        return blocking(crate::procs_win::running_apps).await;
        #[cfg(not(windows))]
        Ok(Vec::new())
    }

    async fn games_scan(&self) -> RpcResult<Vec<Game>> {
        let config = self.store.config().borrow().clone();
        blocking(move || games::scan(&games::Places::of_this_pc(), &config.profiles)).await
    }

    async fn ghub_quit(&self) -> RpcResult<()> {
        (ghub::quit(&self.quitter, &self.devices).await).map_err(|e| ErrorCode::Refused.error(e))
    }

    async fn discover(&self) -> RpcResult<serde_json::Value> {
        Ok(openrpc_document())
    }

    async fn subscribe_events(
        &self,
        pending: PendingSubscriptionSink,
        topics: Vec<Topic>,
    ) -> SubscriptionResult {
        let mut sink = pending.accept().await?;
        // subscribed before the snapshot, so nothing falls between the two
        let mut rx = self.devices.subscribe();
        let mut snapshot = self.devices.snapshot(&topics);
        let profiles = topics.contains(&Topic::Profiles);
        let (mut config, mut history) = (self.store.config(), self.store.history());
        if profiles {
            snapshot.push(Event::ActiveProfile {
                active: self.engine.active(),
                app: self.engine.active_app(),
            });
            let status = config_problems(&self.store, &self.engine).await;
            snapshot.push(Event::ConfigProblems { status });
            config.mark_unchanged();
            snapshot.push(Event::ConfigChanged);
            let status = *history.borrow_and_update();
            snapshot.push(Event::History { status });
        }
        // The snapshot may wait for room (a fresh subscriber is reading), but never past shutdown.
        for event in snapshot {
            let message = jsonrpsee::core::to_json_raw_value(&event)?;
            tokio::select! {
                sent = sink.send(message) => if sent.is_err() {
                    return Ok(());
                },
                () = self.shutdown.cancelled() => return Err(shutting_down()),
            }
        }
        loop {
            let event = tokio::select! {
                received = rx.recv() => match received {
                    Ok(event) if topics.contains(&event.topic()) => event,
                    Ok(_) => continue,
                    Err(RecvError::Lagged(_)) => return Err(lagged()),
                    Err(RecvError::Closed) => return Ok(()),
                },
                // A store that has stopped has nothing more to say: its branch is left out.
                Ok(()) = config.changed(), if profiles => Event::ConfigChanged,
                Ok(()) = history.changed(), if profiles => {
                    Event::History { status: *history.borrow_and_update() }
                }
                () = sink.closed() => return Ok(()),
                () = self.shutdown.cancelled() => return Err(shutting_down()),
            };
            // Live events never wait: a full buffer means the client stopped keeping up, which
            // ends the subscription like a broadcast lag.
            match sink.try_send(jsonrpsee::core::to_json_raw_value(&event)?) {
                Ok(()) => {}
                Err(TrySendError::Full(_)) => return Err(lagged()),
                Err(TrySendError::Closed(_)) => return Ok(()),
            }
        }
    }
}

/// A change that doesn't make sense, or a file that can't be changed now, is refused; anything
/// else is the daemon's failure.
fn store_error(e: StoreError) -> ErrorObjectOwned {
    let code = match e {
        StoreError::Edit(EditError::Invalid(_) | EditError::Refused { .. }) => ErrorCode::Refused,
        StoreError::Edit(EditError::Save { .. }) | StoreError::Stopped => ErrorCode::Internal,
    };
    code.error(e.to_string())
}

/// Runs what reads the disk or the process list off the runtime's threads.
async fn blocking<T: Send + 'static>(read: impl FnOnce() -> T + Send + 'static) -> RpcResult<T> {
    (tokio::task::spawn_blocking(read).await).map_err(|e| ErrorCode::Internal.error(e.to_string()))
}

fn lagged() -> SubscriptionError {
    close_error(ErrorCode::Lagged.error("subscriber fell behind; resubscribe for a fresh snapshot"))
}

fn shutting_down() -> SubscriptionError {
    close_error(ErrorCode::ShuttingDown.error("daemon is shutting down"))
}

/// An error notification that ends a subscription, carrying a JSON-RPC error object.
fn close_error(error: ErrorObjectOwned) -> SubscriptionError {
    match serde_json::value::to_raw_value(&error) {
        Ok(raw) => SubscriptionError::from_json(raw),
        Err(e) => SubscriptionError::from(e),
    }
}

/// The RPC module `serve` expects.
pub fn module(rpc: DaemonRpc) -> RpcModule<()> {
    let mut m = RpcModule::new(());
    m.merge(rpc.into_rpc()).expect("method names are unique");
    m
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use tavo_hidpp::fixtures::{SECTOR1, directory, hex, profiles_descr, reply, sector_reads};
    use tavo_hidpp::frame;
    use tavo_ipc::{ConfigSeverity, ConfigStatus, Event, HistoryStatus, Paths};
    use serde_json::{Value, json};
    use tokio::sync::{broadcast, watch};

    use super::*;
    use crate::buttons::ButtonEngine;
    use crate::config::StorePaths;
    use crate::devices::testing::*;
    use crate::devices::{NoDevices, Opener};
    use crate::input::NoTyper;
    use crate::profiles::DeviceDpi;

    async fn request(module: &RpcModule<()>, method: &str, params: Value) -> Value {
        let call = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params});
        let (response, _) = module.raw_json_request(&call.to_string(), 1).await.unwrap();
        serde_json::from_str(response.get()).unwrap()
    }

    #[tokio::test(start_paused = true)]
    async fn set_report_rate_switches_to_host() {
        let (opener, ctl) = g502_opener(vec![
            reply(0x09, 2, &[], &[1]), // getOnboardMode: onboard
            reply(0x09, 1, &[2], &[]), // setOnboardMode(host)
            reply(0x0B, 2, &[2], &[]), // setReportRate(2 ms)
            reply(0x0B, 1, &[], &[2]), // getReportRate
        ]);
        let (manager, mut rx, _dir) = start(opener);
        next(&mut rx, added).await;
        let module = module(device_rpc(manager, CancellationToken::new()).await);

        let response = request(&module, "device.set_report_rate", json!([id(), 500])).await;
        assert_eq!(response["result"], 500, "{response}");
        let writes = ctl.writes();
        let at = |w: [u8; 20]| writes.iter().position(|x| *x == w);
        let host = at(frame::request(1, 0x09, 1, &[2]));
        let rate = at(frame::request(1, 0x0B, 2, &[2]));
        assert!(
            matches!((host, rate), (Some(h), Some(r)) if h < r),
            "{host:?} {rate:?}"
        );
    }

    /// A button engine that types nothing and drops profile buttons.
    fn no_buttons(devices: &DeviceManager, events: &broadcast::Sender<Event>) -> Arc<ButtonEngine> {
        Arc::new(ButtonEngine::start(
            Arc::new(NoTyper),
            Arc::new(DeviceDpi::new(devices.clone())),
            tokio::sync::mpsc::unbounded_channel().0,
            events.clone(),
        ))
    }

    fn no_quitter() -> Arc<Quitter> {
        let dev = tavo_ipc::Instance::new("dev").unwrap();
        Arc::new(Quitter::new(&dev, true, Arc::new(ghub::NoProcesses)))
    }

    /// The device methods alone: a store that isn't running and an engine stopped before it could
    /// send anything to the mouse.
    async fn device_rpc(manager: DeviceManager, shutdown: CancellationToken) -> DaemonRpc {
        let paths = StorePaths::under(std::path::Path::new("unused"));
        let store = ConfigStore::stopped(&paths, "not running in this test");
        let (_, focus) = watch::channel(None);
        let events = broadcast::channel(1).0;
        let buttons = no_buttons(&manager, &events);
        let engine = ProfileEngine::start(store.config(), focus, manager.clone(), events, buttons);
        engine.stop().await;
        DaemonRpc::new(manager, store, Arc::new(engine), no_quitter(), shutdown)
    }

    /// An RPC module over a store in a fresh folder, no devices and nothing in focus.
    struct ProfilesRig {
        module: RpcModule<()>,
        store: ConfigStore,
        _focus: watch::Sender<Option<String>>,
        _dir: tempfile::TempDir,
    }

    async fn profiles_rig() -> ProfilesRig {
        profiles_rig_on(Arc::new(NoDevices)).await
    }

    async fn profiles_rig_on(opener: Arc<dyn Opener>) -> ProfilesRig {
        let dir = tempfile::tempdir().unwrap();
        let store = ConfigStore::start(StorePaths::under(dir.path())).await;
        let events = broadcast::channel(64).0;
        let paths = Paths::for_dir(dir.path().join("data"));
        let devices = DeviceManager::start(opener, events.clone(), &paths, |_| None);
        let (focus, app) = watch::channel(None);
        let buttons = no_buttons(&devices, &events);
        let engine = ProfileEngine::start(store.config(), app, devices.clone(), events, buttons);
        let rpc = DaemonRpc::new(
            devices,
            store.clone(),
            Arc::new(engine),
            no_quitter(),
            CancellationToken::new(),
        );
        ProfilesRig {
            module: module(rpc),
            store,
            _focus: focus,
            _dir: dir,
        }
    }

    fn link_game() -> Value {
        json!([{"type": "link_app", "profile": "default", "app": "game.exe"}])
    }

    #[tokio::test]
    async fn profiles_list_has_default() {
        let rig = profiles_rig().await;
        let response = request(&rig.module, "profiles.list", json!([])).await;
        let reply = &response["result"];
        assert_eq!(reply["profiles"][0]["id"], "default", "{response}");
        assert_eq!(reply["profiles"].as_array().unwrap().len(), 1, "{response}");
        assert_eq!(
            reply["active"],
            json!({"id": "default", "reason": "default"})
        );
        assert_eq!(reply["settings"]["app"]["auto_switch"], true, "{response}");
        rig.store.shutdown().await;
    }

    #[tokio::test]
    async fn profile_use_unknown_is_refused() {
        let rig = profiles_rig().await;
        for method in ["profile.use", "profile.get"] {
            let response = request(&rig.module, method, json!(["nope"])).await;
            assert_eq!(response["error"]["code"], -32005, "{method}: {response}");
            assert_eq!(response["error"]["message"], "no profile nope", "{method}");
        }
        let response = request(&rig.module, "profile.use", json!(["default"])).await;
        assert_eq!(
            response["result"],
            json!({"id": "default", "reason": "manual"})
        );
        rig.store.shutdown().await;
    }

    /// `profile.get` gives the resolved settings, which have no apps: `profiles.list` shows them.
    #[tokio::test]
    async fn edit_link_then_list_shows_app() {
        let rig = profiles_rig().await;
        let response = request(&rig.module, "config.edit", link_game()).await;
        assert_eq!(response["result"], Value::Null, "{response}");
        rig.store.published().await;
        let response = request(&rig.module, "profiles.list", json!([])).await;
        assert_eq!(
            response["result"]["profiles"][0]["apps"],
            json!(["game.exe"])
        );
        let response = request(&rig.module, "profile.get", json!(["default"])).await;
        assert_eq!(
            response["result"]["resolved"]["chain"],
            json!(["default"]),
            "{response}"
        );
        // linking it again is refused
        let response = request(&rig.module, "config.edit", link_game()).await;
        assert_eq!(response["error"]["code"], -32005, "{response}");
        rig.store.shutdown().await;
    }

    #[tokio::test]
    async fn undo_after_edit_returns_a_description() {
        let rig = profiles_rig().await;
        request(&rig.module, "config.edit", link_game()).await;
        let response = request(&rig.module, "config.undo", json!([])).await;
        assert_eq!(
            response["result"], "Linked game.exe to default",
            "{response}"
        );
        let response = request(&rig.module, "config.undo", json!([])).await;
        assert_eq!(response["result"], Value::Null, "{response}");
        let response = request(&rig.module, "config.redo", json!([])).await;
        assert_eq!(
            response["result"], "Linked game.exe to default",
            "{response}"
        );
        rig.store.shutdown().await;
    }

    /// Reads events until one `wanted` takes.
    async fn event_where(
        sub: &mut jsonrpsee::core::server::Subscription,
        wanted: impl Fn(&Event) -> bool,
    ) -> Event {
        let found = async {
            loop {
                let (event, _) = sub.next::<Event>().await.unwrap().unwrap();
                if wanted(&event) {
                    return event;
                }
            }
        };
        tokio::time::timeout(Duration::from_secs(10), found)
            .await
            .expect("no such event")
    }

    #[tokio::test]
    async fn hand_edit_emits_config_changed() {
        let rig = profiles_rig().await;
        let mut sub = rig
            .module
            .subscribe_unbounded("subscribe", [vec![Topic::Profiles]])
            .await
            .unwrap();
        // The snapshot ends with both.
        event_where(&mut sub, |e| *e == Event::ConfigChanged).await;
        let nothing = HistoryStatus::default();
        let history = event_where(&mut sub, |e| matches!(e, Event::History { .. })).await;
        assert_eq!(history, Event::History { status: nothing });
        let settings = rig._dir.path().join("config").join("settings.toml");
        std::fs::write(&settings, "version = 1\nauto_switch = false\n").unwrap();
        event_where(&mut sub, |e| *e == Event::ConfigChanged).await;
        let response = request(&rig.module, "profiles.list", json!([])).await;
        let reply = &response["result"];
        assert_eq!(reply["settings"]["app"]["auto_switch"], false, "{response}");
        assert_eq!(reply["history"]["can_undo"], true, "{response}");
        rig.store.shutdown().await;
    }

    async fn apps(rig: &ProfilesRig) -> Value {
        let response = request(&rig.module, "profiles.list", json!([])).await;
        response["result"]["profiles"][0]["apps"].clone()
    }

    #[tokio::test]
    async fn restore_is_undoable() {
        let rig = profiles_rig().await;
        request(&rig.module, "config.edit", link_game()).await;
        // the edit backed up default's file as it was
        let backups = request(&rig.module, "config.backups", json!([])).await;
        let backup = &backups["result"][0];
        assert_eq!(backup["profiles"], 1, "{backups}");
        let restored = request(&rig.module, "config.restore", json!([backup["name"]])).await;
        assert!(restored["result"].is_string(), "{restored}");
        assert_eq!(apps(&rig).await, json!([]));
        request(&rig.module, "config.undo", json!([])).await;
        assert_eq!(apps(&rig).await, json!(["game.exe"]));
        rig.store.shutdown().await;
    }

    #[tokio::test]
    async fn unknown_backup_is_refused() {
        let rig = profiles_rig().await;
        for name in ["settings-20261130-142501.toml", "..\\settings.toml"] {
            let response = request(&rig.module, "config.restore", json!([name])).await;
            assert_eq!(response["error"]["code"], -32005, "{name}: {response}");
        }
        rig.store.shutdown().await;
    }

    #[tokio::test]
    async fn diagnostics_contains_no_user_paths_or_names() {
        let rig = profiles_rig().await;
        let secret = r"C:\Users\somebody\Games\secretgame.exe";
        let edits = [
            json!({"type": "create_profile", "id": "zzprivate", "name": "Zz Private"}),
            json!({"type": "link_app", "profile": "zzprivate", "app": secret}),
            json!({"type": "pin", "profile": "zzprivate"}),
            json!({"type": "set_settings", "from": {}, "settings": {
                "daemon": {"never_switch_apps": [secret]},
                "gui": {"theme": "Zz Private"},
            }}),
        ];
        for edit in edits {
            let response = request(&rig.module, "config.edit", json!([edit])).await;
            assert_eq!(response["result"], Value::Null, "{response}");
        }
        let response = request(&rig.module, "daemon.diagnostics", json!([])).await;
        let report = response["result"].as_str().unwrap().to_lowercase();
        assert!(report.contains("profiles: 2"), "{report}");
        let dir = rig._dir.path().display().to_string().to_lowercase();
        for private in [r"\users\", "somebody", "secretgame", "private", &dir] {
            assert!(!report.contains(private), "{private} in {report}");
        }
        rig.store.shutdown().await;
    }

    /// Through the JSON the pipe carries.
    #[tokio::test]
    async fn a_batch_reset_is_one_undo_step() {
        let rig = profiles_rig().await;
        let set = |settings: Value| {
            json!([{"type": "set_mouse", "profile": "default", "mouse": "g502-lightspeed",
                    "settings": settings}])
        };
        let both = set(json!([{"report_rate": 500}, {"shift": 400}]));
        let response = request(&rig.module, "config.edit", both).await;
        assert_eq!(response["result"], Value::Null, "{response}");
        let reset = set(json!([
            {"report_rate": null},
            {"shift": null},
            {"lighting_off": null},
            {"default_stage": null},
        ]));
        let response = request(&rig.module, "config.edit", reset).await;
        assert_eq!(response["result"], Value::Null, "{response}");
        let mice = || {
            rig.store.config().borrow().profiles[&ProfileId::default_id()]
                .mice
                .clone()
        };
        assert!(mice().is_empty());
        request(&rig.module, "config.undo", json!([])).await;
        let mouse = mice()["g502-lightspeed"].clone();
        assert_eq!((mouse.report_rate, mouse.dpi.shift), (Some(500), Some(400)));
        rig.store.shutdown().await;
    }

    /// The `profiles` snapshot is the active profile, then the problems, located in their file.
    #[tokio::test]
    async fn profiles_snapshot_sends_active_and_located_problems() {
        let rig = profiles_rig().await;
        // a pin by hand to a profile that isn't there
        let settings = rig._dir.path().join("config").join("settings.toml");
        std::fs::write(&settings, "version = 1\n\npinned = \"gone\"\n").unwrap();
        let mut config = rig.store.config();
        let pinned = config.wait_for(|c| {
            c.settings
                .app
                .pinned
                .as_ref()
                .is_some_and(|p| p.as_str() == "gone")
        });
        tokio::time::timeout(Duration::from_secs(10), pinned)
            .await
            .unwrap()
            .unwrap();

        let mut sub = rig
            .module
            .subscribe_unbounded("subscribe", [vec![Topic::Profiles]])
            .await
            .unwrap();
        let (active, _) = sub.next::<Event>().await.unwrap().unwrap();
        assert!(matches!(active, Event::ActiveProfile { .. }), "{active:?}");
        let (problems, _) = sub.next::<Event>().await.unwrap().unwrap();
        let Event::ConfigProblems { status } = problems else {
            panic!("{problems:?}");
        };
        let file = status
            .files
            .iter()
            .find(|f| f.path == settings.display().to_string())
            .unwrap();
        let d = &file.diagnostics[0];
        assert_eq!(
            (d.line, d.column, d.path.as_str()),
            (3, 10, "pinned"),
            "{d:?}"
        );
        assert_eq!(d.severity, ConfigSeverity::Error);
        let response = request(&rig.module, "config.problems", json!([])).await;
        assert_eq!(
            serde_json::from_value::<ConfigStatus>(response["result"].clone()).unwrap(),
            status
        );
        rig.store.shutdown().await;
    }

    #[tokio::test]
    async fn save_refuses_a_host_profile() {
        let rig = profiles_rig().await;
        let create = json!([{"type": "create_profile", "id": "fps", "name": null, "parent": null}]);
        let response = request(&rig.module, "config.edit", create).await;
        assert_eq!(response["result"], Value::Null, "{response}");
        rig.store.published().await;
        let response = request(&rig.module, "profile.save", json!(["fps"])).await;
        assert_eq!(response["error"]["code"], -32005, "{response}");
        let message = response["error"]["message"].as_str().unwrap();
        assert!(message.contains("host-mode profile"), "{response}");
        rig.store.shutdown().await;
    }

    #[tokio::test]
    async fn save_without_a_mouse_is_refused() {
        let rig = profiles_rig().await;
        let response = request(&rig.module, "profile.save", json!(["default"])).await;
        assert_eq!(response["error"]["code"], -32005, "{response}");
        assert_eq!(
            response["error"]["message"],
            "no connected mouse has on-board profiles"
        );
        rig.store.shutdown().await;
    }

    /// With no mouse connected, a host-mode profile's mouse buttons are native (the remap table is
    /// taken to be full length) and the rest software; `default` is slot 1, its state unknown.
    #[tokio::test]
    async fn profile_get_gives_unlocked_lighting() {
        let rig = profiles_rig().await;
        let off = json!({"type": "set_mouse", "profile": "default", "mouse": "g502-lightspeed",
                         "settings": [{"lighting_off": true}]});
        let create = json!({"type": "create_profile", "id": "chill", "name": "Chill"});
        let own = json!({"type": "set_mouse", "profile": "chill", "mouse": "g502-lightspeed",
                         "settings": [{"lighting_off": false}]});
        let lock = json!({"type": "set_lighting_lock", "profile": "default"});
        for edit in [off, create, own, lock] {
            let response = request(&rig.module, "config.edit", json!([edit])).await;
            assert_eq!(response["result"], Value::Null, "{response}");
        }
        let response = request(&rig.module, "profile.get", json!(["chill"])).await;
        let reply = &response["result"];
        let mouse = |key: &str| reply[key]["g502-lightspeed"].clone();
        assert_eq!(
            mouse("unlocked_lighting")["off"],
            json!({"value": false, "from": "chill"}),
            "{response}"
        );
        assert_eq!(
            reply["resolved"]["mice"]["g502-lightspeed"]["lighting_off"],
            json!({"value": true, "from": "default"}),
            "{response}"
        );
        rig.store.shutdown().await;
    }

    #[tokio::test]
    async fn profile_get_has_routes() {
        let rig = profiles_rig().await;
        let file = rig
            ._dir
            .path()
            .join("config")
            .join("profiles")
            .join("default.toml");
        let text = "version = 1\nname = \"Default\"\n[mice.g502-lightspeed.buttons]\ng1 = { mouse = \"left\" }\ng4 = { key = \"ctrl+c\" }\n";
        std::fs::write(&file, text).unwrap();
        let mut config = rig.store.config();
        let edited = config.wait_for(|c| {
            c.profiles
                .get(&ProfileId::default_id())
                .is_some_and(|p| !p.mice.is_empty())
        });
        tokio::time::timeout(Duration::from_secs(10), edited)
            .await
            .unwrap()
            .unwrap();

        let response = request(&rig.module, "profile.get", json!(["default"])).await;
        let reply = &response["result"];
        assert_eq!(reply["resolved"]["chain"], json!(["default"]), "{response}");
        assert_eq!(
            reply["routes"],
            json!({"g502-lightspeed": {"g1": "native", "g4": "software"}}),
            "{response}"
        );
        assert_eq!(reply["onboard"], json!({"slot": 1, "state": "unknown"}));
        assert_eq!(reply["onboard_diff"], Value::Null, "no mouse, no diff");
        let response = request(&rig.module, "profiles.list", json!([])).await;
        assert_eq!(
            response["result"]["profiles"][0]["onboard"],
            json!({"slot": 1, "state": "unknown"})
        );
        rig.store.shutdown().await;
    }

    /// `profile.get` carries the engine's list of what slot 1 holds against what a save writes: here
    /// G9 of the captured sector, a firmware macro a save would clear (the mouse reports no macro
    /// sectors, so the pointer lies outside the slot's).
    #[tokio::test(start_paused = true)]
    async fn profile_get_returns_the_diff() {
        let mut script = vec![reply(0x09, 4, &[], &[0, 1]), profiles_descr()];
        script.extend(sector_reads(0, &directory()));
        script.extend(sector_reads(1, &hex(SECTOR1)));
        let (opener, _ctl) = g502_opener(script);
        let rig = profiles_rig_on(opener).await;
        let mut diff = Value::Null;
        for _ in 0..500 {
            let response = request(&rig.module, "profile.get", json!(["default"])).await;
            diff = response["result"]["onboard_diff"].clone();
            if !diff.is_null() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(diff["rows"][0]["setting"], "G9 button", "{diff}");
        assert_eq!(diff["cannot_compare"], Value::Null, "{diff}");
        rig.store.shutdown().await;
    }

    /// Button reporting is always on while the daemon has the mouse: the call is accepted and
    /// sends nothing.
    #[tokio::test(start_paused = true)]
    async fn spy_is_always_on() {
        let (opener, ctl) = g502_opener(vec![]);
        let (manager, mut rx, _dir) = start(opener);
        next(&mut rx, added).await;
        let module = module(device_rpc(manager, CancellationToken::new()).await);
        let before = ctl.writes().len();
        for enabled in [true, false] {
            let response = request(&module, "device.spy", json!([id(), enabled])).await;
            assert_eq!(response["result"], Value::Null, "{response}");
        }
        assert_eq!(ctl.writes().len(), before, "the mouse was not touched");
    }
}
