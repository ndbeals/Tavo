//! Test-only helpers shared by the crate's tests.

use crate::{
    Backup, ConfigStatus, DaemonInfo, DevicesReply, ErrorCode, Event, Game, Instance,
    TavoApiServer, OnboardReply, ProfileReply, ProfilesReply, RunningApp, SaveReply, Topic,
    openrpc_document, transport,
};
use interprocess::local_socket::tokio::{Stream, prelude::*};
use jsonrpsee::core::{RpcResult, SubscriptionResult};
use jsonrpsee::{PendingSubscriptionSink, RpcModule};
use tavo_core::config::{ActiveProfile, Edit, ProfileId};
use tavo_core::{Battery, DeviceId, Lighting, Mode};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, ReadHalf, WriteHalf};
use tokio_util::sync::CancellationToken;

/// A near-do-nothing server: methods return defaults or an error. `daemon_info` returns a fixed
/// [`DaemonInfo`] ([`StubServer::info`]); a subscription sends two `DeviceRemoved` events, then
/// [`StubServer::buttons_event`] if it asked for [`Topic::Buttons`], stays open until the client
/// closes it, then sets `subscription_closed`.
#[derive(Default)]
pub(crate) struct StubServer {
    pub(crate) subscription_closed: Arc<AtomicBool>,
}

impl StubServer {
    /// What `daemon_info` returns.
    pub(crate) fn info() -> DaemonInfo {
        DaemonInfo {
            version: "t".into(),
            protocol_version: crate::PROTOCOL_VERSION.into(),
            pid: 1,
            uptime_secs: 0,
            elevated: false,
        }
    }

    /// The `n`th `DeviceRemoved` event of a subscription.
    pub(crate) fn removed(n: u8) -> Event {
        Event::DeviceRemoved {
            id: DeviceId::new(0x046d, 0xc539, n),
        }
    }

    /// The event a `buttons` subscription gets after the device events.
    pub(crate) fn buttons_event() -> Event {
        Event::Buttons {
            id: DeviceId::new(0x046d, 0xc539, 1),
            pressed: vec![4],
        }
    }
}

#[jsonrpsee::core::async_trait]
impl TavoApiServer for StubServer {
    async fn daemon_info(&self) -> RpcResult<DaemonInfo> {
        Ok(StubServer::info())
    }

    async fn daemon_shutdown(&self) -> RpcResult<()> {
        Ok(())
    }

    async fn devices_list(&self) -> RpcResult<DevicesReply> {
        Ok(DevicesReply {
            ghub_running: false,
            ghub_restarted: false,
            devices: Vec::new(),
        })
    }

    async fn device_dpi(&self, _id: DeviceId) -> RpcResult<u16> {
        Err(ErrorCode::NotAvailable.error("stub"))
    }

    async fn device_set_dpi(&self, _id: DeviceId, _dpi: u16) -> RpcResult<u16> {
        Err(ErrorCode::NotAvailable.error("stub"))
    }

    async fn device_report_rate(&self, _id: DeviceId) -> RpcResult<u16> {
        Err(ErrorCode::NotAvailable.error("stub"))
    }

    async fn device_set_report_rate(&self, _id: DeviceId, _hz: u16) -> RpcResult<u16> {
        Err(ErrorCode::NotAvailable.error("stub"))
    }

    async fn device_mode(&self, _id: DeviceId) -> RpcResult<Mode> {
        Err(ErrorCode::NotAvailable.error("stub"))
    }

    async fn device_set_mode(&self, _id: DeviceId, _mode: Mode) -> RpcResult<()> {
        Err(ErrorCode::NotAvailable.error("stub"))
    }

    async fn device_set_lighting(
        &self,
        _id: DeviceId,
        _zone: u8,
        _lighting: Lighting,
    ) -> RpcResult<()> {
        Err(ErrorCode::NotAvailable.error("stub"))
    }

    async fn device_battery(&self, _id: DeviceId) -> RpcResult<Battery> {
        Err(ErrorCode::NotAvailable.error("stub"))
    }

    async fn device_onboard_profile(
        &self,
        _id: DeviceId,
        _sector: Option<u16>,
    ) -> RpcResult<OnboardReply> {
        Err(ErrorCode::NotAvailable.error("stub"))
    }

    async fn device_spy(
        &self,
        _ext: &jsonrpsee::Extensions,
        _id: DeviceId,
        _enabled: bool,
    ) -> RpcResult<()> {
        Err(ErrorCode::NotAvailable.error("stub"))
    }

    async fn device_button_test(
        &self,
        _ext: &jsonrpsee::Extensions,
        _id: DeviceId,
        _enabled: bool,
    ) -> RpcResult<()> {
        Err(ErrorCode::NotAvailable.error("stub"))
    }

    async fn debug_macro_write(
        &self,
        _id: DeviceId,
        _sector: u16,
        _body: Vec<u8>,
    ) -> RpcResult<()> {
        Err(ErrorCode::NotAvailable.error("stub"))
    }

    async fn debug_bind(&self, _id: DeviceId, _button: u8, _binding: [u8; 4]) -> RpcResult<String> {
        Err(ErrorCode::NotAvailable.error("stub"))
    }

    async fn profiles_list(&self) -> RpcResult<ProfilesReply> {
        Err(ErrorCode::NotAvailable.error("stub"))
    }

    async fn profile_get(&self, _id: ProfileId) -> RpcResult<ProfileReply> {
        Err(ErrorCode::NotAvailable.error("stub"))
    }

    async fn profile_save(&self, _id: ProfileId) -> RpcResult<SaveReply> {
        Err(ErrorCode::NotAvailable.error("stub"))
    }

    async fn profile_use(&self, _id: ProfileId) -> RpcResult<ActiveProfile> {
        Err(ErrorCode::NotAvailable.error("stub"))
    }

    async fn config_edit(&self, _edit: Edit) -> RpcResult<()> {
        Err(ErrorCode::NotAvailable.error("stub"))
    }

    async fn config_undo(&self) -> RpcResult<Option<String>> {
        Err(ErrorCode::NotAvailable.error("stub"))
    }

    async fn config_redo(&self) -> RpcResult<Option<String>> {
        Err(ErrorCode::NotAvailable.error("stub"))
    }

    async fn config_problems(&self) -> RpcResult<ConfigStatus> {
        Err(ErrorCode::NotAvailable.error("stub"))
    }

    async fn config_backups(&self) -> RpcResult<Vec<Backup>> {
        Err(ErrorCode::NotAvailable.error("stub"))
    }

    async fn config_restore(&self, _name: String) -> RpcResult<Option<String>> {
        Err(ErrorCode::NotAvailable.error("stub"))
    }

    async fn device_reset_battery_history(&self, _id: DeviceId) -> RpcResult<()> {
        Err(ErrorCode::NotAvailable.error("stub"))
    }

    async fn daemon_diagnostics(&self) -> RpcResult<String> {
        Err(ErrorCode::NotAvailable.error("stub"))
    }

    async fn apps_running(&self) -> RpcResult<Vec<RunningApp>> {
        Err(ErrorCode::NotAvailable.error("stub"))
    }

    async fn games_scan(&self) -> RpcResult<Vec<Game>> {
        Err(ErrorCode::NotAvailable.error("stub"))
    }

    async fn ghub_quit(&self) -> RpcResult<()> {
        Err(ErrorCode::NotAvailable.error("stub"))
    }

    async fn discover(&self) -> RpcResult<serde_json::Value> {
        Ok(openrpc_document())
    }

    async fn subscribe_events(
        &self,
        pending: PendingSubscriptionSink,
        topics: Vec<Topic>,
    ) -> SubscriptionResult {
        let sink = pending.accept().await?;
        for n in 1..=2 {
            let event = StubServer::removed(n);
            sink.send(jsonrpsee::core::to_json_raw_value(&event)?)
                .await?;
        }
        if topics.contains(&Topic::Buttons) {
            let event = StubServer::buttons_event();
            sink.send(jsonrpsee::core::to_json_raw_value(&event)?)
                .await?;
        }
        sink.closed().await;
        self.subscription_closed.store(true, Ordering::SeqCst);
        Ok(())
    }
}

static NEXT_INSTANCE: AtomicU32 = AtomicU32::new(0);

/// A fresh non-default instance, unique within this test run: `t-{pid}-{counter}`.
pub(crate) fn unique_instance() -> Instance {
    let n = NEXT_INSTANCE.fetch_add(1, Ordering::Relaxed);
    Instance::new(&format!("t-{}-{n}", std::process::id())).expect("valid instance name")
}

/// Binds a unique instance and serves `module` on it in a background task.
pub(crate) fn serve_for_test(module: RpcModule<()>) -> (Instance, CancellationToken) {
    let instance = unique_instance();
    let listener = transport::bind(&instance).expect("bind test endpoint");
    let shutdown = CancellationToken::new();
    tokio::spawn(transport::serve(listener, module, shutdown.clone()));
    (instance, shutdown)
}

/// How long a test client waits for a line or a connection before failing.
const CLIENT_TIMEOUT: Duration = Duration::from_secs(2);

/// A raw line client for transport tests: writes and reads `\n`-terminated lines.
pub(crate) struct LineClient {
    reader: BufReader<ReadHalf<Stream>>,
    writer: WriteHalf<Stream>,
}

impl LineClient {
    /// Connects to the instance's endpoint.
    pub(crate) async fn connect(instance: &Instance) -> LineClient {
        let name = transport::socket_name(instance).expect("socket name");
        let stream = tokio::time::timeout(CLIENT_TIMEOUT, Stream::connect(name))
            .await
            .expect("connect timed out")
            .expect("connect");
        let (recv, send) = tokio::io::split(stream);
        LineClient {
            reader: BufReader::new(recv),
            writer: send,
        }
    }

    /// Writes `line` plus `\n`.
    pub(crate) async fn send(&mut self, line: &str) {
        self.send_partial(&format!("{line}\n")).await;
    }

    /// Writes `text` as is (no `\n` added).
    pub(crate) async fn send_partial(&mut self, text: &str) {
        self.writer.write_all(text.as_bytes()).await.expect("write");
    }

    /// Writes `text` as is, ignoring write errors (the server may close mid-write).
    pub(crate) async fn try_send_partial(&mut self, text: &str) {
        let _ = self.writer.write_all(text.as_bytes()).await;
    }

    /// The next line (without `\n`); `None` at end of stream.
    pub(crate) async fn recv_line(&mut self) -> Option<String> {
        let mut line = String::new();
        let n = tokio::time::timeout(CLIENT_TIMEOUT, self.reader.read_line(&mut line))
            .await
            .expect("no line within the timeout")
            .expect("read");
        (n > 0).then(|| line.trim_end_matches('\n').to_owned())
    }

    /// The next line, parsed as JSON.
    pub(crate) async fn recv_json(&mut self) -> serde_json::Value {
        let line = self.recv_line().await.expect("unexpected end of stream");
        serde_json::from_str(&line).unwrap_or_else(|e| panic!("bad JSON {line:?}: {e}"))
    }

    /// Sends `line` and returns the next line as is.
    pub(crate) async fn request_raw(&mut self, line: &str) -> String {
        self.send(line).await;
        self.recv_line().await.expect("unexpected end of stream")
    }

    /// Sends `line` and returns the next line parsed as JSON.
    pub(crate) async fn request(&mut self, line: &str) -> serde_json::Value {
        self.send(line).await;
        self.recv_json().await
    }

    /// Whether the server closes the stream (EOF or a read error) within the timeout without
    /// sending anything first.
    pub(crate) async fn recv_eof(&mut self) -> bool {
        let mut line = String::new();
        match tokio::time::timeout(CLIENT_TIMEOUT, self.reader.read_line(&mut line)).await {
            Ok(Ok(0)) | Ok(Err(_)) => true,
            Ok(Ok(_)) | Err(_) => false,
        }
    }
}
