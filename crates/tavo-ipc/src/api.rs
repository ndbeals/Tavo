//! The JSON-RPC API trait; jsonrpsee generates the server and client halves.

use crate::types::{
    Backup, ConfigStatus, DaemonInfo, DevicesReply, Event, Game, OnboardReply, ProfileReply,
    ProfilesReply, RunningApp, SaveReply, Topic,
};
use jsonrpsee::core::{RpcResult, SubscriptionResult};
use jsonrpsee::proc_macros::rpc;
use tavo_core::config::{ActiveProfile, Edit, ProfileId};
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

    /// Kept for older clients: button reporting is always on while the daemon has the mouse, so
    /// this accepts either value and changes nothing.
    #[method(name = "device.spy", with_extensions)]
    async fn device_spy(&self, id: DeviceId, enabled: bool) -> RpcResult<()>;

    /// The button tester: while on, only left click reaches apps, no binding or macro runs and
    /// button events keep coming. Also off once the caller's connection closes, the mouse's link
    /// drops or the daemon stops. Refused while an on-board profile is active.
    #[method(name = "device.button_test", with_extensions)]
    async fn device_button_test(&self, id: DeviceId, enabled: bool) -> RpcResult<()>;

    /// Writes raw macro bytes to a flash sector. Writes flash.
    #[method(name = "debug.macro_write")]
    async fn debug_macro_write(&self, id: DeviceId, sector: u16, body: Vec<u8>) -> RpcResult<()>;

    /// Rebinds one button with raw binding bytes. Writes flash; replies with the backup file path.
    #[method(name = "debug.bind")]
    async fn debug_bind(&self, id: DeviceId, button: u8, binding: [u8; 4]) -> RpcResult<String>;

    /// Every profile, the active one and the app-wide settings.
    #[method(name = "profiles.list")]
    async fn profiles_list(&self) -> RpcResult<ProfilesReply>;

    /// A profile's settings merged over its parents, each with the profile it came from, how each
    /// button runs, and its on-board slot and state.
    #[method(name = "profile.get")]
    async fn profile_get(&self, id: ProfileId) -> RpcResult<ProfileReply>;

    /// Saves `default` (slot 1) or a profile with an on-board slot to the mouse's on-board
    /// memory. Writes flash; replies with the sectors written, their backups and the warnings.
    #[method(name = "profile.save")]
    async fn profile_save(&self, id: ProfileId) -> RpcResult<SaveReply>;

    /// Makes a profile active until focus moves to an app linked to another profile.
    #[method(name = "profile.use")]
    async fn profile_use(&self, id: ProfileId) -> RpcResult<ActiveProfile>;

    /// Changes the config files; one undo step.
    #[method(name = "config.edit")]
    async fn config_edit(&self, edit: Edit) -> RpcResult<()>;

    /// Undoes the newest step; replies with its description, or null when there's nothing to undo.
    #[method(name = "config.undo")]
    async fn config_undo(&self) -> RpcResult<Option<String>>;

    /// Redoes the newest undone step; replies with its description, or null when there's nothing
    /// to redo.
    #[method(name = "config.redo")]
    async fn config_redo(&self) -> RpcResult<Option<String>>;

    /// Everything wrong with the config files and the profiles in them, by file and position.
    #[method(name = "config.problems")]
    async fn config_problems(&self) -> RpcResult<ConfigStatus>;

    /// The config backups, newest first.
    #[method(name = "config.backups")]
    async fn config_backups(&self) -> RpcResult<Vec<Backup>>;

    /// Puts a backup in place of its file, as one undo step; replies with the step's description,
    /// or null when the file already held it.
    #[method(name = "config.restore")]
    async fn config_restore(&self, name: String) -> RpcResult<Option<String>>;

    /// Forgets the battery readings a device's discharge curve is learned from.
    #[method(name = "device.reset_battery_history")]
    async fn device_reset_battery_history(&self, id: DeviceId) -> RpcResult<()>;

    /// A report for a bug report: no paths and none of the user's names.
    #[method(name = "daemon.diagnostics")]
    async fn daemon_diagnostics(&self) -> RpcResult<String>;

    /// The apps with a window now, for linking one to a profile; tavo's own are left out.
    #[method(name = "apps.running")]
    async fn apps_running(&self) -> RpcResult<Vec<RunningApp>>;

    /// The games Steam, Epic, GOG and Xbox have installed.
    #[method(name = "games.scan")]
    async fn games_scan(&self) -> RpcResult<Vec<Game>>;

    /// Ends G HUB's programs, but not its updater service. Default instance only.
    #[method(name = "ghub.quit")]
    async fn ghub_quit(&self) -> RpcResult<()>;

    /// This API's OpenRPC document.
    #[method(name = "rpc.discover")]
    async fn discover(&self) -> RpcResult<serde_json::Value>;

    /// Current state for the topics, then live events.
    #[subscription(name = "subscribe" => "event", unsubscribe = "unsubscribe", item = Event)]
    async fn subscribe_events(&self, topics: Vec<Topic>) -> SubscriptionResult;
}
