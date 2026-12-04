# Project 3: Buttons and macros: design

**Date:** 2026-12-03 · **Size:** project (about 4–5 days) · **Parent:** `2026-12-03-architecture-design.md` (project 3) ·
**Builds on:** `2026-12-03-profiles-design.md`

Decisions the user made are marked **(user)**. Everything else is the designer's call, marked **(call)** where it
matters, for the user to check.

## Intent

Finish the agreed roadmap **(user: "I want to get it done")**: everything G HUB does with a mouse's buttons, plus
what G HUB can't do on-board (umbrella spec). Concretely **(user)**: bind **any button, G1–G11, to anything**,
running it natively when the binding can be native; macros that work in **every** app and game, including admin
apps and kernel anti-cheat games; macros written **by hand in the profile files**; and "Save to mouse".

Project 2 stores DPI stages, DPI shift, report rate and buttons but can't apply them in onboard mode. Project 3
puts the mouse in host mode and applies all of them.

## Goals, non-goals, anti-goals

**Goals**
- Host mode whenever the daemon runs and has the mouse; G1–G11 bindable to anything **(user)**.
- Native where the binding allows it, software otherwise **(user)**.
- The four G HUB macro kinds plus typed text (umbrella spec), written by hand in TOML **(user)**.
- G-Shift (#9), profile cycle button (#7), and the umbrella's extra buttons "select profile X" and "previous profile".
- Typing reaches admin apps and anti-cheat games **(user: approach A+B below)**.
- "Save to mouse": slot 1 = `default`, slots 2–5 = profiles marked on-board **(user)**.
- On-board repeat-while-held and repeat-until-stopped macros (umbrella goal), proven in `docs/protocol.md`.

**Non-goals**
- Recording macros **(user: typed by hand)**. The GUI (project 4) may add it.
- G HUB's "launch application" macro step: not in the agreed scope **(call)**.
- Game scan, "while running" links: still deferred (project 2 spec).
- Linux/macOS typing (`uinput`, CGEvent): the porting project. Keep typing behind one small trait.

**Anti-goals**
- A macro or key firing unasked, or one that can't be stopped. A held key left stuck down.
- Losing left click: a hung daemon must never leave the user without a clicker.
- Input lag: config, IPC, logging or HID writes delaying button handling.
- A flash write from anything but an explicit save; flash writes in a loop.
- A ban: no third-party input drivers.

## Approaches: how typing reaches every app (user picked A+B)

| | Approach | Trade-off |
|---|---|---|
| **A** | **`SendInput` plus an on-board fallback per profile**: a profile marked on-board is saved to a mouse slot; while it's active the mouse runs in onboard mode and the firmware sends real hardware input | Works in every game and admin app; max 4 such profiles (slots 2–5); on-board can't do everything (below); flash write per save |
| **B** | **Daemon runs as admin** (scheduled task "run with highest privileges" instead of the Run key) | Software typing reaches admin apps in every profile; does nothing for anti-cheat. **Accepted risk (user):** any program running as the user can edit the profile files and make an admin process type into admin windows |
| C | uiAccess: signed exe in Program Files types into admin windows without admin | Needs a code-signing cert and an installer; no help for anti-cheat. Dropped |
| D | Third-party input driver (Interception) | Types as real hardware, but anti-cheats flag it: ban risk. Dropped |

Why some games need A: anti-cheat may ignore software-generated input (unverified per game). The user marks a
profile on-board when a game ignores software typing; no separate test step **(call)**.

## Host mode and the button engine

**Taking the mouse** (on connect, if the G HUB guard allows): `setOnboardMode(host)`, spy fn 3 (read remap
table; required before fn 1, see `protocol.md`), spy fn 4 (write the remap table for the active profile), spy fn 1
(start). On shutdown: spy fn 2, `setOnboardMode(onboard)` (as project 1). A mouse found in host mode on start is simply
taken again. Project 1's "stay in onboard mode, switch only for report rate and spy" behaviour ends; the
`tavo mode onboard` caveat after a report-rate change goes away.

**Native vs software, per button, per resolved profile (user)**

| Binding | Host-mode profile | On-board profile |
|---|---|---|
| Mouse button (left, right, middle, back, forward) | **Native via the remap table** (if hardware check H1 confirms) | Native |
| Key, media key, DPI action, tilt | Software | Native |
| Macro, text, G-Shift, profile buttons, stop | Software | Native where the firmware can (below), else a config warning |

- The remap table is recomputed on every profile switch and written with spy fn 4 (RAM; G HUB writes it on every
  start, H1 confirms). A button bound to a mouse button gets that button's number; any other binding takes the
  button out of the table so it reaches only software.
- If H1 shows G1–G5 can't be taken out of the table, non-mouse bindings on G1–G5 work only in on-board profiles,
  and config check says so for host-mode profiles. If the table holds only 5 entries, G6+ bound to a mouse button go
  through software (`SendInput` click).
- **Left-click rule (call, from the builder check):** in every resolved profile, both the normal and the G-Shift
  button set, at least one of G1–G5 must be natively left click: bound to `{ mouse = "left" }`, or G1 left unset
  (G1 is left click in the firmware). G6+ don't count: they may go through software, which dies with the daemon.
  The check needs no mouse. It's an error on the binding that removed the last left click. That profile's button
  set then resolves as its parent's (as project 2 does for a missing parent); a failing `default` uses no button
  overrides at all, so a first start with a bad file still has a left click.

**The engine (call)**: spy events (`[mask u16 BE]`, bit n = G(n+1)) arrive on the existing notification stream
(`forward_buttons` in `tavo-daemon/src/devices.rs`). The engine diffs masks into press/release per button and
runs the bound action on its own task, fed by a channel; nothing it does may block the device reader. Typing runs
on a dedicated thread (`SendInput` is a blocking call), behind a small `Typer` trait so tests use a fake.

**Unset buttons (call)**: project 2 says an unset setting leaves the mouse "as it is". In host mode that means the
button does what **slot 1's** onboard binding says (read from slot 1's profile sector, whatever slot is current),
run by the daemon. Without a saved slot 1 that's G HUB's onboard binding, which is today's behaviour in onboard
mode. **Exception (call, from the builder check):** when that binding is a firmware macro (`0S SS …`), the daemon
doesn't interpret firmware macro bytes: the button does nothing in host mode, and config check warns with the
button name so the user can bind it in the file. Today's G9 (macro at sector 6) is such a button.

**DPI in host mode**: the daemon keeps the current stage per mouse. `next` / `previous` / `cycle` / `default` change it
and send `setSensorDpi`; `shift` applies the shift DPI while held and restores the stage on release. A profile switch
sets the new profile's default stage. Showing the stage on the DPI LEDs (`LED_CONTROL` 0x1300) is the builder's call.

**Report rate** is applied in host mode through the existing device method, only when the resolved value changes.

**Tilt (G10/G11)** in software: horizontal wheel (`MOUSEEVENTF_HWHEEL`), repeating while held at a rate the builder
picks. H3 confirms tilt shows up as G10/G11 spy events.

## Typing (B)

- Keys are sent as **scan codes** (`KEYEVENTF_SCANCODE`), which games read; `text` steps as Unicode
  (`KEYEVENTF_UNICODE`), so any character works whatever the keyboard layout **(call)**.
- **Autostart becomes a scheduled task** at logon with "run with highest privileges", replacing the Run key in
  `tavo-ipc/src/autostart.rs`. Turning autostart on asks for UAC once (creating the task).
- **`tavo daemon start`** runs the task when it exists, so no UAC prompt; otherwise it starts the daemon as today
  (not admin) and says typing won't reach admin apps.
- **`tavo daemon stop --force`** can't kill an admin process from a normal one: ask the daemon to stop over IPC,
  then end the task (`schtasks /end`); force-kill only works when the CLI is admin too, and says so.
- **Pipe access**: the pipe DACL already grants the user's SID and SYSTEM (`transport/listener.rs`). Check that a
  non-admin CLI can connect to the admin daemon's pipe (integrity label). If not, add a medium mandatory label to the
  SDDL. Covered by a test that doesn't need admin where possible, else a manual check.
- Instance `dev` never types (it never opens real devices); tests use the fake `Typer`.

## On-board fallback (A)

- A profile with `onboard = <slot>` (2–5) is an on-board profile. **The slot is written explicitly (call)**, so adding
  one never moves another to a different slot. Not inherited. Two profiles with the same slot: error on the second
  (by id order), as project 2 does for duplicate links. `default` is always slot 1 and may not set `onboard`.
- When an on-board profile becomes active: spy fn 2, `setCurrentProfile(slot)`, `setOnboardMode(onboard)`. When it stops
  being active: `setCurrentProfile(1)`, then back to host mode as on connect, so a daemon stop later leaves the mouse
  on slot 1, not on the game's slot **(call, from the builder check)**. While it's active the daemon runs no button
  actions for that mouse.
- `setCurrentProfile` may persist the current slot (unverified). Treat it as a possible flash write: call it only on
  a real switch, after the existing alt-tab debounce, never in a loop. The mouse's own profile-cycle button does the
  same thing on every press, so this is no worse than the firmware's normal use.
- **Out of date**: at connect and after each save the daemon reads each used slot (memoryRead works in host mode)
  and compares it with what it would write now. No state file (project 2's anti-goal). `profile list` / `show` mark
  a profile "out of date on mouse"; switching to it warns and still uses what's on the mouse.

## File format (call, user approved the shape)

Adds to project 2's profile file. `buttons` becomes typed; `gshift` and the reserved `macros` key are defined.

```toml
onboard = 3                              # on-board profile in slot 3; absent = host-mode profile
mice = { g502-lightspeed = {
  buttons = {
    g1 = { mouse = "left" },             # left | right | middle | back | forward
    g4 = { key = "ctrl+c" },
    g6 = { dpi = "shift" },              # shift | next | previous | cycle | default
    g7 = { media = "play_pause" },
    g8 = { profile = "cycle" },          # cycle | previous | "<profile id>"
    g9 = { macro = "spray" },
    g10 = { tilt = "left" },             # left | right
    g5 = { stop = "run" },               # stops macro "run"
    g11 = { gshift = true },
    g3 = "off",                          # does nothing
  },
  gshift = { g4 = { key = "ctrl+v" } },  # buttons left out act as normal
} }

macros = {
  spray = { kind = "while_held", steps = [{ tap = "a" }, { wait = 50 }] },
  gg    = { kind = "once", steps = [{ tap = "enter" }, { text = "gg wp" }, { tap = "enter" }] },
  run   = { kind = "toggle", steps = [{ down = "w" }, { wait = 2000 }, { up = "w" }] },
  combo = { kind = "sequence", press = [{ tap = "q" }], hold = [{ tap = "e" }, { wait = 100 }], release = [{ tap = "r" }] },
}
```

- **A binding is a table with one key** (or `"off"`). Key names are case-insensitive, combos joined with `+`; the
  name table (keys, media) is the builder's, from HID usage names.
- **Inheritance**: each button, each G-Shift button and each named macro is one inheritable setting (project 2's
  rule). Macros sit at the profile's top level, not per mouse: they aren't mouse-specific.
- **Steps**: `tap` (down, 20 ms, up), `down`, `up`, `wait` (ms), `text`, `click` (mouse button),
  `media`. No other implicit delays: the user writes the waits.
- **Kinds (call on details)**
  - `once`: runs once per press; presses while it runs are ignored.
  - `while_held`: runs the steps, then again while the button is still held (as firmware opcode `02`).
  - `toggle`: a press starts repeating; the next press of the same button, or a `stop` button, stops it.
  - `sequence`: `press` once, `hold` repeated while held, `release` once on release.
- **Profile buttons (call, from the builder check)**: `cycle` is trigger #7: it walks the profiles linked to the
  focused app, then `default`, in id order. `previous` is the umbrella's extra button: back to the profile active
  before the current one (one step of history, runtime only). `"<id>"` selects that profile. Each acts as a manual
  pick under project 2's rules (ends when focus moves to an app linked to another profile; a pin wins over it).
- **Stopping releases everything**: a stopped macro releases every key and button it holds down. A profile switch,
  a G-Shift change, the mouse disconnecting, the guard blocking the mouse and daemon shutdown stop all running
  macros.
- **Config check**: unknown key or step names, a `macro` or `stop` naming a missing macro, a `gshift` binding
  inside the `gshift` table, the left-click rule and duplicate slots are errors with file and line. A setting the
  connected mouse can't do is a warning (project 2's rule).
- `tavo-core`'s `Binding` stays the firmware encoding; the file form converts to it for on-board use.

## Save to mouse

- **Only on `tavo profile save <id>`** **(user via umbrella; call on the command name)**. Editing, switching and
  starting never write flash.
- **What's written**: the resolved profile (inheritance filled in) into its slot's profile sector; its G-Shift
  buttons into the sector's alternate-button area (libratbag's layout, offset 96; checked by H4); its macros,
  compiled to firmware steps, into macro sectors; the directory (sector 0) when a slot's enabled flag changes.
  `default` → slot 1, `onboard = n` → slot n. Slots no profile uses are disabled in the directory.
- **Settings no profile sets (call, from the builder check)** are copied from slot 1's current sector, so an on-board
  profile behaves like host mode for them (unset = slot 1). That includes the undecoded LED area. Saving `default`
  keeps slot 1's own bytes for them. The out-of-date check compares against the same image.
- **What compiles on-board**
  - `once` → steps + `FF`; `while_held` → steps + `02` (proven: `43000440003244000440003202FF`).
  - `toggle` → steps + `03`, stopped by a `stop` button (`1S SS [offset]`, proven). Re-pressing the same button does not
    stop it on-board, so **a toggle macro in an on-board profile without a `stop` button is an error** (an unstoppable
    macro is an anti-goal).
  - `text` → key presses through a US layout; characters with no US key are a warning and are skipped.
  - `sequence`, all profile buttons, and anything else the firmware can't express: the button is written
    disabled (`FF`) with a warning. Profile buttons are excluded because firmware profile switching moves slots
    without the daemon knowing **(call, from the builder check)**.
- **Flash safety**: a new `FlashWriter` API for a profile save. It is the only API allowed to write sector 0, and only
  as part of a save. Before writing, it checks that everything fits (sector size and count from the mouse) and
  backs up every sector it will overwrite. Then CRC, read-back and the existing rate limit as today. ROM stays
  refused. **This changes the umbrella spec's "refuses directory sectors" rule for this one API (call).**
- **Macro sectors (constraint, allocation is the builder's)**: saving one profile never rewrites another profile's
  sectors. Several macros may share a sector at different offsets.

## IPC and CLI

Exact names are the builder's call (`namespace.method`, `mise run schema`). Needed: save a profile to the mouse;
each profile's on-board status (slot, out of date); per button in the resolved profile: native or software.
Events: macro started/stopped (for the tray and GUI later).

| Command | Does |
|---|---|
| `tavo profile save <id>` | Save to mouse; prints sectors written and backup paths |
| `tavo profile show <id>` | Adds per button: native / software / not on-board; on-board slot and out-of-date state |
| `tavo profile list` | Marks on-board profiles and out-of-date ones |

The project 1 debug commands (`macro-write`, `bind`) stay behind the debug command.

## Hardware checks (each with the user's OK, G HUB closed)

| # | Check | Writes |
|---|---|---|
| H1 | Remap table: does G4 = `00` make G4 software-only? Does `02 01 …` swap left/right natively? Does the table take 11 entries? Restore after | RAM |
| H2 | Admin daemon + normal CLI: pipe connects; `SendInput` reaches an admin window | none |
| H3 | Tilt arrives as G10/G11 spy events in host mode | none |
| H4 | First real save: `default` to slot 1 with one macro and one G-Shift button; read back, test the buttons with the daemon stopped | **flash, once** |

Record results in `docs/protocol.md`. If H1 fails, ship the fallback described under "Native vs software".

## Testing

- Unit: parsing and checking the button, G-Shift and macro forms with checked-in fixtures; inheritance per button,
  G-Shift button and macro; the left-click rule; remap-table computation; macro compilation to firmware bytes
  (against the proven byte strings); on-board warnings and errors.
- Engine with a fake clock and fake `Typer`: press/release ordering for each kind; toggle stop by re-press and by
  `stop`; every stop path releases held keys; G-Shift; profile buttons; DPI shift hold and restore.
- Daemon with the fake device: connect takes host mode in the right order (fn 3 before fn 1); switching to an
  on-board profile and back; shutdown restores onboard mode; save path with the fake transport (backups, CRC,
  read-back, rate limit, sector 0 only inside a save, refusal when it doesn't fit).
- No test opens a real device, types into the real desktop, or writes flash.

## Left to the builder

Module layout; key and media name tables; IPC names and types; macro sector allocation (within the constraint);
tilt repeat rate; DPI LED indicator; how `Typer` is threaded; CLI wording.
