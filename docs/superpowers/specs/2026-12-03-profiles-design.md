# Project 2: Profiles: design

**Date:** 2026-12-03 · **Size:** project · **Parent:** `2026-12-03-architecture-design.md` (project 2)

Decisions the user made are marked **(user)**. Everything else is the designer's call, marked **(call)**
where it matters, for the user to check.

## Intent

G HUB profiles can't share settings, have no inheritance, and are hard to find **(user, umbrella spec)**.
Project 2 delivers **per-app profiles, automatic switching and inheritance (user)**, stored in TOML 1.1 files
the user edits by hand and keeps in git. Buttons and macros come in project 3; the GUI in project 4.

## What a switch can change in project 2 (constraint)

The daemon stays in **onboard mode** until project 3 (umbrella spec, "Host mode"). In onboard mode:

| Setting | Project 2 | Why |
|---|---|---|
| DPI | **Applied**: the resolved default stage's value, via `setSensorDpi` (RAM) | Proven in onboard mode. Pressing a DPI button on the mouse goes back to the onboard stages. |
| Lighting per zone | **Applied**, RAM only (`setZoneEffect` persist = 0) | Proven in onboard mode |
| DPI stages, DPI shift, report rate, buttons | **Stored, checked, resolved and shown, not applied** | Need host mode (report rate, buttons) or a flash write (stages) |

So the file format covers everything from day one, and project 3 only starts applying more of it.

## Goals, non-goals, anti-goals

**Goals**
- Profile files with single-parent inheritance rooted at `default` (umbrella spec).
- Triggers: Default (#3), app link by `.exe` path, folder or file name (#2), persistent profile (#4),
  per-app switching off (#5), manual pick from the CLI (#6), lighting lock (#10).
- Automatic switching by the app **in focus**.
- Hand edits apply live; mistakes reported with file and line.
- CLI: list, show (resolved, with where each value comes from), pick, pin, link apps.

**Non-goals (project 2)**
- Game scan (#1): later, with the GUI **(user)**.
- Profile cycle button (#7) and G-Shift (#9): project 3, they need button reports from host mode.
- Onboard profile cycle (#8): firmware does it; nothing to build.
- "While running" links and "most recently focused wins": only focus matters for now **(call)**; the umbrella
  spec's designer's call is deferred, not dropped.
- Macros in the file format: their shape is project 3's design. The key `macros` is reserved.
- Any flash write. "Save to mouse" is project 3.

**Anti-goals**
- A flash write caused by switching profiles, editing a file or starting the daemon.
- Input lag: focus handling, file reads or HID writes must never block the device reader.
- A hand edit with a mistake wiping settings: the last good config stays in effect and the error is reported.
- Config files that change by themselves (active profile, focus) and churn git. The active profile is runtime
  state only: it is worked out again from focus on start, and a manual pick isn't kept across a restart, so
  project 2 has no `state.toml` **(call, from planning)**.

## Approaches (user picked A)

| | Approach | Trade-off |
|---|---|---|
| **A** | **Copy all of OldProject's config code** (the `oldproject-config` crate, about 12,000 lines, and the daemon's `config/` store, about 9,000) and strip the panel parts | Gets text patching, undo/redo, backups, watching, crash-safe writes and line-numbered errors now; big strip job, much of it only pays off with the GUI |
| B | Copy only reading/checking, watching and crash-safe writes; undo, redo and backups later | About half the work |
| C | Fresh with `toml_edit`, daemon only reads | Smallest now; project 4 rebuilds A |

**The strip is done by a Workflow of Haiku agents (user)**: one agent per group of copied files replaces
OldProject names and panel types with tavo ones, keeping tests, error handling and validation. Keep it under 10
agents (session guideline). The plan defines the groups and the review step after them.

## What gets copied from OldProject

| From | To | Strip / adapt |
|---|---|---|
| `crates/oldproject-config` (all) | `crates/tavo-config` | Panel types in `types/` and `files/device.rs` become profile and settings types. `files/secrets.rs` and `redact.rs`: drop (tavo has no secrets) **(call)**. Text patching, `check`, `diagnostic`, `merge`, `shape`, `node` stay. |
| `oldproject-daemon/src/config/` (store, edit, fs, watch, backup, transaction, history, win32) | `tavo-daemon/src/config/` | Drop `onboarding.rs` and panel lifecycle; keep crash-safe writes, watching, backups, undo/redo |
| `oldproject-daemon/src/rpc/edit.rs` and its IPC types | `tavo-daemon` / `tavo-ipc` | Edit, undo and redo methods, adapted |
| `engine/focus.rs`, `focus_win.rs`, the focus hook in `system_win.rs` | `tavo-daemon` | Report the **full image path**, not only the file name, so folder links work. `shortcut: a process whose path can't be read (protected anti-cheat processes) matches nothing and falls to default; add a fallback if a real game hits it.` |
| `engine/profiles.rs` (`auto_switch`) | `tavo-daemon` | Rewritten for the matching rules below |
| `oldproject-core/src/config` (`Edit`, `apply_device_edit`, ids, `visit`, `AppSettings`, `Profile`, `ProfileId`) | `tavo-core` | Both copied crates depend on it. **Profile, settings, `Edit` and resolved-with-source types live in `tavo-core`** so clients see them over IPC; `tavo-config` holds only the file format **(call, from the builder check)** |

`tavo-ipc` already has `config_dir` and `Paths` (copied in project 1); use them. Per the architecture
rules, only the daemon links `tavo-config`.

## Files

```
%APPDATA%\tavo\config\          what goes in git
  settings.toml                     app settings
  profiles\default.toml             the root profile (created on first start)
  profiles\<id>.toml                one file per profile; the file name is the id
%LOCALAPPDATA%\tavo\data\       existing instance folder
  backups\
```

**One file per profile (call)**: profiles are the thing the user searches for and diffs, and a file per
profile makes "find the CS2 profile" a file name. OldProject's per-device file doesn't fit: tavo profiles span
mice. Only `settings.toml` and `profiles/*.toml` are read. Instances and `--config-dir` work as in OldProject
(already in `tavo-ipc`).

### `settings.toml`

```toml
version = 1
auto_switch = true          # false: stay on the manual pick or default
pinned = "cs2"              # trigger #4; absent = not pinned
lighting_lock = "chill"     # trigger #10: this profile's lighting wins everywhere; absent = off
```

### A profile

```toml
version = 1
name = "Counter-Strike 2"
parent = "default"          # absent only in default.toml; default.toml may not have one
auto_switch = true          # false: trigger #5, never activated by an app link
apps = [
  'C:\Games\Steam\steamapps\common\Counter-Strike Global Offensive\',   # folder: trailing \
  'cs2.exe',                                                           # file name only
]
mice = {
  g502-lightspeed = {
    dpi = { stages = { 1 = 400, 2 = 800, 3 = 1600 }, default_stage = 2, shift = 400 },
    report_rate = 1000,
    lighting = {
      primary = { effect = "fixed", rgb = "#ff4000" },
      logo = { effect = "off" },
    },
    buttons = { g6 = { type = "key", key = "F16" } },
  },
}
```

- Multi-line inline tables for nesting **(user, umbrella spec)**.
- **Settings are per mouse model (call)**, keyed by a slug of the device name (lowercase, runs of other
  characters become `-`). `shortcut: two mice of the same model share settings; key by serial if anyone has two.`
- **Every leaf is one inheritable setting**: one DPI stage, `default_stage`, `shift`, `report_rate`, one
  lighting zone (as a whole), one button.
- **Buttons are loosely typed in project 2 (call, from the builder check)**: each `buttons` entry is a TOML
  value, inherited per button, shown as written, never applied. Their format is project 3's design, alongside
  macros, so it isn't fixed before anything uses it. The `buttons = …` line in the example is illustrative only.
  `tavo-core`'s `Binding` is the firmware encoding (raw HID numbers, sector offsets) and is not the file format.
- **Lighting uses a config form (call)**: `effect = "off" | "fixed" | …` and `rgb = "#rrggbb"`, converted to
  `Lighting` when applied. Zone names come from `ZoneLocation`. Settings a connected mouse can't do (from `Capabilities`) are warnings, not errors:
  the file may be shared across mice.
- `id` = file name; renaming `name` keeps references. Renaming a file breaks `parent` references, which are
  reported as errors.

## Resolving

- A setting resolves by walking `parent` up to `default`. Not set anywhere: the mouse is left as it is, except
  DPI, which falls back to the onboard profile's default stage (readable from the profile sector).
  `shortcut: unset lighting stays whatever was last applied; onboard LED settings aren't decoded yet.`
- Missing parent or a cycle: error on the `parent` line; that profile resolves as a child of `default`.
- Lighting lock: when set, lighting resolves from the locked profile no matter which one is active.
- The resolver is a pure function (profiles + active id + lock → resolved settings, each with its source
  profile), shared by the switcher and `profile show`.

## Switching

Which profile is active, in order:

1. `pinned` in `settings.toml`, if set and it exists.
2. A **manual pick** (CLI), until focus moves to an app linked to a different profile; focusing the terminal, the
   picked app or any unlinked app keeps the pick, as G HUB does **(user approved, from the builder check)**. Not
   kept across a daemon restart (call).
3. If `auto_switch` is on: the profile whose link matches the app in focus, among profiles with
   `auto_switch = true`.
4. `default`.

**Matching (call)**: links compare case-insensitively against the focused process's full image path. Most
specific wins: full `.exe` path, then the deepest folder, then a bare file name. Two profiles with the same link:
error on the second (by id order); the first wins. The daemon's own processes and the tavo GUI never trigger a
switch (as OldProject's `is_oldproject`).

**Applying**: on a switch, a hand edit that changes the resolved settings, or a mouse connecting, the daemon
applies only settings whose resolved value changed since the last apply to that mouse, on its own task, through
the existing device methods (RAM writes only). A burst of focus changes (alt-tab) applies only the latest
result. If the G HUB guard blocks the mouse, nothing is applied.

## Edits in project 2 (call, from the builder check)

The whole OldProject edit stack is copied (user picked A), including `merge.rs` and undo for whole files being
created and deleted (OldProject's device files already do this). Project 2 **exposes** only these edits, each
undoable: pin, unpin, link, unlink, and creating a profile (`profile new`). Everything else (setting values,
changing `parent`, renaming, deleting) is done by hand-editing files in project 2; the GUI adds typed edits for
them in project 4. Copied code for edits not exposed yet stays, with its tests, adapted to tavo types.

## IPC and CLI

Exact names are the builder's call within the IPC rules (`namespace.method`, `mise run schema`). Needed:

- Methods: list profiles; get one profile resolved, with each value's source; activate (manual pick);
  pin / unpin; the copied edit, undo and redo methods; current config problems.
- Events on the existing `subscribe` stream: active profile changed (with the reason: pin, manual, app,
  default); config reloaded; config problems changed.

CLI (`usage-rs`, through the daemon):

| Command | Does |
|---|---|
| `tavo profile list` | Tree view, active one marked, linked apps shown |
| `tavo profile show <id>` | Resolved settings; inherited ones dimmed with their source; which are applied in project 2 |
| `tavo profile new <id> [--parent <id>] [--name <text>]` | Creates `profiles/<id>.toml`; parent defaults to `default` |
| `tavo profile use <id>` | Manual pick |
| `tavo profile pin <id>` / `unpin` | Trigger #4 |
| `tavo profile link <id> <path>` / `unlink` | Adds or removes an `apps` entry by text patch |
| `tavo config check` | Problems with file and line |

Finding profiles by name and by linked app: `profile list <text>` filters on both **(call)**.

## Testing

- Copied tests come along and must pass after the strip.
- Unit tests: resolver (inheritance, cycles, missing parent, lighting lock), matching (path, folder, name,
  specificity, duplicates), switch order (pin, manual, auto, default), parsing and patching of the profile
  and settings files with checked-in fixtures.
- Daemon tests with a fake focus source and the fake device: a focus change applies DPI and lighting once,
  unchanged settings aren't re-sent, a bad hand edit keeps the last good config.
- No test opens a real device. No flash writes anywhere.

## Left to the builder

Module layout; IPC method names and types; which OldProject tests to keep vs rewrite; how the strip is split
across Workflow agents; error message wording; the backup count and interval (keep OldProject's).
