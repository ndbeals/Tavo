# DPI slider like G HUB's, with stages kept in DPI order

Date: 2026-12-06. Status: approved 2026-12-06; built without a separate plan.

## Intent
G HUB's DPI scale is a good widget; copy it on the DPI page. The firmware cycles slots in number order, so slot 1 must be the lowest DPI and slot 5 the highest; today nothing guarantees that (the user's profile has 400 under stage 5, and `compile.rs` writes stage n to flash slot n as it is, so the mouse's DPI up/down buttons go the wrong way).

## Goals
- The scale's dots are clickable and draggable. Click focuses that stage's number field (as today). Drag changes its DPI.
- The label over each dot is its DPI value (not the stage number). The active stage's label is underlined. The default stage keeps its filled dot.
- Stages are always in DPI order: stage 1 lowest, stage 5 highest. Dragging a dot past its neighbour swaps the two stages' order.
- Narrow view: labels that would overlap don't. The later label moves up one line (more lines if needed) and gets a small arrow pointing down to its dot.

## Non-goals
- Dragging a dot off the scale to delete it (the trash button stays). DPI-shift diamond on the scale (the shift line stays as it is). Changing the rows below the scale (number field, Default radio, delete, "Active now" tag).
- Silently rewriting hand-edited profile files.

## Constraints
- Only `tavo-daemon` links `tavo-config`; the GUI links only core and ipc. IPC type changes need `mise run schema`.
- Stages merge across inheritance by stage number; GUI rows/fields are keyed by stage number. So stage numbers in files are not renumbered by resolve.
- A drag writes config once, on release, never per mouse move (each write makes a backup).
- Tests never open a real mouse.

## Approaches (picked: C)
- A. Window only: the drag swaps two stages' values. Hand edits and CLI edits can leave flash out of order.
- B. Sort when resolving: renumber merged stages by DPI. Breaks "stage 3 on screen = key 3 in the file", inheritance and delete. Rejected.
- C. Sort on edit, warn on read (picked): the daemon normalises on every stage edit; the window sends the full result of a drag; an out-of-order file gets a profile warning.

## Design (C)
**Daemon (`config_edit.rs`)** After a batch of `MouseSetting`s that contains a `DpiStage` or `DefaultStage` is applied to a profile's own mouse settings (other batches, e.g. lighting or buttons, never touch stages), normalise: take the profile's own stage numbers, sort the DPIs ascending (stable, ties keep number order) and assign them to the sorted numbers. `default_stage` follows its entry: it points at the number its DPI entry moved to, including an entry that was edited in the same batch. Numbers are never added or removed; gaps stay. `shift` is a DPI value and is untouched.

**Core (`resolve.rs`)** New warning `ProfileProblem::StagesNotAscending` (profile, mouse), raised when the resolved stages, taken in number order, are not ascending. It covers hand-edited files and a child that sets only some stages over a parent's. The warning is shown by the existing problems UI (`shell/problems.rs`). It says to re-save the profile's stages (a stage edit fixes a profile whose own stages are out of order); where the cause is a parent's stages, set all five in this profile or fix the parent. Only a drag copies inherited stages in; typing, add and delete don't. Regenerate schema.

**Window**
- `dpi_vm.rs`: pure functions: DPI from a position on the scale (inverse of `scale_position`, snapped with `accept_dpi` to the mouse's DPI list), and `drag_settings(rows, stage, new_dpi)`: the list with that stage's DPI replaced, sorted, and a `DpiStage` setting for every stage whose DPI changed (inherited stages in between get copied into this profile; unavoidable if the order is to hold), plus `DefaultStage` if the default's entry moved. Nothing is sent if nothing changed.
- `widgets/dpi_scale.rs`: dots draggable (mouse down on a dot, move, up). While dragging the dot follows the pointer and its label shows the snapped DPI; on release one `drag_settings` request goes out. Read-only profiles can't drag. Label lanes: a pure function from the dots' x positions and label widths (mono font, fixed width per character) to a lane per label, greedy left to right, first lane where it clears the previous label there by a small gap; lane > 0 draws a short arrow down to its dot. Needs the scale's width at render.
- `dpi.rs`: pass DPI, active and default to the scale; underline comes from `StageRow.active`.

## Tests
- Daemon: normalise sorts, default follows (also when the default's DPI is edited in the same batch), ties, gaps, shift untouched.
- Core: warning raised for out-of-order resolved stages, not otherwise.
- VM: position to DPI round trip, drag crossing neighbours, drag with inherited stages, no-op drag.
- Widget: label lanes (no overlap, arrow only on raised labels), click still focuses the field, a drag sends one request.

## Calls I made (not the user's)
Normalise only on batches that touch stages. Partial overrides of a parent are warned about, not fixed. An inherited `default_stage` is not rewritten, so it can point at a different DPI after the profile's own stages move (accepted drift). Focus stays on the stage number the user is in; the active underline follows the DPI (as `stage_rows` already matches by DPI). The fake daemon's edit path (`fake/changes.rs`) gets the same normalisation. The button engine's current stage index is reapplied as today.
Keep the rows below the scale; labels show DPI not stage number; commit on release only; inherited stages in a drag are copied into the profile; ties keep number order; warn instead of rewriting files.

## Left to the builder
Pixel sizes, arrow shape, label gap, how the scale learns its width in gpui, exact warning wording, the `mise run gui:screens` capture of a narrow window.
