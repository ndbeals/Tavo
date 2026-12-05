# Project 4: GUI: design

**Date:** 2026-12-04 · **Size:** project · **Parent:** `2026-12-03-architecture-design.md` (project 4)

Marks: **(user)** = the user decided it in the brainstorm; **(call)** = the designer's call, open to correction.

## Intent

Project 4 is the window (`tavo-gui`). It has two phases, in order **(user, umbrella spec)**:

1. **Design**: finish the window's design in Stitch, with the user reviewing every screen. No Rust GUI code yet.
   This runs while project 3 (buttons and macros) is being built **(user)**.
2. **Build**: hand-build the window in gpui-kit (`gpui-fast` backend) from the approved designs. Stitch HTML is a
   reference only.

The five main pages are already designed and approved (layout A, shared sidebar): `.stitch/designs/12-buttons`
… `16-profiles`, with `.stitch/DESIGN.md` as the design system. This document covers what's left: device
switching, the states where there's no mouse to talk to, errors, dialogs, Settings, the button tester, and how the
remaining screens get designed.

## Goals, non-goals, anti-goals

**Goals**
- Every screen and state the window can show is designed and approved before the build starts.
- The window supports **several devices** later without a redesign, though only the G502's pages exist now **(user)**.
- Every behaviour a user would notice is a setting **(user: "any other things that can be settings should be")**.

**Non-goals**
- Pages for any device other than the G502 LIGHTSPEED (the user owns no other device) **(user)**.
- The tray (project 5). Settings that need it are shown disabled until it exists.
- The macro recording screen's details: they wait for project 3, which decides what a macro records.

**Anti-goals**
- Anything that writes flash without the user asking (Save to mouse is always a confirmed, single action).
- Any firmware-update screen, button or wording.
- Exposing internal timings (save batching, file-watch delays, retry waits) as settings **(call)**.
- Stitch prompts with real user data: made-up names, paths and macros only (`stitch-project` skill).

## Approaches for the remaining designs (user picked 1)

| # | Approach | Trade-off |
|---|---|---|
| **1** | **Hybrid**: Stitch generates the 6 full screens; the 10 small pieces are hand-edited copies of approved Stitch HTML, reviewed in a browser tab, then uploaded to Stitch | Small pieces exact, no invented clutter; ~2 evenings |
| 2 | Stitch for all 16 | Most generated, but Stitch redraws the whole window for each small dialog and invents extras; ~4–5 evenings |
| 3 | One Stitch "sheet" per group | Fewest rounds, but loses the window around each piece and reads like a web page |

Rounds 2 and 3 of the Buttons screen were already hand-edited HTML uploaded to Stitch, so approach 1 is a known path.

## Device switching (user)

- A **device rail**: a ~40px icon column left of the sidebar, one icon per device; the selected one has the
  accent left edge. The sidebar to its right shows the selected device's block (name, battery, connection), the
  profile picker and that device's pages.
- A **device dropdown**: the device block at the top of the sidebar opens a list of devices.
- **Settings → "Device switcher": Automatic / Rail / Dropdown**, default **Automatic**: dropdown while there is one
  device, rail when there are two or more.
- Offline devices the daemon has seen since it started still count, shown dimmed, so the rail doesn't appear and
  vanish when a headset sleeps **(call)**.
- **One global profile tree**: profiles already hold settings per model (`mice = { g502-lightspeed = … }`,
  profiles spec), so a game launching switches every device together. The profile picker stays under the device
  block in every mode **(call)**.
- A device the daemon sees but tavo has no pages for shows "tavo can't configure this device yet" **(user)**.

## When there's no mouse to talk to (user)

| State | What the window shows |
|---|---|
| Daemon not running | Starts it silently, as the CLI does (`connect_or_start`). A screen only if starting fails: the error, the log path, Retry **(call)** |
| G HUB running | Page area: "G HUB is running and controls the mouse." **Quit G HUB** button with a confirm. Quits `lghub_agent.exe` and G HUB's tray app; warns if G HUB's updater service restarts them **(call: which processes)** |
| No device | "No device found. Plug in the receiver." |
| Mouse asleep or out of range | Pages **stay editable** (settings are files). Device block: "Asleep · changes apply when it wakes". Battery shows the last value, dimmed. Save to mouse disabled |
| Device with no pages | See Device switching |

## Errors

- **A broken profile file**: that profile is **read-only** in the window, with a banner naming the file and line
  and an **Open file** button. The daemon keeps the last good version in effect (profiles spec) **(user)**.
- **Problem count**: an "N problems" tag under the device block opens a list: each problem with file, line and
  Open file. A broken `settings.toml` affects every page, so it needs a home outside any one page **(call)**.
- **Failed writes to the mouse**: the daemon already retries; the window shows a notice only once retries give up,
  e.g. "Couldn't apply DPI: mouse didn't answer" **(call)**.
- **Unexpected switches**: nothing new; the Profiles header already says why a profile is active.

## Profiles page additions

- **Scan for games (user)**: looks in Steam, Epic, GOG and Xbox libraries, lists the games found with checkboxes;
  each checked game becomes a profile under "Games" linked to its install folder. (Trigger #1 in the umbrella spec
  listed Steam, Epic, GOG; the user added Xbox.)

## Dialogs (call, user approved the list)

| Dialog | Contents |
|---|---|
| New profile | Name; "Inherits from", defaulting to the profile selected in the tree |
| Add app or folder | List of running apps, plus browse for an `.exe` or a folder (copy OldProject's `widgets/app_picker.rs`) |
| Delete profile | Always confirms; says its children move up to its parent; Undo works afterwards |
| Save to mouse | Confirms every time: onboard slot, what changes, amber "writes to the mouse's flash memory" |
| Restore backup | "The current file is backed up first, and Undo puts it back" (OldProject's wording) |
| Quit G HUB | Which processes are quit; that G HUB can be started again later |
| Macro recording | Waits for project 3 |

## Window-wide additions (user)

- **Undo and redo** buttons in the title bar, over the existing `config.undo` / `config.redo` (OldProject:
  `widgets/history_buttons.rs`).
- **Battery tooltip** on the device block: voltage, time of the last reading, charge state. The percentage comes
  from a curve learned from past readings (`tavo-daemon/src/battery_log.rs`).

## Button tester (user)

Opened from a **"Test buttons"** button in the Buttons page header, so the approved sidebar stays as it is
**(call, from the builder check)**. The mouse drawing lights each button as it's pressed, over the `device.spy` /
`Topic::Buttons` events. It confirms bindings without guesswork. Its design can happen now; it's built after
project 3 (spy mode and host mode). OldProject's `panel_test/` is the model.

## Settings (user)

Opens from a gear at the bottom of the sidebar **(call)**. Every setting lives in `settings.toml` so it sits in git
with the profiles; window-only settings go under a `[gui]` table **(call)**. The one exception is **Start with
Windows**: project 3 makes autostart a scheduled task that runs the daemon as admin and asks for UAC once, and the
window never runs as admin (tray design). So that row shows the real system state with a UAC shield icon, and
turning it on asks for UAC **(answered by projects 3 and 5)**.

| Section | Setting | Notes |
|---|---|---|
| General | Start with Windows | System state, not a file setting; UAC shield (see above) |
| General | Device switcher: Automatic / Rail / Dropdown | Default Automatic |
| General | Theme | Tokyo Night default; "Open themes folder" (copy OldProject's theme loader) |
| General | Icons: Material / Lucide | Default Material **(user)** |
| General | Quit tavo daemon (button) | Note: "the mouse returns to onboard mode". Closing the window never stops the daemon: the window is its own program (tray design), so there's no "when the window closes" setting **(user)** |
| General | Lights off when the PC is locked or asleep | Restored after. New daemon behaviour |
| Profiles | Automatic switching on/off | Existing `auto_switch` |
| Profiles | Wait before switching (ms) | Today `FOCUS_SETTLE` = 200 ms (`profiles/engine.rs:25`) |
| Profiles | Show a notice when the profile switches | |
| Profiles | Apps that never switch profiles | Overlays, launchers, chat; OldProject's `settings/focus_override.rs` |
| Profiles | On a switch: jump to the profile's default DPI stage / keep the current stage | Today it always jumps |
| Devices | Warn when the battery is below N% | Also warns on the mouse's own "critical" flag (`docs/protocol.md`, BATTERY_VOLTAGE bit 5) |
| Devices | How often to check the battery | Today 5 min (`devices.rs` `BATTERY_POLL`) |
| Devices | Quit G HUB automatically when tavo starts | |
| Devices | Show the DPI level on the mouse's DPI lights after a change | LED_CONTROL 0x1300 fn 5, observed only (`docs/protocol.md`); needs a safety check before it's built |
| Devices | Reset battery history | For after a battery swap; the learned curve depends on it |
| Files | Backups: every N minutes, keep the last N, Restore | Today `BACKUP_INTERVAL` 10 min (`config/backup.rs`); OldProject's Backups section |
| Files | Open config folder | |
| Advanced | Log level; Open log folder | |
| Advanced | Copy diagnostic report | Version, config problems, recent log lines, with paths removed |

## The design rounds

Numbering continues from `16-profiles`. Prompts go in `.stitch/prompts-round6.md` onward, through the
`stitch-project` workflow (made-up data, review each PNG for invented features, user approves).

**Stitch-generated (6 full screens)**

| # | Screen |
|---|---|
| 17 | Buttons page with the device rail (two made-up extra devices, one offline) |
| 18 | Settings (may need a second screen if it doesn't fit 1280x760) |
| 19 | Button tester |
| 20 | G HUB is running |
| 21 | Problems list |
| 22 | Scan for games |

**Hand-edited from approved HTML**: the device dropdown open; the asleep device block; the read-only banner on a
profile; undo/redo in the title bar; the battery tooltip; a "write failed" notice; the dialogs New profile, Add app
or folder, Delete profile, Save to mouse confirm (Restore backup and Quit G HUB reuse the confirm layout).
Daemon-start-failed, No device and No pages are simple empty states and can be one hand-edited screen with three
variants **(call)**.

**Added from the builder check (call: the goal "every state is designed" wins over the shorter list)**, also
hand-edited:
- Project 3's states on the approved pages: per button **native / software** on Buttons (12); on Profiles (16), the
  profile's **on-board** status (slot 2–5 or none) and **"out of date on mouse"**, and the warning shown when
  switching to an out-of-date profile (buttons-macros design, *Out of date*).
- Scan for games while scanning, and when it finds nothing.
- The backup list under Settings → Files (the Restore dialog is only the confirm).
- Quit G HUB failed, and "G HUB was started again by its updater".
- Notices (profile switched, battery low or critical, write failed), shown **inside the window only** **(user)**.
  OS notifications for some of them (battery level first) come later, as their own change **(user)**; not in
  project 4.

That brings the hand-edited pieces to about 16, so the design phase is about 3 evenings rather than 2.

Each piece is reviewed in the brainstorm browser tab, then uploaded to Stitch and listed in
`.stitch/metadata.json` like rounds 2–3. Design is done when every row above is approved.

**Design phase done, 2026-12-04 (user approved every row):** screens `17-buttons-rail` … `27-notices` in
`.stitch/designs/`, each in `.stitch/metadata.json` with its Stitch screen id; the new components are in
`.stitch/DESIGN.md`. Built by hand from the approved 17 frame and reviewed in the browser tab, then uploaded, so
the sidebar is identical everywhere; Stitch's own Settings (`14ff5df4…`) is kept for comparison only. Settings is
one scrolling page with a section list (user). Problems is a popover (user). Notices sit bottom-right of the page
area (call).

## The build (later, after the design rounds and project 3)

Requirements from the tray design (project 5): on start the GUI connects to the daemon or starts it
(`connect_or_start`), which brings the tray up; the GUI is **single-instance per instance**, and starting it again
brings the open window to the front (the tray's Open tavo relies on this); it never runs as admin; the app needs an
icon (the tray draws a placeholder until then).


Already decided in the umbrella spec: crate `tavo-gui` (bin), depends only on `tavo-core` and `tavo-ipc`, with a
`fake` feature for a fake daemon; gpui-kit with `gpui-fast`; copy OldProject's GUI pieces (`theme/`, `widgets/`,
`session/`, `fake/`, `shell/`) and adapt them. The build gets its own plan once design is done.

What the build will need from the daemon that doesn't exist yet (listed so project 3 and the build plan can
account for it, not designed here):
- Typed config edits for creating, renaming, deleting and re-parenting profiles and adding or removing app links
  (profiles spec: "the GUI adds typed edits for them in project 4").
- Settings keys above, read and applied by the daemon where they change its behaviour.
- Quit G HUB; game library scan; lights off on lock or sleep; apps that never switch; DPI-stage-on-switch choice;
  battery poll interval and history reset; diagnostic report; DPI level on the DPI lights.
- Device list including offline devices seen this session.

## Left to the builder

- Exact copy text, icon choices (Material Symbols, or Lucide by setting, per `DESIGN.md`) and sizes within `DESIGN.md`.
- Whether Settings is one long scrolling page or tabs, if it doesn't fit one screen.
- Settings key names in `settings.toml`.
- How the Xbox library is found.
