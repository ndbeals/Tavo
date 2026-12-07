# Session notes, 2026-12-07: the inheritance view on the Profiles page

What was built is in commit `a3b9b1c` (plus the commit that added this file, which fixes the default-stage dot
on DPI stages with gaps in their numbers); the design is in `.stitch/DESIGN.md` ("Profile identity colours"). This file
holds what only lived in the conversation: what is unverified, the shortcuts taken and the follow-ups.

## State when the session ended

- Both commits are on `main`, not pushed. `mise run test` passed 859 (7 skipped); build passed; clippy's only warning is
  the older `type_complexity` one in `profiles/engine.rs`.
- Nothing touched the real mouse or daemon. Every window run was the fake daemon.
- `.superpowers/` is still untracked (see the buttons session notes).

## Never seen in a real window

Tests and static captures only (a capture can't hover or drag, though two caught the pointer over a row):

1. The "From <profile>" hover popover.
2. Dragging a matrix column, and the divider between the grouped list's two columns. Whether a dragged width
   survives picking another profile has no test.
3. A chain longer than three profiles: the cards wrapping, the matrix scrolling far sideways, colours 3 to 10.
4. The G-Shift card (the fake data has no G-Shift bindings).
5. A window narrower than 1100 px (the list stacks in one column), a broken profile file (read-only), and the matrix
   with a filter that leaves nothing.

`docs/gui-screens.md` still marks `29-inherit-grouped` and `29-inherit-matrix` "not seen by the user".

## Decisions

- **The user's:** the grouped list from round 8's concept C, with the matrix (concept B) behind a switcher; the full
  "Switch to this profile when" section stays; cards run child to parent, left to right, arrows pointing parent to
  child; the matrix is Final, then the child, then its ancestors; all columns resizable; green for the "active"
  profile and a list of ten colours for the rest.
- **Assumed, never confirmed:** "active profile" means the profile **being viewed**, not the one running. The user was
  asked, then said "build". If green should follow the running profile, change `Palette::chain`'s callers.
- **Mine:**
  - Override copies the value the profile has now, so a later change in the parent no longer shows through. All DPI
    stages are copied at once; overriding a DPI-shift button does not copy the shift value.
  - "Override here" is always visible. The mock showed it on hover only, which left invisible Tab stops.
  - The popover is the house text tooltip (no coloured dot), column headers have no coloured top stripe, and reset is
    the word "reset", not an icon.
  - Under a read-only profile the view switcher, filter and cards are disabled too, so the view can't be changed.
  - An eleventh ancestor starts the ten colours again.
  - Two changes to the rows behind the page: a DPI shift value from a different profile than its button is its own
    row, and inherited DPI stages name the nearest profile that sets one.

## Colours

- Picked for contrast on `#1a1b26` and so that **neighbours** in a chain differ, colour-blind vision included (the
  `dataviz` skill's `validate_palette.js`). Colours far apart in the list can look alike; the profile name is always
  shown with the colour. The validator's lightness-band and chroma checks fail on purpose: they are for chart fills,
  and these colour text.
- They are theme keys (`tavo.chain_1` to `tavo.chain_10`). A light theme must set its own; the defaults are for dark.

## Shortcuts (not marked `shortcut:` in the code)

- The grouped list's height is added up by hand from fixed row heights (`ROW`, `STAGES_LINE`, `REPLACED_LINE`),
  because the draggable split needs a definite height. A row that grows without the sum growing is clipped.
- In the matrix, a profile's column shows the value as it resolves in that profile. For DPI stages that includes the
  stages it inherits, and a DPI-shift button shows that profile's shift value, while Final shows the viewed one's.
- Grouped/Matrix and the filter are not remembered after the window closes. Column widths are kept by position, not
  by profile.

## Stitch

- The online copies of `29-inherit-grouped` and `29-inherit-matrix` are out of date: the local HTML was patched by
  hand and recoloured. Uploading sends it to Google, so ask first. `28-inherit-*` are the four concepts, kept for
  reference. The approval notes are in `.stitch/metadata.json`, which git ignores.
- `stitch_dl.py` got HTTP 404 for every freshly generated screen; the MCP `download_file` tool worked. Worth adding to
  the `stitch-project` skill.
- A patched mock was re-rendered with headless Edge:
  `msedge --headless=new --window-size=1280,1024 --force-device-scale-factor=2 --virtual-time-budget=10000 --screenshot=<png> <file url>`.

## Follow-ups, roughly in order

1. Try the checks above with `mise run run:gui:fake`.
2. `fake/gallery.rs` still draws a "Show inherited settings too" checkbox, which the page no longer has.

## How the user wants git handled

Commit when asked, straight to `main`: no feature branch. Never push unless asked.
