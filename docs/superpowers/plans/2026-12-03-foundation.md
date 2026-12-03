# Project 1: Foundation Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Turn the single-file probe (`src/main.rs`) into a Cargo workspace where `tavod` owns the mouse and the `tavo` CLI does everything the probe does today through the daemon.

**Architecture:** `tavo-hidpp` is the HID++ library (frames, decoders, a connection that separates replies from notifications, a safety-checked `Device` API). `tavo-ipc` is copied from OldProject's `crates/oldproject-ipc` and adapted (JSON-RPC 2.0 over a per-user named pipe). `tavod` (copied skeleton from `oldproject-daemon`) owns devices and serves the API; `tavo` is a thin client.

**Tech Stack:** Rust 2024, tokio, async-hid (app code), hidapi (probe example only), jsonrpsee + interprocess, schemars, serde, usage-rs, tracing.

**Spec:** `docs/superpowers/specs/2026-12-03-architecture-design.md` (sections *Architecture*, *Project 1: Foundation*). Protocol facts: `docs/protocol.md`, `docs/g502-features.md`.

## Global Constraints

- License `GPL-3.0-only`; edition 2024; toolchain `1.100.1` in `rust-toolchain.toml` (copy OldProject's `rust-toolchain.toml`); `rust-version = "1.100"`.
- Workspace lints: `unsafe_code = "deny"`, clippy `all = warn`. A module that needs `unsafe` opts in with `#![allow(unsafe_code)]` and a `// SAFETY:` comment per block.
- CLI flags with `usage-rs = "7"` derive (`#[derive(Cli)] #[usage(bin = "…")]`), no clap.
- Only `tavo-daemon` links `tavo-hidpp`. The CLI links only `tavo-core` and `tavo-ipc`.
- Mouse safety (`CLAUDE.md`): never send to `0x00C0`–`0x00C3` or `0x00D0`; no flash writes in loops; nothing opens the real mouse while G HUB's `lghub_agent.exe` runs.
- Tests never open a real HID device and never write flash. Hardware tests are `#[ignore]`, run only with the user's OK and G HUB closed.
- Checked-in fixtures are hex strings (like `SECTOR1`); `captures/` stays out of git.
- Instance `dev` (`TAVO_INSTANCE=dev`) never opens real devices.
- HID access in app code: `async-hid = { version = "=0.5.3", default-features = false, features = ["tokio", "win32"] }` on tokio (as OldProject). `hidapi` is used only by the probe example, as a dev-dependency (user).
- Run tests with `mise exec -- cargo nextest run -p <crate> <filter>`; one cargo command at a time.

## Review Focus

1. **G HUB starts while `tavod` holds the mouse.** Expected: the daemon notices `lghub_agent.exe` within its 2 s G HUB check, closes the mouse, and `devices.list` reports `ghub_running: true`. Test in Task 6.
2. **Mouse asleep or switched off.** The receiver answers with a short `10 01 8F …` error (or nothing). Expected: the request fails within 2 s with `HidppError::DeviceOffline`, nothing hangs, the CLI says the mouse is asleep. Tests in Tasks 3 and 4.
3. **Receiver unplugged mid-request.** Expected: pending requests end with `HidppError::Disconnected`, the daemon removes the device and emits `device_removed`. Tests in Tasks 3 and 6.
4. **`tavo spy` killed with Ctrl+C.** Expected: when the subscriber's connection closes, the daemon stops button reporting and restores onboard mode. Test in Task 6.
5. **Other programs' traffic on the same receiver** (replies with a different sw_id, notifications with sw_id 0). Expected: never taken as our reply. Tests in Tasks 2 and 3.

---

### Task 1: Workspace and `tavo-core` types

**Files:**
- Modify: `Cargo.toml` (becomes the workspace root), `mise.toml` (tasks)
- Create: `rust-toolchain.toml`, `.cargo/config.toml`, `.config/nextest.toml`
- Create: `crates/tavo-core/Cargo.toml`, `crates/tavo-core/src/lib.rs`, `src/device.rs`, `src/settings.rs`, `src/onboard.rs`
- Test: `crates/tavo-core/src/tests.rs`

**Interfaces:**
- Produces (all `#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]`, enums `#[serde(tag = "type", rename_all = "snake_case")]` where they carry data, `rename_all = "snake_case"` otherwise):
  - `DeviceId(pub String)`, formatted `"{vid:04x}:{pid:04x}/{index}"`, e.g. `"046d:c539/1"`; `DeviceId::new(vid: u16, pid: u16, index: u8) -> DeviceId`.
  - `DeviceInfo { id: DeviceId, name: String, link: Link, protocol: (u8, u8), capabilities: Capabilities }`
  - `Link { Receiver { pid: u16, index: u8 }, Wired }` (named `Link` so it doesn't clash with `tavo_hidpp::Connection`)
  - `Capabilities { dpi: Option<DpiCaps>, report_rates_hz: Vec<u16>, lighting: Vec<LightingZone>, onboard_profiles: bool, buttons: Option<u8>, battery: bool }`
  - `DpiCaps { values: Vec<u16> }` (expanded list, ascending)
  - `LightingZone { index: u8, location: ZoneLocation, effects: Vec<LightingEffect> }`, `ZoneLocation { Primary, Logo, Other(u16) }`, `LightingEffect { Off, Fixed, Cycle, Breathing, Other(u16) }`
  - `Lighting { Off, Fixed { rgb: [u8; 3] } }`
  - `Mode { Onboard, Host }`
  - `Battery { millivolts: u16, status: ChargeStatus, critical: bool, percent: Option<u8> }`, `ChargeStatus { Discharging, Charging, Full, NotCharging, Unknown }`
  - `OnboardProfile { sector: u16, name: String, report_rate_hz: u16, dpi_stages: Vec<u16>, default_stage: u8, shift_stage: u8, buttons: Vec<ButtonBinding>, crc_ok: bool }`
  - `ButtonBinding { button: u8 /* G number, 1-based */, binding: Binding }`
  - `Binding { MouseButton { n: u8 }, Key { modifiers: u8, key: u8 }, Consumer { usage: u16 }, Special { action: SpecialAction }, Macro { sector: u16, offset: u16 }, StopMacro { sector: u16, offset: u16 }, StopAllMacros, Disabled, Unknown { bytes: [u8; 4] } }`
  - `SpecialAction`: the 18 names from `binding()` in `src/main.rs` (`NoOp, TiltLeft, TiltRight, NextDpi, PreviousDpi, CycleDpi, DefaultDpi, DpiShift, NextProfile, PreviousProfile, CycleProfile, GShift, BatteryIndicator, EnableProfile, PerformanceSwitch, Host, ScrollDown, ScrollUp`) plus `Other(u8)`.
  - `ProfileSlot { sector: u16, enabled: bool }`

- [ ] **Step 1: Workspace files.** Root `Cargo.toml`: `[workspace] members = ["crates/*"]`, `resolver = "3"`, `[workspace.package]` (version 0.1.0, edition 2024, rust-version 1.100, license GPL-3.0-only), `[workspace.dependencies]` with `tavo-core/-hidpp/-ipc` paths and, at OldProject's versions: tokio, tokio-util, futures-lite, interprocess, jsonrpsee, schemars, serde, serde_json, thiserror, tracing, tracing-subscriber, tracing-appender, usage-rs, directories, widestring, windows-registry, windows, tempfile, async-hid (`=0.5.3`, `default-features = false`, features `tokio`, `win32`); plus `hidapi = "2.6"` (probe example only). Copy OldProject's `[workspace.lints]` and `[profile.dev]` / `[profile.dev.package."*"]` blocks (not the gpui ones). Copy `rust-toolchain.toml` and `.cargo/config.toml` from OldProject. `.config/nextest.toml`: test group `mouse-hardware = { max-threads = 1 }` for `package(tavo-hidpp)`. The root `Cargo.toml` has no `[package]` (virtual workspace), so `src/main.rs` stops being built; it stays in place as reference until Task 4 moves it to `crates/tavo-hidpp/examples/probe.rs`.
- [ ] **Step 2: Write failing tests** in `crates/tavo-core/src/tests.rs`:
  - `device_id_format`: `DeviceId::new(0x046D, 0xC539, 1).0 == "046d:c539/1"`.
  - `binding_json_shape`: `serde_json::to_value(Binding::Macro { sector: 6, offset: 0 })` == `{"type":"macro","sector":6,"offset":0}`.
  - `lighting_json_shape`: `Lighting::Fixed { rgb: [255, 0, 0] }` == `{"type":"fixed","rgb":[255,0,0]}`.
  - `battery_roundtrip`: serialize then deserialize a `Battery { millivolts: 4126, status: Discharging, critical: false, percent: Some(96) }` gives the same value.
- [ ] **Step 3: Run** `mise exec -- cargo nextest run -p tavo-core`. Expected: FAIL (types missing).
- [ ] **Step 4: Implement the types** listed under Interfaces across `device.rs`, `settings.rs`, `onboard.rs`, re-exported from `lib.rs`.
- [ ] **Step 5: Run** the same command. Expected: 4 passed. Also `mise exec -- cargo check --workspace` succeeds.
- [ ] **Step 6: Add mise tasks** `run:daemon` (`cargo run -p tavo-daemon --`), `run:cli` (`cargo run -p tavo-cli --`), `schema` (`env TAVO_UPDATE_SCHEMA=1`, `cargo nextest run -p tavo-ipc schema_files_are_current`). Commit: `git commit -m "Workspace and tavo-core types"`.

### Task 2: `tavo-hidpp` frames and decoders (no I/O)

**Files:**
- Create: `crates/tavo-hidpp/Cargo.toml`, `src/lib.rs`, `src/frame.rs`, `src/decode.rs`, `src/battery_curve.rs`, `src/feature_ids.rs`
- Test: `crates/tavo-hidpp/src/frame.rs`, `src/decode.rs`, `src/battery_curve.rs` (`#[cfg(test)] mod tests`)

**Interfaces:**
- Consumes: `tavo_core::{OnboardProfile, ButtonBinding, Binding, SpecialAction, Battery, ChargeStatus}`.
- Produces:
  - `frame::SHORT: u8 = 0x10`, `frame::LONG: u8 = 0x11`, `frame::SW_ID: u8 = 0x0B`
  - `frame::request(device: u8, feature_index: u8, function: u8, params: &[u8]) -> [u8; 20]`
  - `frame::Reply { Ok([u8; 16]), Error(u8 /*HID++ 2.0 code*/), Offline(u8 /*HID++ 1.0 code from 0x8F*/) }`
  - `frame::match_reply(req: &[u8; 20], frame: &[u8]) -> Option<frame::Reply>` (accepts long replies and short `0x10 dev 0x8F feat fn/sw code` errors)
  - `frame::Notification { device: u8, feature_index: u8, event: u8, payload: [u8; 16] }`, `frame::as_notification(frame: &[u8]) -> Option<Notification>` (long frames whose sw_id nibble is 0)
  - `decode::crc_ccitt(data: &[u8]) -> u16`, `decode::sector_with_crc(body: &[u8], size: usize) -> Vec<u8>`
  - `decode::binding(b: &[u8]) -> Binding`, `decode::onboard_profile(sector: u16, s: &[u8]) -> OnboardProfile`
  - `decode::report_rates_hz(flags: u8) -> Vec<u16>`
  - `decode::dpi_list(words: &[u16]) -> Vec<u16>`
  - `decode::battery(p: &[u8]) -> Battery` (percent `None`)
  - `battery_curve::Curve(Vec<(f32, f32)>)`, `Curve::parse_ghub_xml(xml: &str) -> Option<Curve>`, `Curve::percent(&self, mv: u16) -> u8`, `battery_curve::find_ghub_curve(model_dir: &str) -> Option<Curve>` (searches `C:\ProgramData\LGHUB\depots\*\{model_dir}\battery.xml`)
  - `feature_ids`: `pub const` for every ID used (`ROOT 0x0000, FEATURE_SET 0x0001, DEVICE_NAME 0x0005, BATTERY_VOLTAGE 0x1001, ADJUSTABLE_DPI 0x2201, REPORT_RATE 0x8060, COLOR_LED_EFFECTS 0x8070, ONBOARD_PROFILES 0x8100, MOUSE_BUTTON_SPY 0x8110`) and `pub fn is_forbidden(id: u16) -> bool` (true for `0x00C0..=0x00C3` and `0x00D0`)

- [ ] **Step 1: Port the existing tests** from `src/main.rs` (`request_layout`, `replies`, `rate_flags`, `battery_curve`, `profile_from_capture` with the `SECTOR1` constant) to the new names, asserting on core types: `onboard_profile(1, &s).dpi_stages == [400, 1200, 2400, 2600, 2900]`, `report_rate_hz == 500`, `name == "PROFILE_NAME_DEFAULT"`, `crc_ok`, `buttons[5].binding == Binding::Key { modifiers: 0, key: 0x6B }`, `buttons[8].binding == Binding::Macro { sector: 6, offset: 0 }`, `buttons.len() == 11`; `sector_with_crc(&[0xFF], 255)[253..] == [0xB9, 0x2A]`.
- [ ] **Step 2: Add new tests:**
  - `short_offline_error`: req `request(1, 0x05, 1, &[])`; frame `[0x10, 0x01, 0x8F, 0x05, 0x1B, 0x09, 0x00]` → `Some(Reply::Offline(0x09))`.
  - `other_sw_id_ignored`: same as an ok reply but byte 3 `0x1A` → `None`.
  - `notification_detected`: `[0x11,0x01,0x0A,0x00,0x00,0x40,…]` → `Notification { device: 1, feature_index: 0x0A, event: 0, payload[1] == 0x40 }`; a reply with sw_id `0xB` → `None`.
  - `stop_macro_binding`: `binding(&[0x10, 0x06, 0x00, 0x00]) == StopMacro { sector: 6, offset: 0 }`; `binding(&[0x80, 0x02, 0x03, 0x06]) == Key { modifiers: 3, key: 6 }`.
  - `dpi_list_expands_ranges`: `dpi_list(&[100, 0xE000 | 50, 300, 0]) == [100, 150, 200, 250, 300]`; `dpi_list(&[400, 800, 0]) == [400, 800]`.
  - `battery_flags`: `decode::battery(&[0x10, 0x1E, 0x00])` → 4126 mV, `Discharging`; `&[0x10,0x1E,0x81]` → `Full`; `&[0x10,0x1E,0x20]` → `critical`.
  - `forbidden_ids`: `is_forbidden(0x00D0) && is_forbidden(0x00C2) && !is_forbidden(0x8100)`.
- [ ] **Step 3: Run** `mise exec -- cargo nextest run -p tavo-hidpp`. Expected: FAIL.
- [ ] **Step 4: Implement** by moving the probe's functions. `dpi_list`: words until 0; a word `w >= 0xE000` means "step `w & 0x1FFF` from the previous value up to the next value" (libratbag `hidpp20_adjustable_dpi_get_sensors`). Battery flags as in the probe (kernel `hidpp20_battery_map_status_voltage`).
- [ ] **Step 5: Run** again. Expected: all pass.
- [ ] **Step 6: Commit** `"tavo-hidpp: frames and decoders"`.

### Task 3: `tavo-hidpp` transport and connection

**Files:**
- Create: `crates/tavo-hidpp/src/transport.rs` (traits + async-hid), `src/fake.rs` (behind `feature = "fake"` and `cfg(test)`), `src/connection.rs`, `src/error.rs`
- Test: `crates/tavo-hidpp/src/connection.rs` (`mod tests`)

**Interfaces:**
- Consumes: `frame::{request, match_reply, as_notification, Reply, Notification}`.
- Produces:
  - `error::HidppError { Protocol(u8), DeviceOffline, Timeout, Disconnected, Refused(String), Io(String), NoFeature(u16) }` (`thiserror`)
  - `trait FrameRead: Send + 'static { fn read(&mut self, buf: &mut [u8]) -> impl Future<Output = Result<usize, HidppError>> + Send; }` and `trait FrameWrite: Send + 'static { fn write(&mut self, frame: &[u8]) -> impl Future<Output = Result<(), HidppError>> + Send; }`
  - `async transport::open_receiver(backend: &async_hid::HidBackend, vid: u16, pid: u16) -> Result<(impl FrameRead, impl FrameRead, impl FrameWrite), HidppError>`: long collection (usage page `0xFF00`, usage `0x0002`) reader and writer, short collection (usage `0x0001`) reader; uses `DeviceInfo::matches`
  - `Connection::spawn(long: impl FrameRead, short: impl FrameRead, write: impl FrameWrite) -> Connection`: one tokio task per reader feeding one channel; the writer sits behind a `tokio::sync::Mutex`
  - `async Connection::request(&self, device: u8, feature_index: u8, function: u8, params: &[u8]) -> Result<[u8; 16], HidppError>`: one request in flight per device index at a time (a `tokio::sync::Mutex` per index), 2 s timeout
  - `Connection::notifications(&self) -> tokio::sync::broadcast::Receiver<Notification>` (capacity 256)
  - `fake::scripted(exchanges: Vec<(Vec<u8> /*expected write prefix*/, Vec<(Collection, Vec<u8>)> /*frames to return*/)>) -> (FakeRead, FakeRead, FakeWrite, FakeControl)`, `Collection { Long, Short }`; `FakeControl::push(Collection, Vec<u8>)` for unsolicited frames, `FakeControl::unplug()` makes reads fail, `FakeControl::writes() -> Vec<Vec<u8>>` records what was sent.

- [ ] **Step 0: Hardware check of async-hid, with the user's OK and G HUB quit.** `crates/tavo-hidpp/tests/hardware.rs`, `#[ignore]` test `async_hid_opens_receiver`: `open_receiver(&HidBackend::default(), 0x046D, 0xC539)`, write `request(1, 0, 1, &[0, 0, 0x5A])`, expect a long reply with `payload[2] == 0x5A` within 2 s. Run `mise exec -- cargo nextest run -p tavo-hidpp async_hid_opens_receiver --run-ignored only`. If it can't open or read the collections, stop and report: the fallback is `hidapi` in app code too, which needs the user's decision.
- [ ] **Step 1: Write failing tests** (tokio tests, fake transport):
  - `request_gets_reply`: script write `[0x11,0x01,0x00,0x1B]` → reply `[0x11,0x01,0x00,0x1B,0x04,0x02,…]`; `request(1, 0, 1, &[0,0,0x5A])` returns payload starting `[4, 2]`.
  - `notification_between_request_and_reply_is_broadcast`: before the reply, push `[0x11,0x01,0x0A,0x00,0x00,0x40,…]`; request still returns its reply and a `notifications()` receiver gets the spy event.
  - `offline_error_on_short_collection`: short transport returns `[0x10,0x01,0x8F,0x00,0x1B,0x09,0]` → `Err(DeviceOffline)` in under 2 s.
  - `no_reply_times_out`: nothing scripted → `Err(Timeout)` after ~2 s (use `tokio::time::pause`).
  - `unplug_fails_pending`: `unplug()` while a request waits → `Err(Disconnected)`.
- [ ] **Step 2: Run** `mise exec -- cargo nextest run -p tavo-hidpp connection`. Expected: FAIL.
- [ ] **Step 3: Implement** on async-hid. Reader tasks forward every frame to a `tokio::sync::mpsc` channel; a dispatcher task completes the waiting request via `match_reply` and broadcasts `as_notification` matches. On a read error the dispatcher fails all waiters with `Disconnected` and stops.
- [ ] **Step 4: Run** again. Expected: 5 passed.
- [ ] **Step 5: Commit** `"tavo-hidpp: connection with reply/notification split"`.

### Task 4: `tavo-hidpp` `Device` API, safety gates, flash writer, probe example

**Files:**
- Create: `crates/tavo-hidpp/src/device.rs`, `src/flash.rs`, `src/fixtures.rs` (`cfg(any(test, feature = "fake"))`: the G502 feature table and replies as hex)
- Move: `src/main.rs` → `crates/tavo-hidpp/examples/probe.rs` unchanged in behaviour: it stays standalone `hidapi` code (user), not built on the library; `hidapi` is a dev-dependency of `tavo-hidpp`
- Test: `crates/tavo-hidpp/src/device.rs`, `src/flash.rs` (`mod tests`), `crates/tavo-hidpp/tests/hardware.rs` (`#[ignore]`)

**Interfaces:**
- Consumes: `Connection`, `decode::*`, `feature_ids::*`, core types.
- Produces:
  - `Device::open(conn: Arc<Connection>, index: u8) -> Result<Device, HidppError>`: reads protocol version (IRoot fn 1), the feature table (IFeatureSet fn 0/1, keeping each feature's type flags), the name (DEVICE_NAME), and builds `Capabilities` (DPI list via 0x2201 fn 1, rates via 0x8060 fn 0, zones/effects via 0x8070 fn 0/1/2, button count via 0x8110 fn 0)
  - `Device::info(&self, id: DeviceId, link: Link) -> DeviceInfo`
  - `async fn call(&self, feature: u16, function: u8, params: &[u8]) -> Result<[u8; 16], HidppError>`: returns `Refused` for `is_forbidden(feature)`, for features whose type flags have `0x40` (hidden) or `0x20` (engineering) set, and for flash-writing functions (0x8100 fn 6/7/8); `NoFeature` when absent
  - `dpi() / set_dpi(dpi: u16) -> Result<u16, _>` (reads back), `report_rate_hz() / set_report_rate(hz: u16) -> Result<u16, _>` (refuses values not in `report_rates_hz`; does **not** switch mode), `mode() / set_mode(Mode)`, `set_lighting(zone: u8, Lighting)` (effect index looked up by ID; byte 12 = 0, never persist), `battery() -> Battery` (percent from `find_ghub_curve("g502_wireless")` when discharging and available, else `None`; the model dir comes from a small table keyed by wireless PID, `shortcut:` comment), `profile_directory() -> Vec<ProfileSlot>`, `read_sector(sector: u16) -> Vec<u8>`, `onboard_profile(sector: u16) -> OnboardProfile`, `spy(enabled: bool)`
  - `flash::FlashWriter` (one per device, owned by whoever owns the `Device`): `write_macro(&mut self, dev: &Device, sector: u16, body: &[u8]) -> Result<(), HidppError>` and `set_binding(&mut self, dev: &Device, button: u8, binding: [u8; 4]) -> Result<PathBuf /*backup*/, HidppError>`. Both refuse sector 0, `>= 0x100`, and (for `write_macro`) profile sectors; `set_binding` refuses a profile with a bad CRC, backs up to `captures/backup-sector{n}-{unix}.hex`, writes, reloads (fn 3 `[0, slot]`), and reads back. Rate limit: refuse if the last flash write was under 2 s ago or 16 sectors were written in the last 10 minutes.

- [ ] **Step 1: Fixtures.** `fixtures.rs`: `fixtures::g502() -> (FakeRead, FakeRead, FakeWrite, FakeControl)`, a `fake::scripted` script answering the G502's feature enumeration exactly as `docs/g502-features.md` (29 features with their type flags), plus replies seen in captures 002/005 for 0x8070 fn 0/1/2, 0x8060 fn 0 (`0x8B`), 0x8110 fn 0 (`0x0B`).
- [ ] **Step 2: Write failing tests:**
  - `opens_g502_capabilities`: `Device::open` on the fixture → `report_rates_hz == [1000, 500, 250, 125]`, 2 zones (Primary, Logo) each with effects `[Off, Fixed, Cycle, Breathing]`, `buttons == Some(11)`, `onboard_profiles && battery`.
  - `refuses_dfu_and_engineering`: `call(0x00D0, 0, &[])` → `Refused`; `call(0x1802, 0, &[])` (flags `0x60` in the fixture) → `Refused`; `call(0x8100, 7, &[..])` → `Refused`. The fake records no write for any of them.
  - `lighting_never_persists`: `set_lighting(0, Fixed { rgb: [255,0,0] })` writes exactly `11 01 07 3b 00 01 ff 00 00 02` followed by zeros (byte 16 = param 12 = `00`).
  - `rate_outside_list_refused`: `set_report_rate(333)` → `Refused`, no write.
  - `flash_refuses_profile_sector_for_macro`: directory fixture lists sector 1 → `write_macro(dev, 1, …)` → `Refused`; sector 0 → `Refused`.
  - `flash_rate_limited`: two `write_macro` calls within 2 s (paused time) → second `Refused`.
- [ ] **Step 3: Run** `mise exec -- cargo nextest run -p tavo-hidpp device flash`. Expected: FAIL.
- [ ] **Step 4: Implement** `Device` and `FlashWriter` (write sequence as `write_sector` in the probe: fn 6 `[sector][0000][size]`, 16-byte fn 7 chunks padded with `FF`, fn 8, read back). Flash functions go through a private `call_unchecked` used only by `flash.rs`.
- [ ] **Step 5: Run** again. Expected: all pass.
- [ ] **Step 6: Probe example and hardware tests.** `git mv src/main.rs crates/tavo-hidpp/examples/probe.rs`; keep its code and `hidapi`, fix only paths (e.g. `captures/` backups relative to the repo root) so `cargo run -p tavo-hidpp --example probe` works; its unit tests keep running as example tests. `tests/hardware.rs`: `#[ignore]` read-only tests (open, capabilities, battery, onboard profile CRC ok, **`read_sector` in host mode**, then restore onboard mode). Ask the user before running `mise exec -- cargo nextest run -p tavo-hidpp --run-ignored only` with G HUB closed; record the host-mode `memoryRead` result in `docs/protocol.md`.
- [ ] **Step 7: Commit** `"tavo-hidpp: Device API, safety gates, flash writer, probe example"`.

### Task 5: `tavo-ipc` (copied from `oldproject-ipc`)

**Files:**
- Copy from OldProject's `crates/oldproject-ipc/src/` and rename `oldproject`→`tavo`: `instance.rs`, `lock.rs`, `lifecycle.rs`, `autostart.rs`, `win32.rs`, `schema.rs`, `test_util.rs`, `transport/{mod,client,framing,listener,server}.rs`
- Do not copy: `state.rs` (OldProject GUI state)
- Rewrite: `crates/tavo-ipc/src/types.rs`, `src/api.rs`, `src/lib.rs`
- Create: `schema/tavo.openrpc.json`, `schema/tavo.schema.json`, `schema/README.md` (generated)

**Interfaces:**
- Consumes: core types.
- Produces:
  - Env vars `TAVO_INSTANCE`, `TAVO_CONFIG_DIR`, `TAVOD_PATH`, `TAVO_UPDATE_SCHEMA`; autostart value `"tavo"`; `PROTOCOL_VERSION = "0.1.0"`
  - `types`: `DaemonInfo` (as OldProject's), `DevicesReply { ghub_running: bool, devices: Vec<DeviceInfo> }`, `OnboardReply { directory: Vec<ProfileSlot>, profile: OnboardProfile }`, `Topic { Devices, Battery, Buttons }`, `Event { DeviceAdded { device: DeviceInfo }, DeviceRemoved { id: DeviceId }, GhubRunning { running: bool }, Battery { id: DeviceId, battery: Battery }, Buttons { id: DeviceId, pressed: Vec<u8> } }`, `ErrorCode` with `DeviceNotFound, DeviceOffline, Refused, GhubRunning, Hidpp`
  - `#[rpc(server, client)] trait TavoApi`: `daemon.info`, `daemon.shutdown`, `devices.list -> DevicesReply`, `device.dpi(id) -> u16`, `device.set_dpi(id, dpi) -> u16`, `device.report_rate(id) -> u16`, `device.set_report_rate(id, hz) -> u16` (switches to host mode first when needed, as the spec's *Mode* says), `device.mode(id) -> Mode`, `device.set_mode(id, mode)`, `device.set_lighting(id, zone, lighting)`, `device.battery(id) -> Battery`, `device.onboard_profile(id, sector: Option<u16>) -> OnboardReply`, `device.spy(id, enabled: bool)` (enabling switches to host mode and starts button reporting; disabling stops it and restores onboard mode), `debug.macro_write(id, sector, body: Vec<u8>)`, `debug.bind(id, button: u8, binding: [u8; 4]) -> String /*backup path*/`, `subscribe(topics: Vec<Topic>)` sending `Event`s, snapshot first (current devices for `Devices`)

- [ ] **Step 1: Copy and rename;** keep the copied tests; delete tests that only cover `state.rs` types.
- [ ] **Step 2: Write failing test** `schema_files_are_current` (copied, pointing at `schema/tavo.*.json`) plus `method_names_listed`: `method_names()` contains `"devices.list"`, `"device.set_lighting"`, `"debug.bind"`.
- [ ] **Step 3: Run** `mise exec -- cargo nextest run -p tavo-ipc`. Expected: FAIL (API not written, schema missing).
- [ ] **Step 4: Implement** `types.rs` and `api.rs` per Interfaces, following OldProject's wire-type rules (internally tagged `"type"`, `snake_case`, doc comment on every field).
- [ ] **Step 5: Generate the schema** with `mise run schema`, then run the crate's tests. Expected: all pass.
- [ ] **Step 6: Commit** `"tavo-ipc: daemon contract copied from oldproject-ipc"`.

### Task 6: `tavod`

**Files:**
- Copy and adapt from OldProject's `crates/oldproject-daemon/src/`: `args.rs`, `logging.rs`, `console_win.rs`, `procs_win.rs` (process list), and the lock/IPC/shutdown parts of `main.rs`
- Create: `crates/tavo-daemon/src/devices.rs` (device manager), `src/ghub.rs` (G HUB guard), `src/battery_log.rs`, `src/rpc.rs`
- Test: `crates/tavo-daemon/src/devices.rs`, `src/rpc.rs` (`mod tests`), `crates/tavo-daemon/tests/lifecycle.rs` (copied, adapted)

**Interfaces:**
- Consumes: `tavo_hidpp::{Connection, Device, FlashWriter, transport, fake}`, `tavo_ipc::{TavoApiServer, Event, …}`.
- Produces:
  - `ghub::agent_running(procs: &[String]) -> bool` (case-insensitive `lghub_agent.exe`; `lghub_updater.exe` alone is false)
  - `DeviceManager::start(opener: Arc<dyn Opener>, events: broadcast::Sender<Event>) -> DeviceManager`, where `trait Opener: Send + Sync { fn processes(&self) -> Vec<String>; fn open_receivers(&self) -> BoxFuture<'_, Vec<(u16 /*pid*/, Arc<Connection>)>>; fn changes(&self) -> BoxStream<'static, ()>; }` (real: async-hid `HidBackend::enumerate` + `HidBackend::watch` for `changes`, ToolHelp for `processes`; tests: fake)
  - `DeviceManager::get(&self, id: &DeviceId) -> Result<Arc<ManagedDevice>, ErrorCode>`, `ManagedDevice { device: Device, flash: Mutex<FlashWriter>, spy_owner: Mutex<Option<jsonrpsee::ConnectionId>> }`
  - `battery_log::BatteryLog::open(path: PathBuf) -> BatteryLog` appending `unix_secs,millivolts,status` lines to `battery-{vid}-{pid}-{index}.csv` in the instance's data folder (`Paths`); `BatteryLog::record(&mut self, at: u64, b: &Battery)`; `battery_log::learned_curve(samples: &[(u64, u16, ChargeStatus)]) -> Option<Curve>`: uses the most recent complete discharge (a `Full` sample, then only `Discharging` samples, ending at a `critical` sample or ≤ 3500 mV); curve rows are (volts, minutes since full), so `Curve::percent` gives the share of discharge time left. The daemon fills `Battery::percent` from the learned curve when `Device::battery` returned `None`.
  - Rescan on every `changes()` item (async-hid's device-notification watch) and when a connection fails; a 2 s timer only checks for G HUB. A rescan opens/closes receivers, probes indexes 1–6 (and wired), and emits `DeviceAdded`/`DeviceRemoved`/`GhubRunning`; battery poll every 5 min emitting `Battery`.
  - On open: a device found in host mode is set to onboard. On shutdown: spy off, onboard mode, within the copied shutdown budget.
  - `--no-hid` and instance `dev` use an `Opener` that finds nothing.

- [ ] **Step 1: Write failing tests:**
  - `ghub_guard`: `agent_running(&["LGHUB_AGENT.EXE".into()])` true; `&["lghub_updater.exe".into()]` false.
  - `ghub_appearing_closes_devices` (Review Focus 1): fake opener with the G502 fixture; after the first scan `devices.list` has 1 device; make `processes()` include `lghub_agent.exe`; after the next 2 s G HUB check (paused time) the list is empty, `ghub_running` true, and `DeviceRemoved` + `GhubRunning { running: true }` were sent.
  - `unplug_removes_device` (Review Focus 3): `FakeControl::unplug()` → the failed connection triggers a rescan that emits `DeviceRemoved`.
  - `host_mode_reset_on_open`: fixture answers getOnboardMode with `02` → manager sends setOnboardMode `01` during open.
  - `spy_stops_when_client_disconnects` (Review Focus 4): an RPC test client calls `device.spy(id, true)`, then drops its connection → fake records spy stop (0x8110 fn 2) and setOnboardMode `01`.
  - `learned_curve_from_full_discharge`: samples Full@4186 mV t=0, Discharging 4000@t=600 s, 3800@t=1200 s, critical 3500@t=1800 s → `Some(curve)` with `curve.percent(4000) == 67` (the first sample at or below 4.0 V is 10 of 30 minutes in); samples with no `Full` start → `None`.
  - `set_report_rate_switches_to_host`: fixture in onboard mode → `device.set_report_rate(id, 500)` writes setOnboardMode `02` then setReportRate `02`, returns 500.
- [ ] **Step 2: Run** `mise exec -- cargo nextest run -p tavo-daemon`. Expected: FAIL.
- [ ] **Step 3: Implement** the manager, guard and RPC handlers. Spy is tied to the requesting connection: stop it when that connection's subscription or socket ends.
- [ ] **Step 4: Run** again. Expected: all pass; copied `tests/lifecycle.rs` passes with `--no-hid`.
- [ ] **Step 5: Commit** `"tavod: device manager, G HUB guard, RPC"`.

### Task 7: `tavo` CLI

**Files:**
- Create: `crates/tavo-cli/Cargo.toml` (bin `tavo`), `src/main.rs`, `src/cli.rs`, `src/render.rs` (copy structure from `oldproject-cli`)
- Test: `crates/tavo-cli/src/render.rs` (`mod tests`)

**Interfaces:**
- Consumes: `tavo_ipc::{TavoApiClient, lifecycle::*, connect}`, core types.
- Produces commands: `devices` (list + capabilities), `dpi [N]`, `rate [HZ]` (prints the host-mode warning after a change: `"Mouse is in host mode: buttons G6 and up won't work until \`tavo mode onboard\` or the daemon stops."`), `mode [onboard|host]`, `led [ZONE COLOR|off]`, `battery`, `profile [SECTOR]`, `spy [SECONDS]` (subscribes to `Buttons`, default 15), `debug macro-write SECTOR HEX`, `debug bind GN HEX8`, `daemon start|stop|status`. `--device ID` picks a device when there's more than one; with exactly one it's implied. Commands start the daemon if it isn't running (copied `connect_or_start`).

- [ ] **Step 1: Write failing tests** for `render`: `render_battery(&Battery { millivolts: 4126, status: Discharging, critical: false, percent: Some(96) })` == `"voltage: 4126 mV\nstatus: discharging\ncharge: 96%\n"`; with `percent: None` the last line is `"charge: unknown (no curve yet)\n"`; `render_profile` on the decoded `SECTOR1` profile contains `"DPI stages: 400 / 1200 / 2400 / 2600 / 2900"` and `"G9: macro at sector 6, offset 0"`; `render_devices` with `ghub_running: true` starts with `"G HUB is running"`.
- [ ] **Step 2: Run** `mise exec -- cargo nextest run -p tavo-cli`. Expected: FAIL.
- [ ] **Step 3: Implement** `cli.rs` (usage-rs), `render.rs`, `main.rs` (current-thread runtime as in `oldproject-cli`).
- [ ] **Step 4: Run** again. Expected: all pass.
- [ ] **Step 5: Commit** `"tavo CLI"`.

### Task 8: Docs and end-to-end check

**Files:**
- Modify: `CLAUDE.md` (Architecture table, crate rules, Tasks table, "Running it safely" adapted from OldProject), `docs/re-workflow.md` (probe now at `cargo run -p tavo-hidpp --example probe`)

- [ ] **Step 1: Update the docs** listed above.
- [ ] **Step 2: Full checks:** `mise run lint`, then `mise run test`, then `mise run build`. Expected: no errors (warnings allowed).
- [ ] **Step 3: End-to-end on the real mouse, with the user's OK and G HUB quit:** `mise run run:cli -- devices`, `dpi 1600`, `dpi 800`, `led 0 00ff00`, `battery`, `profile`, `rate 500` then `mode onboard`, `spy 20` (user presses buttons), `daemon stop`. Expected: same results as the probe gave; after `daemon stop` the mouse is in onboard mode (`probe rate` shows `mode: onboard`).
- [ ] **Step 4: Commit** `"Docs for the workspace; end-to-end check done"`.
