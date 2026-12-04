# Project 4, phase 1: GUI design rounds Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Design and get the user's approval for every remaining screen and state of the tavo window, in Stitch, before any GUI code.

**Architecture:** Six full screens are generated in Stitch from prompts. The small pieces are hand-edited copies of
approved Stitch HTML, reviewed in the brainstorm browser tab, then uploaded to Stitch. Every approved screen ends
up as `.stitch/designs/NN-<name>.html` + `.png` and an entry in `.stitch/metadata.json`. Phase 2 (the gpui-kit
build) gets its own plan after this one is done.

**Tech Stack:** Stitch MCP (`stitch` server), `stitch-project` skill and its `stitch_dl.py`, `stitch::generate-design`,
`stitch::upload-to-stitch`, `enhance-prompt`; the brainstorming visual companion server for reviews.

**Spec:** `docs/superpowers/specs/2026-12-04-gui-design.md` (decisions) and `.stitch/DESIGN.md` (look).

## Global Constraints

- Read `.claude/skills/stitch-project/SKILL.md` before the first Stitch call of every session; it wins where other Stitch skills disagree.
- Everything sent to Stitch leaves the PC: **made-up sample data only**. Reuse the existing set: profiles Default (fallback), Desktop, Browser, Games, Shooter, Strategy, Racing; macro "Reload burst"; app paths `D:\Games\ExampleShooter\ExampleShooter.exe`, `D:\Games\Arena\`; battery 78%. Extra devices: "G915 TKL" (keyboard, 41%) and "PRO X Headset" (offline). Never real paths, logs, serials or usernames.
- No firmware-update screens, buttons or wording. No invented features: each prompt lists the exact controls and says "no invented features beyond what is listed".
- Window 1280 x 760, 34px title bar, 200px sidebar, Tokyo Night tokens from `.stitch/DESIGN.md`. Every prompt starts with the purpose paragraph and constraints line from the `stitch-project` workflow.
- `generate_screen_from_text`: `projectId` and `designSystem` from `.stitch/metadata.json`, `deviceType DESKTOP`, `modelId GEMINI_3_8_FLASH`. A timed-out call is **not resent**: poll `list_screens`.
- Download with `uv run --no-project python -I .claude/skills/stitch-project/scripts/stitch_dl.py <projectId> .stitch/designs <htmlFileId>=NN-<name>.html <pngFileId>=NN-<name>.png`.
- Hand-edited pieces start from an **approved** HTML file (12–16, or one approved in this plan) and keep its markup and classes; only the changed part is new.
- Before any upload, read the PNG or HTML and confirm it shows nothing personal. Uploads use the `stitch::upload-to-stitch` skill, scripts run as `uv run --no-project python -I <script> ...`.
- The user approves every screen. Nothing is committed as approved before that.
- Commit locally after each task; never push.

## Review Focus

1. **Stitch invents things** (search boxes, avatars, nav items, settings the mouse lacks). Each generated screen's review step lists them in `metadata.json`'s `note` so the build leaves them out.
2. **Clipped controls or overflow at 1280x760** (rounds 1–5 hit clipped selects twice). Each review step checks selects, long mono values and the Settings page fit, and fixes by hand-edit before approval.
3. **Sidebar drift between screens**: the rail-mode sidebar (17) and the dropdown-mode sidebar (12–16) must show the same device block, profile picker, page list and gear. Task 7 checks every new screen against 17 and 12.
4. **Real data leaking into a prompt or upload**: each prompt is checked against the sample-data list above before it's sent.
5. **Token drift in hand-edited pieces** (colours or radii typed by hand instead of the DESIGN.md values): each hand-edit step greps its new CSS for hex values not in DESIGN.md.

---

## How every generated screen goes (used by Tasks 1–6)

1. Write the prompt with the `enhance-prompt` skill into `.stitch/prompts-roundN.md` under `## NN-<name>`.
2. Check it against the sample-data list (Review Focus 4). Show the user the prompt only if they ask.
3. Generate (`stitch::generate-design`), then download HTML and PNG to `.stitch/designs/`.
4. Read the PNG. List invented features and clipping (Review Focus 1, 2). Fix small problems with `edit_screens` or a hand-edit plus upload.
5. Show the user the PNG; iterate until they approve.
6. Add the screen to `metadata.json` (`id`, `title`, `file`, `deviceType`, `prompt` or `note`, invented features in `note`). Commit.

## How every hand-edited piece goes (used by Tasks 7–11)

1. Start the visual companion server (`--project-dir .`) if it's not running; check `state/server-info` exists and `state/server-stopped` doesn't.
2. Copy the named approved HTML into the server's `content/` dir as `NN-<name>.html` (full document, so it's served as is) and make the edit.
3. Grep the new CSS for hex values not in DESIGN.md (Review Focus 5).
4. Tell the user the URL and what's on screen; iterate until they approve. Variants of one piece go on one page, side by side, unless the window context matters.
5. Copy the approved HTML to `.stitch/designs/`, upload it to Stitch, download its PNG, add it to `metadata.json` with a `note` naming its source file. Commit.

---

### Task 1: Screen 17, Buttons with the device rail

**Files:** Create `.stitch/prompts-round6.md`, `.stitch/designs/17-buttons-rail.html`, `.png`; Modify `.stitch/metadata.json`

Contents (spec: *Device switching*, *Button tester*, project 3 per-button state):
- 40px device rail left of the sidebar: G502 (selected, accent left edge), G915 TKL, PRO X Headset (dimmed, offline).
- Sidebar as 12-buttons, plus a gear icon at the bottom and an "N problems" slot left empty here.
- Buttons page as 12-buttons, plus a secondary **"Test buttons"** button in the header, and per callout a small mono tag **native** or **software** (G9 macro = software, the rest native).
- Undo / redo icon buttons in the title bar, left of the window controls.

- [ ] **Step 1:** Generate and review per *How every generated screen goes*.
- [ ] **Step 2:** Check the rail sidebar against 12-buttons: same device block, picker, page order (Review Focus 3).
- [ ] **Step 3:** User approves; metadata; commit `Design round 6: buttons with device rail`.

### Task 2: Screen 18, Settings

**Files:** Create `.stitch/prompts-round7.md`, `.stitch/designs/18-settings.html`, `.png` (and `18b-settings` if it doesn't fit)

Contents: every row of the spec's *Settings* table, in its five sections (General, Profiles, Devices, Files, Advanced), form rows per DESIGN.md. Start with Windows shows a UAC shield icon. Files includes the **backup list** (3 made-up backups, each with a Restore button). "Quit tavo daemon" is a danger-ghost button with its note. Gear in the sidebar selected; no page in the page list selected.

- [ ] **Step 1:** Generate and review. If it overflows 760px, the user picks: one scrolling page shown as two screens (18, 18b), or section tabs.
- [ ] **Step 2:** Check every Settings row from the spec is present and nothing else (Review Focus 1).
- [ ] **Step 3:** User approves; metadata; commit `Design round 7: settings`.

### Task 3: Screen 19, Button tester

**Files:** Create `.stitch/prompts-round8.md`, `.stitch/designs/19-button-tester.html`, `.png`

Contents: opened from Buttons' "Test buttons"; the page header shows "Test buttons" with a "Done" button back to Buttons. The G502 drawing (both views, as 12-buttons) with G4 and G6 lit (pressed) in the accent fill; a mono list on the right of the last presses ("G6 down", "G6 up", "G4 down"), and a hint: "Press any button. Nothing is sent to apps while testing." **(call: the hint)**

- [ ] **Step 1:** Generate; if Stitch can't draw the traced mouse, hand-edit 12-buttons' SVG into the result instead.
- [ ] **Step 2:** User approves; metadata; commit `Design round 8: button tester`.

### Task 4: Screen 20, G HUB is running

**Files:** Create `.stitch/prompts-round9.md`, `.stitch/designs/20-ghub-running.html`, `.png`

Contents (spec: *When there's no mouse to talk to*): dropdown-mode sidebar, device block "G502 LIGHTSPEED · Blocked by G HUB" (Amber), pages dimmed; page area centered: "G HUB is running and controls the mouse.", one line of Faded Comet explanation, primary **Quit G HUB** button, ghost "Check again".

- [ ] **Step 1:** Generate and review.
- [ ] **Step 2:** User approves; metadata; commit `Design round 9: G HUB running`.

### Task 5: Screen 21, Problems list

**Files:** Create `.stitch/prompts-round10.md`, `.stitch/designs/21-problems.html`, `.png`

Contents (spec: *Errors*): the "2 problems" tag under the device block, open as a popover or page (Stitch's pick, user decides): two made-up problems, e.g. `profiles/shooter.toml:14  unknown key "dpi_stage"` and `settings.toml:3  pinned profile "racer" doesn't exist`, each with **Open file**; a line "The last good settings stay in use until the file is fixed."

- [ ] **Step 1:** Generate and review.
- [ ] **Step 2:** User approves; metadata; commit `Design round 10: problems list`.

### Task 6: Screen 22, Scan for games

**Files:** Create `.stitch/prompts-round11.md`, `.stitch/designs/22-scan-games.html`, `.png`

Contents (spec: *Profiles page additions*): a dialog over the Profiles page (16): "Found 5 games", rows with checkbox, made-up game name, library tag (Steam / Epic / GOG / Xbox), mono install folder under `D:\Games\`; games that already have a profile are checked-off and disabled with "has a profile"; primary "Create 3 profiles" (count follows the checks), secondary Cancel. Note line: "New profiles go under Games."

- [ ] **Step 1:** Generate and review.
- [ ] **Step 2:** User approves; metadata; commit `Design round 11: scan for games`.

### Task 7: Sidebar and window pieces (hand-edited)

**Files:** Create `.stitch/designs/23-sidebar-states.html`, `.png`. Source: `12-buttons.html`, `17-buttons-rail.html`

One page, side by side: (a) the device dropdown open, listing the three devices; (b) the asleep device block ("Asleep · changes apply when it wakes", battery dimmed) with Save to mouse disabled in the header; (c) the battery tooltip (`4.02 V · read 3 min ago · not charging`); (d) the "2 problems" tag in place.

- [ ] **Step 1:** Make and review per *How every hand-edited piece goes*.
- [ ] **Step 2:** Compare 17–22 against 12 and 17 for sidebar drift (Review Focus 3); fix any by `edit_screens` or hand-edit.
- [ ] **Step 3:** User approves; upload; metadata; commit `Design: sidebar states`.

### Task 8: Empty and blocked states (hand-edited)

**Files:** Create `.stitch/designs/24-empty-states.html`, `.png`. Source: `20-ghub-running.html`

Variants in one page: daemon failed to start (error line in mono, log path, Retry); No device found ("Plug in the receiver."); device with no pages ("tavo can't configure this device yet."); Quit G HUB failed (reason, "Try again"); "G HUB was started again by its updater" (amber, with how to stop the updater as one line).

- [ ] **Step 1:** Make, review, user approves, upload, metadata, commit `Design: empty and blocked states`.

### Task 9: Profiles page states (hand-edited)

**Files:** Create `.stitch/designs/25-profiles-states.html`, `.png`. Source: `16-profiles.html`

Variants: (a) "ON THE MOUSE" showing **On-board: slot 2** and the tag **out of date on mouse** (amber) beside Save to mouse; (b) a profile with no slot ("Not on the mouse"); (c) the read-only banner for a broken file (`profiles/shooter.toml line 14`, Open file) with the detail fields disabled; (d) the in-window notice shown when switching to an out-of-date profile ("Racing is out of date on the mouse; using what's saved there.").

- [ ] **Step 1:** Make, review, user approves, upload, metadata, commit `Design: profiles states`.

### Task 10: Dialogs (hand-edited)

**Files:** Create `.stitch/designs/26-dialogs.html`, `.png`. Source: `16-profiles.html` (and `22-scan-games.html` for dialog chrome)

Variants, each a dialog over a dimmed window: New profile (Name, Inherits from = selected profile); Add app or folder (running-apps list with made-up apps, "Browse for app…", "Browse for folder…"); Delete profile (names the children that move up; "You can undo this."); Save to mouse (slot, list of what changes, amber "Writes to the mouse's flash memory", primary "Save"); Restore backup and Quit G HUB reuse the confirm layout with their spec text.

- [ ] **Step 1:** Make, review, user approves, upload, metadata, commit `Design: dialogs`.

### Task 11: Notices and scan states (hand-edited)

**Files:** Create `.stitch/designs/27-notices.html`, `.png`. Source: `12-buttons.html`, `22-scan-games.html`

Variants: in-window notices (spec: inside the window only): profile switched ("Shooter · ExampleShooter.exe in focus"), battery low (amber), battery critical (red), write failed ("Couldn't apply DPI: mouse didn't answer"); placement bottom-right of the page area **(call)**. Scan for games while scanning (spinner, "Looking in Steam, Epic, GOG, Xbox…") and finding nothing ("No games found in Steam, Epic, GOG or Xbox libraries.").

- [ ] **Step 1:** Make, review, user approves, upload, metadata, commit `Design: notices and scan states`.

### Task 12: Close the design phase

**Files:** Modify `.stitch/DESIGN.md`, `.stitch/metadata.json`, `docs/superpowers/specs/2026-12-04-gui-design.md`

- [ ] **Step 1:** Add to DESIGN.md: the device rail, the gear, notices, dialogs and tooltips as components, with the token values the approved screens used. Layout section: the rail.
- [ ] **Step 2:** Check off every row of the spec's *The design rounds* against `metadata.json`; any row without an approved screen goes back to its task.
- [ ] **Step 3:** Mark the spec's design phase done (one line under *The design rounds* with the date) and run `graphify update .`.
- [ ] **Step 4:** Commit `Design phase done for project 4`. Next: the phase 2 plan (the gpui-kit build).
