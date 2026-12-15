# tavo architecture: design

**Date:** 2026-12-03 · **Size:** several projects; this doc is the umbrella design, with project 1 (Foundation)
detailed enough to plan. Decisions the user made are marked **(user)**. Everything else is the designer's
proposal, approved with this document, or is marked as left to the builder.

## Intent

Replace Logitech G HUB's **functionality** for Logitech HID++ mice **(user)**, starting with the user's G502
LIGHTSPEED. Not a UI/UX copy: the user finds G HUB's UI ugly and wasteful, but a few parts are worth keeping,
such as the mouse picture with its button editor **(user)**. Go beyond G HUB where it's weak, starting with
profiles: G HUB profiles can't share settings, have no inheritance, and are hard to find in its GUI **(user)**.

Shape, copied from OldProject **(user)**: a headless **daemon** owns the mouse and runs macros; a **CLI**
and a **GUI** are clients that talk to it over IPC.

Everything the protocol work found so far is in `docs/protocol.md` (decoded HID++ calls), `docs/g502-features.md`
(the G502's feature table) and `docs/re-workflow.md` (capture/decode/replay). Today's `src/main.rs` is a single-file
probe tool that proves each feature against the real mouse.

## Goals, non-goals, anti-goals

**Goals**
- Any Logitech HID++ 2.0 mouse, through a LIGHTSPEED/Unifying receiver or wired **(user)**. The daemon reads
  each mouse's feature table and offers only what it supports. Only the G502 LIGHTSPEED is tested; others count as
  "should work" until someone tries one.
- Everything G HUB does for a mouse: DPI stages and DPI shift, report rate, lighting per zone, button assignments,
  the four G HUB macro kinds plus typed text, battery, onboard profiles, and every G HUB profile trigger **(user)**.
- Profiles with single-parent inheritance and fallbacks (below).
- Hand-editable config: TOML 1.1, multi-line inline tables for nesting by default **(user)**.
- Things G HUB can't do that the protocol work proved: on-board repeat-while-held macros, on-board
  repeat-until-cancelled macros with a stop button.

**Non-goals**
- Keyboards, headsets and other G devices **(user)**: per-key lighting and audio are undecoded protocols.
- Importing G HUB's profiles **(user: start fresh)**.
- Games controlling the lighting (LIGHTSYNC game integrations), screen-sampling lighting.
- Linux and macOS **in project 1** **(user)**. They are real targets, not someday: the user will certainly run it on
  Linux, and macOS should then be little extra work. Porting is its own project after Windows works. Until then keep
  the habits that make it cheap: cross-platform libraries (`async-hid`, `interprocess`, tokio), OS code behind
  `cfg(target_os)` inside the crate that needs it, the same API on every OS. Known porting work: udev rule for
  hidraw access; Linux's `hid-logitech-dj` driver gives each paired mouse its own hidraw node, so "receiver + index"
  looks different there (Solaar handles it); autostart (systemd user service, LaunchAgent); typing for macros
  (`uinput`, CGEvent); focused-app detection (X11, Wayland per desktop, macOS); G HUB guard and battery path per OS.

**Anti-goals** (failures even if it works)
- Bricking the mouse, or wearing out its flash: any write to the firmware-update features, or flash writes in a loop.
- A macro or keystroke firing when the user didn't ask for it, or one that can't be stopped (the `03` macro
  without a stop button ran until the mouse was switched off).
- Fighting G HUB for the mouse: two programs talking to it at once gives unpredictable results.
- Input lag: a slow client, config save or log write delaying button handling or macros.
- Copying G HUB's UX.

## Constraints

- AGPL-3.0-only **(user, 2026-12-15; was GPL-3.0-only, same as OldProject)**. Code copied from OldProject needs no extra notice.
- Windows first, Linux and macOS after (see Non-goals). Rust edition 2024, toolchain pinned in `rust-toolchain.toml` (copy OldProject's; `mise.toml`
  already expects that file, which is missing today).
- Every tool pinned in `mise.toml`; `mise install` on a fresh clone must be enough.
- The mouse safety rules in `CLAUDE.md` apply to all code, tests and agents.
- GUI: gpui-kit with its `gpui-fast` backend **(user)**, following OldProject and `../oldproject`, and
  OldProject's `docs/superpowers/specs/2026-12-02-gpui-theming-research.md`.
- UI design happens in Stitch first (`CLAUDE.md`, `stitch-project` skill), driven by the user (see project 4).

## Approaches

**Reuse from OldProject (user picked 1)**
1. **Copy and adapt**: copy OldProject's plumbing crates and patterns, rename them, strip OldProject-specific parts.
   Fastest, one convention across both projects; the copies drift and fixes must be made twice.
2. Shared crates in their own repo used by both: one place to fix bugs, but OldProject must be refactored first,
   and every plumbing change spans two repos while both move fast.
3. Write fresh with OldProject as reference: cleanest fit, slowest.
Option 1 now; once both projects settle, still-identical parts can move to shared crates as a separate task.

**Device scope (user picked 2)**: G502 only (hard-codes one mouse) / **any HID++ mouse, capabilities from the
feature table** / all G devices (new undecoded protocols).

**Profile parents (user picked 1)**: **one parent each** / several parents or layers (needs a conflict rule and a
GUI to show it). One parent can grow into layers later without breaking files.

## Architecture

| crate | kind | role | depends on |
|---|---|---|---|
| `tavo-core` | lib | shared types: devices, capabilities, settings, profiles, wire vocabulary | — |
| `tavo-hidpp` | lib | HID++ protocol: transport, request/reply matching, features, safety checks | core |
| `tavo-ipc` | lib | daemon ↔ client contract (copied from `oldproject-ipc`) | core |
| `tavo-config` | lib | config file format: reading, checking, patching TOML 1.1 text (project 2) | core |
| `tavo-daemon` | bin `tavod` | owns the mouse, applies profiles, runs macros, stores config | core, hidpp, ipc, config |
| `tavo-cli` | bin `tavo` | CLI client | core, ipc |
| `tavo-gui` | bin `tavo-gui` | GUI client, with a `fake` feature for a fake daemon (project 4) | core, ipc |
| `tavo-tray` | bin | small tray process, an ordinary IPC client (project 5) | core, ipc |

Rules carried over from OldProject: only the daemon links `tavo-hidpp` and `tavo-config`; the daemon depends on
nothing GPUI; clients only see core types over IPC.

### Host mode and onboard fallback

- While the daemon runs, it keeps each mouse in **host mode** (ONBOARD_PROFILES `setOnboardMode(2)`) with button
  reporting on (MOUSE_BUTTON_SPY start), applies the resolved profile's settings to RAM (no flash), and runs
  macros and software button actions itself, typing through the OS (`SendInput`).
- This "always host mode" behaviour starts in **project 3**, when the daemon can handle buttons G6+ itself. In host
  mode those buttons only go to software, so taking host mode earlier would break DPI shift, cycle DPI, G-keys and
  on-board macros while the daemon runs. Before project 3 see *Project 1: Foundation → Mode*.
- When the daemon stops (or the mouse is used on another PC), the mouse falls back to its **onboard profile**.
  On shutdown the daemon stops button reporting and puts the mouse back in onboard mode, as G HUB does.
- "Save to mouse" writes a chosen profile, with inherited settings filled in, into an onboard slot, plus any
  macros the firmware can run. Only when the user asks: one flash write per sector per save.

### Profiles

- A profile stores only what it changes. **Every setting is either set or inherited**; a setting is one button
  assignment, one DPI stage, the DPI-shift value, report rate, one lighting zone, one macro.
- **One parent each, rooted at `Default`** **(user)**. Resolving a setting walks up to `Default`; below `Default`
  the last fallback is the mouse's own onboard behaviour. Changing a parent changes every child that doesn't
  override that setting.
- G-Shift is a temporary child profile active while its button is held, so it inherits like everything else.

**Triggers: everything G HUB has (user)**

| # | Trigger | Behaviour |
|---|---|---|
| 1 | Game scan | Finds installed Steam, Epic and GOG games and offers to link profiles to them |
| 2 | App link | One or more `.exe` paths **or folders** per profile (the user's own G HUB data links a folder) |
| 3 | Default | Active when no link matches |
| 4 | Persistent profile | Pins one profile; auto-switching off |
| 5 | Per-app switching off | Profile stays editable but never auto-activates |
| 6 | Manual pick | GUI, CLI (picking from the tray moved out of project 5) |
| 7 | Profile cycle button | Cycles the profiles linked to the current app |
| 8 | Onboard profile cycle button | Cycles the mouse's onboard slots; works without software |
| 9 | G-Shift | Alternate button set while held |
| 10 | Lighting lock | A profile's lighting can be locked across profiles |

Designer's calls: a link matches when its app is **in focus** by default, with "while running" per link (sources
disagree on G HUB's behaviour); when two links match, the most recently focused app wins; extra buttons beyond
G HUB: "select profile X" and "previous profile".

**Finding profiles**: search by profile name and by linked app, plus a tree view; inherited settings shown
dimmed with their source.

### Config

TOML 1.1, multi-line inline tables for nesting by default **(user)**, in files the user can edit by hand and keep in
git. The GUI's edits patch the text in place so comments and order survive, as OldProject does (`toml_edit`,
`notify` for hand edits, backups and undo in the daemon's config store). File layout and names are project 2's
design.

## Projects and order (user agreed)

| # | Project | Done when | Rough size |
|---|---|---|---|
| 1 | Foundation | below | 2–3 days |
| 2 | Profiles | TOML 1.1 config, profile tree with inheritance, all triggers, automatic switching | 3–4 days |
| 3 | Buttons and macros | host-mode button engine, the four macro kinds, G-Shift, "Save to mouse" (profiles and macros) | 3–4 days |
| 4 | GUI | see below | weeks; user-paced |
| 5 | Tray | tray process ([design](2026-12-04-tray-design.md)) | 1 day |

Each later project gets its own short design before it's built.

**Project 4 is different (user)**: the user drives the UI design in Stitch through many rounds of feedback **before
any Rust GUI code is written**. Stitch HTML is a reference only; the window is built by hand in gpui-kit.

## Project 1: Foundation

**Done when**: `tavod` runs, finds the G502, and `tavo` can do through the daemon everything `src/main.rs` does
today (features, `dpi`, `rate`, `led`, `battery`, `profile`, `spy`), with `macro-write` and `bind` behind a
clearly marked debug command.

**Workspace**
- `Cargo.toml` becomes a workspace (`crates/*`), with OldProject's workspace settings: shared dependencies, lints
  (`unsafe_code = "deny"`, clippy `all` = warn), dev profile tuned for fast debug builds. Add `rust-toolchain.toml`
  and `.cargo/config.toml` (sccache) as in OldProject; keep `mise.toml`'s tasks working.
- `src/main.rs` moves to `crates/tavo-hidpp/examples/probe.rs` (OldProject keeps a probe example the same way),
  rebuilt on the library, so the step-by-step hardware probe keeps working without the daemon.

**`tavo-hidpp`**
- Port of everything `src/main.rs` proved, as a library: frame building, reply matching (ignoring notifications and
  other programs' replies), feature lookup, and the decoders and their tests (profile sector, CRC-16/CCITT, button
  bindings, report-rate flags, battery curve).
- A reader task that separates replies from notifications, so one connection can serve requests and deliver
  events (button reports, battery, LED sync, device connect/disconnect) at the same time. The single-request
  `call()` loop in `main.rs` doesn't do this.
- Devices behind a receiver (indexes 1–6) and wired devices. Device arrival and removal are reported.
- **Only the feature versions the G502 has, in project 1 (designer's call, from the builder check)**: `0x2201`
  DPI, `0x8060` report rate, `0x8070` lighting, `0x1001` battery, `0x8100`, `0x8110`. Other mice use `0x2202`,
  `0x8061`, `0x8071`, `0x1000`/`0x1004`; writing those untested would send setting writes to hardware nobody has
  tried. Mice with only those versions show fewer settings until someone with such a mouse adds and tests them.
  The capability types in `tavo-core` describe *what* a mouse can do (DPI list, rates, zones and effects), not
  which feature version does it, so adding versions later doesn't change the wire types.
- **Capabilities** built from the feature table: which of DPI, report rate, lighting zones/effects, onboard
  profiles, button reporting and battery the mouse has, with their ranges (DPI list, supported rates, effect list).
- **Safety in code**: the library refuses to send anything to firmware-update features (`0x00C0`–`0x00C3`,
  `0x00D0`) or to features flagged hidden/engineering in the feature table. Flash writes (`0x8100` functions 6–8,
  and `setZoneEffect` with persist ≠ 0) only go through one explicit API that refuses directory and ROM sectors,
  checks the CRC, reads back, and limits how often it can run.
- HID transport: builder's call between `async-hid` (what OldProject uses, on tokio) and `hidapi` (what the probe
  uses and is proven to open the `0xFF00` usage-2 collection on this machine). It must open the long-report
  collection, and the reader must also see the short-report collection's error replies (today's
  `shortcut:` comment in `main.rs`).

**`tavo-ipc`**: copy `oldproject-ipc` and adapt: JSON-RPC 2.0 over a per-user named pipe (`jsonrpsee` +
`interprocess`), `namespace.method` names, one `subscribe` event stream with a snapshot first, committed OpenRPC +
JSON Schema in `schema/` (`mise run schema`), single instance lock, autostart, instances
(`TAVO_INSTANCE=dev` never opens real devices).

**`tavod`**: copy OldProject's daemon skeleton (args via `usage-rs`, logging, shutdown budget, lock, IPC server).
Owns the mouse. Methods for project 1, roughly: `daemon.info`, `daemon.shutdown`, `devices.list`,
`device.features`, `device.set_dpi`, `device.set_report_rate`, `device.set_lighting`, `device.battery`,
`device.onboard_profile`, plus events for device arrival/removal, battery and button reports. Exact names and
types are the builder's call within the IPC rules.
- **Refuses to open a mouse while G HUB's agent (`lghub_agent.exe`) is running**, and says so in `devices.list` and
  the CLI. G HUB's updater (`lghub_updater`) alone is fine.
- **Mode (designer's call, from the builder check)**: in project 1 the daemon leaves the mouse in **onboard mode**
  and switches only for a command that needs host mode: setting the report rate (rejected in onboard mode) and
  `spy`. `spy` restores onboard mode when it ends. After a report-rate change the mouse stays in host mode, and
  the CLI says that G6+ buttons won't work until `tavo mode onboard` (new command) or the daemon stops. DPI and
  lighting work in onboard mode (proven), so they don't switch. On shutdown the daemon puts the mouse back in
  onboard mode. On start, a mouse found in host mode (left by a crash or a killed daemon) is put back in onboard mode.
- A hardware check during project 1: whether `memoryRead` works in host mode (every read so far was in onboard
  mode; G HUB switches to onboard before reading). If not, `device.onboard_profile` switches to onboard mode to
  read and back.

**`tavo` (CLI)**: `usage-rs` derive like OldProject (no clap). Same commands as today's probe, through the daemon,
plus `daemon start|stop|status`. Starts the daemon if it isn't running.

**Battery percentage (user)**: the mouse reports only volts and charge status. The daemon uses G HUB's installed
`battery.xml` discharge curve when it's present (found by searching `C:\ProgramData\LGHUB\depots\*\<device>\battery.xml`,
as the probe does). Otherwise it reports volts and status only, and records voltage over time so that after one full
discharge it has its own curve. No Logitech data goes in the repo. Later (user, separately): download the device's
depot from Logitech's update server at runtime; the build list in `C:\ProgramData\LGHUB\builds\<build>.json` names
every depot and its URL path (`https://updates.ghub.logitechg.com/depots/<id>/<name>.depot`). Never fetch the
`*_dfu` depots: they're firmware.

**Testing**
- Unit tests for every decoder, using the captured data already in the tests.
- A fake HID transport that replays captured exchanges (`captures/*.pcapng` stay private; checked-in fixtures are
  hex strings like today's `SECTOR1`, containing no keystrokes).
- Hardware tests are `#[ignore]` and run only with the user's OK and G HUB closed. No test writes flash.

## Left to the builder

HID transport choice (above); exact IPC method names and types; module layout inside each crate; how device
hotplug is detected; what the fake transport replays; rate limit numbers for flash writes; log format.

## Open for later projects

Profile file layout and names: settled in [the profiles design](2026-12-03-profiles-design.md); macro editor and recording (3); "Save to mouse" slot mapping and what happens to
G HUB's factory profiles 2–5 (3); every screen (4).
