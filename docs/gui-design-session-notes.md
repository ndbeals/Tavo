# GUI design phase: session notes (2026-12-04)

What the design-rounds session (plan `docs/superpowers/plans/2026-12-04-gui-design-rounds.md`) learned or decided that
lives nowhere else. Screens: `.stitch/designs/17-*` … `27-*`; ids and per-screen notes: `.stitch/metadata.json`
(git-ignored, local only).

## For the build (phase 2)

- **On-board slot text.** 16 and the screens built on it (22, 25c/d, 26, 27) show "Onboard slot 1". The spec says
  slots 2–5 or none: build "On-board: slot N" with N in 2–5, as in 25a.
- **Device-block chevron (dropdown mode).** No chevron at rest; it shows on hover and while the list is open (23a).
  DESIGN.md says the same.
- **Stitch's Material colour classes** in the approved HTML (`text-on-surface-variant` on the window controls,
  `text-on-primary` / `hover:bg-primary` on "+ New profile") are not design tokens: build with DESIGN.md colours.
- **Colours outside DESIGN.md that the approved screens do use:** `#a9b1d6` (unselected page-list text, from 12),
  `#00000080` (dialog dim overlay), and the destructive confirm button (solid Neon Rose, Midnight Ink text, user-approved).
- **Full Settings page:** `18-settings.png` shows only the top; `18b-settings-full.png` is the same approved HTML at full height.
- **Copy to confirm:** 24 variant 5 names G HUB's updater service "LGHUB Updater"; the real name is unchecked.
- **User calls made in review:** Settings is one scrolling page with a section list inside the view (like gpui-kit's
  settings widget); Problems opens as a popover; notices sit bottom-right of the page area.

### Minor review findings left as approved (fix in the build if cheap)

- 25d: header says Racing is active but the tree still selects Shooter. 26: "Delete Games?" while Shooter is selected.
- Extras beyond the spec: 19 (Clear, timestamps, "Held now"), 24 v1 ("Open log folder", and a device name the window
  can't know if the daemon never started), 24 v4 ("Check again"), 23a ("seen 40 min ago"), 23b (page hint line).
- 23b's header lacks the Base / G-Shift switch. G915 TKL at 41% is shown in amber (amber means battery low).
- 25a's "out of date on mouse" tag sits under the slot line, not beside Save to mouse.
- The "while running" select text touches its chevron (from 16). 20 and 24 v5 copy wraps to two lines.
- 23c: a stray "P" (PROFILE label) shows beside the tooltip.

## How the screens were made (deviations from the plan)

- Only 17 started in Stitch (`edit_screens` on 12). 18–27 were hand-built from 17's HTML frame, so the title bar,
  rail and sidebar are identical everywhere, reviewed in the brainstorm browser tab, then uploaded to Stitch as HTML.
  19–22 have no `prompts-roundN.md` entry; their metadata notes name the source file.
- Stitch's own Settings screens are kept for comparison only (ids in metadata): it dropped the rail (edit on 12),
  clipped the Theme select, and used a ⌘ icon for Macros.
- No per-task commits: `.stitch/` was git-ignored during the session. After it, `.stitch/` is tracked except
  `metadata.json` (the user's call: not yet), and DESIGN.md's project-id line points to `metadata.json`.

## Stitch MCP behaviour (add to the `stitch-project` skill, which is git-ignored)

- `edit_screens` **does not edit in place**. It can create a **hidden screen**: its id is in the response
  (look for `"name": "projects/…/screens/<id>"` and the `files/<id>` entries), `list_screens` and
  `get_project` never show it, `get_screen` returns it by id. One edit returned only a `DomOperationEvent`
  (`dom_operations` with selectors and HTML) and no screen; applying those operations to the source HTML locally
  reproduces the edit exactly.
- `generate_screen_from_text` with the design system returned in about a minute and the screen was listed at once.
- `stitch_dl.py` takes bare file ids (the part after `files/`), not `projects/…/files/…` names (404).
- Uploads: `upload_to_stitch.py` with `--api-key` read in the same shell command, no `--api-url`. A subagent that
  improvised its own key handling got HTTP 401 "API keys are not supported"; this works:
  `KEY=$(uv run --no-project python -I -c "import json,os;print(json.load(open(os.path.expanduser('~/.claude.json'),encoding='utf-8'))['mcpServers']['stitch']['headers']['X-Goog-Api-Key'])")`
  then `--api-key "$KEY"`. The response gives the new screen id and file ids; no need to poll.
- The user wants Stitch work (uploads, generation, fetching) done by **Haiku subagents**.

## Review workflow that worked

- Local PNGs: headless Edge,
  `msedge --headless=new --disable-gpu --user-data-dir=<scratch> --hide-scrollbars --force-device-scale-factor=2
  --window-size=1312,792 --virtual-time-budget=10000 --screenshot=<out.png> file:///<abs path>` (absolute path,
  or the page fails to load).
- The brainstorm server (`start-server.sh --project-dir <dir> --open`) shows only the **newest** file in
  `content/`. To review several screens at once, write one page of `<iframe srcdoc="…">` blocks, one per screen.
- Show a full-height render too when a page scrolls, or the approved PNG hides the lower half (the 18 / 18b miss).

## Caveats

- `.stitch/assets/` (now tracked) holds line art of many Logitech devices.
  Check the licence before pushing the repo anywhere public.
- The merge (`d757b89`) changed only docs, `.gitignore` and `.stitch/`; the Rust tests were not run on it.
