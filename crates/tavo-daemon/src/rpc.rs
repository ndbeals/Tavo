//! The daemon's JSON-RPC API over the device manager.

use std::sync::{Arc, Weak};
use std::time::Instant;

use jsonrpsee::core::server::TrySendError;
use jsonrpsee::core::{RpcResult, SubscriptionError, SubscriptionResult};
use jsonrpsee::types::ErrorObjectOwned;
use jsonrpsee::{Extensions, PendingSubscriptionSink, RpcModule};
use tavo_core::config::{ActiveProfile, Edit, ProfileId, Resolved, resolve};
use tavo_core::{Battery, DeviceId, Lighting, Mode};
use tavo_hidpp::HidppError;
use tavo_ipc::{
    ConfigStatus, DaemonInfo, DevicesReply, ErrorCode, Event, TavoApiServer, OnboardReply,
    PROTOCOL_VERSION, Peer, ProfileSummary, ProfilesReply, Topic, openrpc_document,
};
use tokio::sync::broadcast::error::RecvError;
use tokio_util::sync::CancellationToken;

use crate::config::{ConfigStore, EditError, StoreError};
use crate::config_edit::apply_edit;
use crate::devices::{DeviceManager, ManagedDevice};
use crate::profiles::{ProfileEngine, config_problems};

/// Serves the IPC API; `shutdown` is cancelled by `daemon.shutdown`.
pub struct DaemonRpc {
    devices: DeviceManager,
    store: ConfigStore,
    engine: Arc<ProfileEngine>,
    started: Instant,
    shutdown: CancellationToken,
}

impl DaemonRpc {
    pub fn new(
        devices: DeviceManager,
        store: ConfigStore,
        engine: Arc<ProfileEngine>,
        shutdown: CancellationToken,
    ) -> DaemonRpc {
        DaemonRpc {
            devices,
            store,
            engine,
            started: Instant::now(),
            shutdown,
        }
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
        (self.devices)
            .call(&id, |d| async move { d.device.set_dpi(dpi).await })
            .await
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

    async fn device_spy(&self, ext: &Extensions, id: DeviceId, enabled: bool) -> RpcResult<()> {
        let peer = ext.get::<Peer>().cloned();
        (self.devices)
            .call(&id, |d| async move {
                if !enabled {
                    return stop_spy(&d).await;
                }
                d.device.set_mode(Mode::Host).await?;
                d.device.spy(true).await?;
                *d.spy_owner.lock().unwrap() = peer.as_ref().map(|p| p.id);
                if let Some(peer) = peer {
                    tokio::spawn(stop_spy_when_closed(Arc::downgrade(&d), peer));
                }
                Ok(())
            })
            .await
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
        let profiles = (config.profiles.iter())
            .map(|(id, p)| ProfileSummary {
                id: id.clone(),
                name: p.name.clone(),
                parent: p.parent.clone(),
                apps: p.apps.clone(),
                auto_switch: p.auto_switch,
            })
            .collect();
        Ok(ProfilesReply {
            profiles,
            active: self.engine.active(),
            settings: config.settings.clone(),
        })
    }

    async fn profile_get(&self, id: ProfileId) -> RpcResult<Resolved> {
        let config = self.store.config().borrow().clone();
        if !config.profiles.contains_key(&id) {
            return Err(ErrorCode::Refused.error(format!("no profile {id}")));
        }
        let lock = config.settings.lighting_lock.as_ref();
        Ok(resolve(&config.profiles, &id, lock))
    }

    async fn profile_use(&self, id: ProfileId) -> RpcResult<ActiveProfile> {
        self.engine
            .pick(id)
            .map_err(|e| ErrorCode::Refused.error(e))
    }

    async fn config_edit(&self, edit: Edit) -> RpcResult<()> {
        apply_edit(&self.store, edit).await.map_err(store_error)
    }

    async fn config_undo(&self) -> RpcResult<Option<String>> {
        self.store.undo().await.map_err(store_error)
    }

    async fn config_redo(&self) -> RpcResult<Option<String>> {
        self.store.redo().await.map_err(store_error)
    }

    async fn config_problems(&self) -> RpcResult<ConfigStatus> {
        Ok(config_problems(&self.store, &self.engine).await)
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
        if topics.contains(&Topic::Profiles) {
            snapshot.push(Event::ActiveProfile {
                active: self.engine.active(),
            });
            let status = config_problems(&self.store, &self.engine).await;
            snapshot.push(Event::ConfigProblems { status });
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

/// Button reporting off and onboard mode back.
async fn stop_spy(d: &ManagedDevice) -> Result<(), HidppError> {
    *d.spy_owner.lock().unwrap() = None;
    d.device.spy(false).await?;
    d.device.set_mode(Mode::Onboard).await
}

/// A client killed mid-spy must not leave the mouse in host mode: once its connection closes,
/// stops the spy if that client still owns it. Weak, so a device the manager let go of (G HUB
/// started) is left alone.
async fn stop_spy_when_closed(d: Weak<ManagedDevice>, peer: Peer) {
    peer.closed.cancelled().await;
    let Some(d) = d.upgrade() else { return };
    let owned = d
        .spy_owner
        .lock()
        .unwrap()
        .take_if(|o| *o == peer.id)
        .is_some();
    if owned && let Err(error) = stop_spy(&d).await {
        tracing::warn!(%error, "could not stop button reporting after its client left");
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

    use tavo_hidpp::fixtures::reply;
    use tavo_hidpp::frame;
    use tavo_ipc::{
        ConfigSeverity, ConfigStatus, Event, Instance, TavoApiClient, Paths, transport,
    };
    use serde_json::{Value, json};
    use tokio::sync::{broadcast, watch};

    use super::*;
    use crate::config::StorePaths;
    use crate::devices::NoDevices;
    use crate::devices::testing::*;

    async fn request(module: &RpcModule<()>, method: &str, params: Value) -> Value {
        let call = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params});
        let (response, _) = module.raw_json_request(&call.to_string(), 1).await.unwrap();
        serde_json::from_str(response.get()).unwrap()
    }

    #[tokio::test(start_paused = true)]
    async fn set_report_rate_switches_to_host() {
        let (opener, ctl) = g502_opener(
            1,
            vec![
                reply(0x09, 2, &[], &[1]), // getOnboardMode: onboard
                reply(0x09, 1, &[2], &[]), // setOnboardMode(host)
                reply(0x0B, 2, &[2], &[]), // setReportRate(2 ms)
                reply(0x0B, 1, &[], &[2]), // getReportRate
            ],
        );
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

    /// The device methods alone: a store that isn't running and an engine stopped before it could
    /// send anything to the mouse.
    async fn device_rpc(manager: DeviceManager, shutdown: CancellationToken) -> DaemonRpc {
        let paths = StorePaths::under(std::path::Path::new("unused"));
        let store = ConfigStore::stopped(&paths, "not running in this test");
        let (_, focus) = watch::channel(None);
        let events = broadcast::channel(1).0;
        let engine = ProfileEngine::start(store.config(), focus, manager.clone(), events);
        engine.stop().await;
        DaemonRpc::new(manager, store, Arc::new(engine), shutdown)
    }

    /// An RPC module over a store in a fresh folder, no devices and nothing in focus.
    struct ProfilesRig {
        module: RpcModule<()>,
        store: ConfigStore,
        _focus: watch::Sender<Option<String>>,
        _dir: tempfile::TempDir,
    }

    async fn profiles_rig() -> ProfilesRig {
        let dir = tempfile::tempdir().unwrap();
        let store = ConfigStore::start(StorePaths::under(dir.path())).await;
        let events = broadcast::channel(64).0;
        let paths = Paths::for_dir(dir.path().join("data"));
        let devices = DeviceManager::start(Arc::new(NoDevices), events.clone(), &paths, |_| None);
        let (focus, app) = watch::channel(None);
        let engine = ProfileEngine::start(store.config(), app, devices.clone(), events);
        let rpc = DaemonRpc::new(
            devices,
            store.clone(),
            Arc::new(engine),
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
        assert_eq!(reply["settings"]["auto_switch"], true, "{response}");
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
            response["result"]["chain"],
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

    /// Over the real pipe transport, so closing the client's connection is what stops the spy.
    #[tokio::test]
    async fn spy_stops_when_client_disconnects() {
        let (opener, ctl) = g502_opener(
            1,
            vec![
                reply(0x09, 1, &[2], &[]),             // setOnboardMode(host)
                reply(0x0A, 3, &[], &[1, 2, 3, 4, 5]), // remap table read
                reply(0x0A, 1, &[], &[]),              // spy start
                reply(0x0A, 2, &[], &[]),              // spy stop
                reply(0x09, 1, &[1], &[]),             // setOnboardMode(onboard)
            ],
        );
        let (manager, mut rx, _dir) = start(opener);
        next(&mut rx, added).await;
        let instance = Instance::new(&format!("t-{}-spy", std::process::id())).unwrap();
        let shutdown = CancellationToken::new();
        let listener = transport::bind(&instance).unwrap();
        let module = module(device_rpc(manager, shutdown.clone()).await);
        tokio::spawn(transport::serve(listener, module, shutdown.clone()));

        let client = tavo_ipc::connect(&instance).await.unwrap();
        client.device_spy(id(), true).await.unwrap();
        drop(client);

        let stopped = [
            frame::request(1, 0x0A, 2, &[]).to_vec(),
            frame::request(1, 0x09, 1, &[1]).to_vec(),
        ];
        let wait = async {
            while !ctl.writes().ends_with(&stopped) {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        };
        tokio::time::timeout(Duration::from_secs(5), wait)
            .await
            .expect("spy stop and onboard mode were not sent");
        shutdown.cancel();
    }
}
