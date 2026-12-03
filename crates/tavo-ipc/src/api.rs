//! The JSON-RPC API trait; jsonrpsee generates the server and client halves.

use crate::types::{DaemonInfo, DevicesReply, Event, OnboardReply, Topic};
use jsonrpsee::core::{RpcResult, SubscriptionResult};
use jsonrpsee::proc_macros::rpc;
use tavo_core::{Battery, DeviceId, Lighting, Mode};

/// The daemon's JSON-RPC API.
#[rpc(server, client)]
pub trait TavoApi {
    /// Daemon version, protocol version, pid and uptime.
    #[method(name = "daemon.info")]
    async fn daemon_info(&self) -> RpcResult<DaemonInfo>;

    /// Acknowledges, then shuts the daemon down gracefully.
    #[method(name = "daemon.shutdown")]
    async fn daemon_shutdown(&self) -> RpcResult<()>;

    /// Devices known right now, and whether G HUB is running.
    #[method(name = "devices.list")]
    async fn devices_list(&self) -> RpcResult<DevicesReply>;

    /// Current DPI.
    #[method(name = "device.dpi")]
    async fn device_dpi(&self, id: DeviceId) -> RpcResult<u16>;

    /// Sets the DPI; replies with the DPI now in effect.
    #[method(name = "device.set_dpi")]
    async fn device_set_dpi(&self, id: DeviceId, dpi: u16) -> RpcResult<u16>;

    /// Current report rate in Hz.
    #[method(name = "device.report_rate")]
    async fn device_report_rate(&self, id: DeviceId) -> RpcResult<u16>;

    /// Sets the report rate in Hz (switches to host mode first when needed); replies with the
    /// rate now in effect.
    #[method(name = "device.set_report_rate")]
    async fn device_set_report_rate(&self, id: DeviceId, hz: u16) -> RpcResult<u16>;

    /// Whether the device runs its onboard profile or is driven by the host.
    #[method(name = "device.mode")]
    async fn device_mode(&self, id: DeviceId) -> RpcResult<Mode>;

    /// Switches between onboard and host mode.
    #[method(name = "device.set_mode")]
    async fn device_set_mode(&self, id: DeviceId, mode: Mode) -> RpcResult<()>;

    /// Sets one lighting zone.
    #[method(name = "device.set_lighting")]
    async fn device_set_lighting(
        &self,
        id: DeviceId,
        zone: u8,
        lighting: Lighting,
    ) -> RpcResult<()>;

    /// Battery state.
    #[method(name = "device.battery")]
    async fn device_battery(&self, id: DeviceId) -> RpcResult<Battery>;

    /// The onboard profile directory and one profile (the enabled one when no sector is given).
    #[method(name = "device.onboard_profile")]
    async fn device_onboard_profile(
        &self,
        id: DeviceId,
        sector: Option<u16>,
    ) -> RpcResult<OnboardReply>;

    /// Turns button reporting on or off. Enabling switches to host mode and starts button events;
    /// disabling stops them and restores onboard mode.
    #[method(name = "device.spy", with_extensions)]
    async fn device_spy(&self, id: DeviceId, enabled: bool) -> RpcResult<()>;

    /// Writes raw macro bytes to a flash sector. Writes flash.
    #[method(name = "debug.macro_write")]
    async fn debug_macro_write(&self, id: DeviceId, sector: u16, body: Vec<u8>) -> RpcResult<()>;

    /// Rebinds one button with raw binding bytes. Writes flash; replies with the backup file path.
    #[method(name = "debug.bind")]
    async fn debug_bind(&self, id: DeviceId, button: u8, binding: [u8; 4]) -> RpcResult<String>;

    /// This API's OpenRPC document.
    #[method(name = "rpc.discover")]
    async fn discover(&self) -> RpcResult<serde_json::Value>;

    /// Current state for the topics, then live events.
    #[subscription(name = "subscribe" => "event", unsubscribe = "unsubscribe", item = Event)]
    async fn subscribe_events(&self, topics: Vec<Topic>) -> SubscriptionResult;
}
