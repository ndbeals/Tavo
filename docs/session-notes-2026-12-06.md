# Session notes, 2026-12-06: Fixed brightness and DPI lights (D10)

Written at the end of a session; nothing here is committed. Read this, then continue.

## State of the working tree
- All changes below are uncommitted, in the working tree of `main`. Another Claude session also works in this tree (it committed `dd6368f`, `1470bed` and left other edited files, e.g. battery_log.rs, focus_win.rs, games.rs). Don't stage its files.
- The daemon and window are stopped. The last build is current (`mise run build` passed ~13:38 UTC).
- Disk: H: filled up once (build cache damaged; `mise run run:gui` then failed with E0462 / "invalid metadata"). Workaround: run `target\debug\tavo-gui.exe` directly. If builds act odd, `touch` the edited source (a stale core rlib once hid a field).
- Only test runs so far: hidpp, core, config, cli suites, schema, one GUI settings test. NOT run: tavo-daemon tests, the rest of tavo-gui tests. The user asked for fewer test runs.

## 1. Fixed lighting brightness (done, untested on the mouse)
- `Lighting::Fixed { rgb, brightness }` (tavo-core settings.rs); `#[serde(default = "full")]` so old JSON reads as 100. `check()` enforces 1..=100. `LIGHTING_FULL = 100`.
- The mouse has no brightness byte for Fixed (frame is `[r][g][b][02]`), so `tavo-hidpp` `set_lighting` scales the RGB: `(c * b + 50) / 100` (100 % is byte-exact). Not tried on hardware.
- Config files: `brightness` optional for `fixed`, only written when != 100; required for cycle/breathing. Error text and BRIGHTNESS_DOC updated.
- GUI: `fields_for(Fixed)` has brightness; ipc.rs passes it through. Daemon `stored()` keeps it. CLI `render` shows `N%` when != 100. Schema regenerated; docs/protocol.md has a line on it.
- Skipped: the window's mouse drawing (`drawn_colour`) does not dim for Fixed. `graphify update .` not run.

## 2. DPI lights (D10): works on hardware now
- Cause of "no DPI lights": the daemon keeps the mouse in host mode, where the firmware doesn't show the DPI level. G HUB sends LED_CONTROL (feature 0x1300, index 8) after each DPI change.
- Built: setting `dpi_lights` (Settings > Devices, switch enabled). `DeviceManager::show_dpi_level(id, stage_index)`, `Device::show_dpi_level` / `release_dpi_lights` (hidpp), `DpiSink::set_dpi(id, dpi, stage: Option<usize>)`, the profile engine's DPI write also shows the level. Level = stage position from 1; stages past 5 show nothing; failures are only logged.
- Sequence that works (from captures 002/003; requests, not replies): fn0, fn1 for LED 0,1,2, fn2, fn3 with `01` (software takes the lights), fn6 with `01`, then fn5 `01 00 02 00 NN`. My first try sent fn3 with no param and fn5 was refused (HID++ error 0x02). `release_dpi_lights` sends fn3 `00` once, called at daemon shutdown before onboard mode (G HUB did the same in capture 003).
- User confirmed on the real mouse: "that did it". NOT yet confirmed: whether the lights go dark by themselves after a few seconds (G HUB sends `01 00 01` ~3 s later; not implemented), whether the lights return to the firmware's behaviour after `daemon stop`.
- Limits: switching `dpi_lights` off at runtime doesn't release the lights; a killed daemon leaves them under software control until a power cycle. Docs updated (followups.md, plans/2026-12-05-daemon-additions.md D10). The unit test `dpi_level_goes_to_led_control_only_for_levels_1_to_5` covers the frames.

## 3. Open question: colours after quitting the daemon
User saved a profile to the mouse (slot 1) with #1E3A8A for both zones, then in host mode set #FF6B6B, quit the daemon, and the mouse kept #FF6B6B. They power-toggled the mouse and it still showed #FF6B6B (the user later said "I might be wrong" about this, so re-check it).
- Save to mouse never writes lighting: the LED area of the slot isn't decoded (save.rs/compile.rs). Backups of sector 1 before each of today's five saves (`%LOCALAPPDATA%\tavo\data\backups\backup-sector1-*.hex`) contain neither #1E3A8A nor #FF6B6B. They hold two cycle records after the name: `03 00 00 00 00 00 1f40 0a 00 00` (8000 ms, 10 %) and `03 00 00 00 00 00 3e80 28 00 00` (16000 ms, 40 %), the same as G HUB's startup capture.
- Host-mode colours are sent with persist = 0 (code refuses persist != 0). docs/protocol.md says RAM only, but that only rests on G HUB sending 00. If the colour really survived a power toggle, either this mouse stores it anyway (flash wear on every profile switch) or the switch doesn't reset the LED controller. Unverified; no daemon was running at the time (log: stopped 13:40:42).
- Ideas, not started: (a) decode the slot's two cycle records and, at daemon stop, send them back (restore the slot's own lighting); (b) a persistence test: leave the mouse off ~10 min or use a unique colour, check after a power cycle; (c) decode and write LED bytes in "Save to mouse".

## Safety reminders (from CLAUDE.md)
- Real mouse = default instance. Ask before starting the daemon, probe or hardware tests. G HUB must stay closed. Don't touch firmware-update features (0x00C2, 0x00D0). Stop the daemon and window before rebuilding (Windows locks the .exe).
- `tavo daemon start` via a piped shell can hang (daemon inherits the pipe); give it a timeout.
