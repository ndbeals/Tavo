# Project 5: Tray: design

**Date:** 2026-12-04 · **Status:** approved; built and merged to main (`68d8143`). Open items: `docs/followups.md`.

Decisions the user made are marked **(user)**; everything else is the designer's call, open to correction.
Prior art: OldProject's tray design (OldProject's `docs/superpowers/specs/2026-12-04-tray-design.md`), which
this one cuts down.

## Intent

Two things, from the notification area, without a terminal **(user)**:

1. An easy way to open the tavo window (the GUI, project 4).
2. A way to stop the daemon, which puts the mouse back in onboard mode.

The tray lives exactly as long as the daemon: the daemon starts it, and it closes when the daemon stops.

## Goals

1. Left-click on the icon, or the menu's **Open tavo** (the default item), starts `tavo-gui.exe`.
2. The menu's **Quit tavo** stops the daemon; the tray then closes too **(user: option B)**.
3. When the daemon starts, it starts the tray if none is running for its instance **(user)**.
4. The tray closes whenever its connection to the daemon ends: Quit, `tavo daemon stop`, or a crash.

## Non-goals

- Restarting the daemon after a crash; restarting the tray after a crash (it comes back with the next daemon).
- A "stopped" state: the tray never outlives the daemon, so there's nothing to show.
- Profile pick, battery or mouse status in the menu or tooltip, Open config folder, notifications. (The
  architecture design lists the tray for manual profile pick; that moves to later, if wanted.)
- Creating the Start menu entry: there's no installer yet. When there is one, its entry launches the GUI.
- Linux and macOS.

## Anti-goals

- **No Start menu item or startup entry for the tray (user).** The Start menu item launches the GUI; the GUI
  starts the daemon if it isn't running, and the daemon starts the tray. Start with Windows keeps starting only
  the daemon (project 3 turns it into a scheduled task that runs the daemon as admin).
- **The tray and the window never run as admin (user: option A)**, even when the daemon does. See *Admin daemon,
  normal tray*.
- The tray never keeps `tavo-tray.exe` (or the daemon) running after `tavo daemon stop`: the CLAUDE.md
  rebuild workflow needs every exe unlocked once the daemon stops.
- No GPUI. No `unsafe` in the daemon's tray start; in the tray, `unsafe` only in its message loop
  (`msg_loop.rs`): `tray-icon` needs a Win32 message loop and the `windows` crate marks those calls
  `unsafe`. `winit` was the alternative, a large dependency for one loop (found while planning).
- The tray never opens a device: it's an ordinary IPC client, linking only `tavo-core` and `tavo-ipc`.

## Constraints

- **Built after projects 3 and 4** (the agreed order). Project 3 makes the daemon admin when started by its
  scheduled task; project 4 provides the window the tray opens.
- A separate bin crate `tavo-tray`, depends on core and ipc (architecture design, crate table).
- Workspace rules from CLAUDE.md: deps in the root `[workspace.dependencies]`; `unsafe` denied; tests never open
  HID devices.
- Instances: the tray takes `--instance` / `TAVO_INSTANCE` like the daemon and CLI, and only talks to that
  instance's daemon.

## Approaches

The icon:

| | for | against |
|---|---|---|
| **`tray-icon` crate (user picked)** | ~60 lines of ours plus a ~25-line `unsafe` message loop, menu included (`muda`); OldProject uses it (0.28) | one new dependency, plus `muda` |
| Copy oldproject's `tray.rs` | no new dependency (`windows` 0.62 is already in the workspace); proven on this machine | ~220 lines, nearly all `unsafe`, ours to maintain |

The tray's privilege level, when the daemon runs as admin:

| | for | against |
|---|---|---|
| **Start the tray through Explorer (user picked)** | tray and window run as the normal user, so the Start menu's window and the tray's window are the same kind, and dragging files in from Explorer works; no `unsafe` | relies on Explorer starting programs at the normal level, which Microsoft doesn't document; Explorer may not be up yet at sign-in, so the daemon retries |
| Accept an admin tray and window | nothing to build | a normal program can't bring an admin window to the front, so the Start menu can't raise a window the tray opened; Windows blocks drag and drop from Explorer into an admin window |
| Daemon borrows Explorer's token to start the tray | documented Win32 | `unsafe` in the daemon; more code. Dropped |

Who keeps the tray alive (one sensible way): the daemon starts it, and the tray closes when its IPC connection
ends. The daemon doesn't track the tray, and no stop reason is needed (unlike OldProject's design, whose tray
outlives the daemon and has to tell a crash from a requested stop).

## The design

### `tavo-tray` crate

- Binary `tavo-tray`, Windows subsystem `windows` (no console), like `tavod`. Depends on core, ipc,
  `tray-icon` (latest; 0.28 at the time of writing) and tokio for the IPC side.
- Args with `usage-rs`: `--instance`, `--log-level`, like `DaemonArgs`.
- One tray per instance: a second one exits at once. A lock in the instance's data folder, the same way
  `tavo-ipc`'s `InstanceLock` works (builder's choice of mechanism; it must not share the daemon's lock).
- Threads: the main thread owns the icon, the menu and the Win32 message loop that `tray-icon` needs. A tokio
  runtime on another thread holds the IPC connection and tells the main thread to exit when it ends.
- Logging: a small log file in the instance's data folder, like the daemon's.

### Behaviour

- **Start:** connect to the instance's daemon (not `connect_or_start`: the tray never starts a daemon). The
  daemon starts the tray only once its IPC server is listening, but connect with a short retry (a few seconds)
  anyway; if it still can't connect, exit. Then hold the connection: its end (`on_disconnect`; the spec first
  said to hold a subscription, which gives the same signal) is how the tray learns the daemon is gone. Show the icon once connected.
- **Tooltip:** "tavo"; a non-default instance adds it, e.g. "tavo (dev)".
- **Open tavo** (and left-click): start `tavo-gui.exe` for the same instance, detached. Found next to the
  tray's exe, `TAVO_GUI_PATH` overrides (like `TAVOD_PATH`). If it isn't there (any build before project 4),
  the item is shown disabled and left-click does nothing. Bringing an already-open window to the front is the
  GUI's job (project 4, below), not the tray's.
- **Quit tavo:** call `daemon.shutdown`. The daemon puts the mouse back in onboard mode, as it does for
  `tavo daemon stop`; its connection ends and the tray exits. If the call fails or the connection is still
  open after the daemon's shutdown budget, the tray exits anyway (designer's call: Quit always removes the icon;
  `tavo daemon stop --force` is there for a hung daemon).
- **Signing out or shutting down Windows:** the tray just exits.

### Daemon changes

- After the IPC server is listening, `tavod` starts the tray if no tray holds that instance's tray lock. If the
  lock is held, it waits a few seconds for it to clear before deciding (an old tray may still be closing after a
  quick stop and start).
- **Not admin:** `tavo-tray.exe --instance <name>`, detached, with the same creation flags `spawn_daemon` uses,
  so the tray isn't in the daemon's job and doesn't hold its console.
- **Admin** (`is_elevated()`, from project 3): see *Admin daemon, normal tray*.
- Found next to `tavod.exe`; `TAVO_TRAY_PATH` overrides. A missing exe is logged once at info and ignored.
- **Which instances get a tray (designer's call):** the default instance always; any other instance only with a
  new `--tray` flag. Integration tests start many non-default daemons (`tests/lifecycle.rs`) and must not put
  icons on screen. To try the tray safely: `TAVO_INSTANCE=dev mise run run:daemon -- --tray`.
- The daemon doesn't track or stop the tray: the tray closes when the connection ends.

### Admin daemon, normal tray **(user: option A)**

- An elevated daemon starts the tray as `explorer.exe "<path to tavo-tray.exe>"`. Explorer starts it at the
  normal user's level. Explorer passes no arguments, so this path is only for the default instance, which is the
  only one the scheduled task runs; the tray's default instance is `default` (or `TAVO_INSTANCE`, which an
  Explorer-started tray won't have, so it's the default).
- Explorer returns at once, so the daemon checks the tray lock a few seconds later. If no tray holds it (at
  sign-in Explorer may not be up yet), it tries again, for up to about a minute, then logs a warning and gives up
  until the next daemon start (designer's call; intervals are the builder's).
- An elevated non-default daemon (`--tray` while running as admin, a manual case) starts the tray directly; it
  runs as admin. Acceptable for testing (designer's call).
- The tray starts `tavo-gui.exe` directly, so the window runs at the tray's level: normal.
- The tray must be able to reach an admin daemon's pipe from a normal process. Project 3 already checks this for
  the CLI (integrity label on the pipe); the tray relies on the same fix.

### `tavo daemon stop` waits for the tray

- `stop_daemon` (`tavo-ipc/src/lifecycle.rs`) waits for the daemon's lock as today, then for the instance's
  tray lock, for up to a few seconds. If the tray still holds it, stop succeeds anyway and says the tray hasn't
  closed yet (it doesn't fail or kill it). This keeps the rebuild workflow working: `tavo-tray.exe` is unlocked
  by the time `daemon stop` returns (designer's call, from the builder check).
- The tray releases its lock as the last thing before it exits.

### Requirements on project 4 (GUI)

- On start, the GUI connects to the daemon or starts it (`connect_or_start`), which brings the tray up. Fake
  builds never start a daemon.
- The GUI is single-instance per instance: starting it again brings the open window to the front. The tray's
  Open tavo relies on this.

### The icon

The repo has no app icon yet. Until project 4 gives the app one, the tray draws a simple placeholder in code (an
RGBA buffer handed to `tray-icon`, no asset files). When an icon exists, embed it with `include_bytes!`.

### Tasks and docs

- `mise.toml`: `run:tray` (args after `--` go to it), like `run:daemon`.
- CLAUDE.md: the crate in the table; `run:tray` in the tasks; *Running it safely*: the default-instance daemon
  now also starts the tray, and `daemon stop` closes it (so a rebuild after `daemon stop` still works).
- Architecture design: project 5 points here; note that manual profile pick from the tray moved out.

## Verification

- Unit tests: tray exe lookup (explicit, env, next to the exe); the instance rule (default yes, other only with
  `--tray`); tooltip text per instance.
- Integration test (non-default instance, `--no-hid --tray`, `TAVO_TRAY_PATH` pointing at the built tray):
  the daemon starts the tray; `daemon.shutdown` makes the tray process exit; a second tray for the same instance
  exits at once; `stop_daemon` returns only after the tray lock is released.
- By hand (the user): at sign-in the icon appears with Start with Windows on, and Task Manager's details show
  `tavo-tray.exe` and the window it opens as not elevated while `tavod.exe` is; left-click opens the GUI (after
  project 4); Quit removes the icon and the mouse goes back to onboard mode; `tavo daemon stop` removes the
  icon; killing `tavod` in Task Manager removes it.

## Left to the builder

The tray lock mechanism, the retry lengths and intervals (tray connect, Explorer start, stop wait), the placeholder icon's look, log format, and the module
layout inside `tavo-tray`.
