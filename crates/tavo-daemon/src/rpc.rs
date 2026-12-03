//! The daemon's JSON-RPC API over the device manager.

use std::sync::{Arc, Weak};
use std::time::Instant;

use jsonrpsee::core::server::TrySendError;
use jsonrpsee::core::{RpcResult, SubscriptionError, SubscriptionResult};
use jsonrpsee::types::ErrorObjectOwned;
use jsonrpsee::{Extensions, PendingSubscriptionSink, RpcModule};
use tavo_core::{Battery, DeviceId, Lighting, Mode};
use tavo_hidpp::HidppError;
use tavo_ipc::{
    DaemonInfo, DevicesReply, ErrorCode, TavoApiServer, OnboardReply, PROTOCOL_VERSION, Peer,
    Topic, openrpc_document,
};
use tokio::sync::broadcast::error::RecvError;
use tokio_util::sync::CancellationToken;

use crate::devices::{DeviceManager, ManagedDevice};

/// Serves the IPC API; `shutdown` is cancelled by `daemon.shutdown`.
pub struct DaemonRpc {
    devices: DeviceManager,
    started: Instant,
    shutdown: CancellationToken,
}

impl DaemonRpc {
    pub fn new(devices: DeviceManager, shutdown: CancellationToken) -> DaemonRpc {
        DaemonRpc {
            devices,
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
        // The snapshot may wait for room (a fresh subscriber is reading), but never past shutdown.
        for event in self.devices.snapshot(&topics) {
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
    use tavo_ipc::{Instance, TavoApiClient, transport};
    use serde_json::{Value, json};

    use super::*;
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
        let module = module(DaemonRpc::new(manager, CancellationToken::new()));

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
        let module = module(DaemonRpc::new(manager, shutdown.clone()));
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
