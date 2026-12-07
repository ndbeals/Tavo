# On-board diff: what a profile's slot on the mouse holds, against what saving would write

Date: 2026-12-07. Status: draft, awaiting approval. Size: a project (macro decoder, daemon diff, IPC field, GUI widget, CLI line).

## Intent and why

The Profiles page shows only that a slot is `Saved`, `OutOfDate` or `Unknown` (`engine.rs` `refresh_onboard`: byte-for-byte compare of the sectors a save would write with the sectors the mouse holds). The user cannot see *what* differs. They want to use that list for two things: deciding whether to press "Save to mouse", and finding out why the mouse acts differently from what the window says (a profile with a slot 2-5 runs the stored copy; `default` runs in host mode, but its slot 1 supplies every value it leaves unset and is what the mouse runs when tavo is not running).

## Goals

- A read-only list, in the "On the mouse" box of the Profiles page, of every stored setting where the profile differs from its slot: report rate, the five DPI stages, the default and shift stage, buttons G1 to G16, and the macros the buttons point at (what each macro does, not just that it differs).
- The same list from the CLI (`tavo profile show`), so it can be checked without the window.
- No false differences: both sides go through the same decoder.
- One line for what a slot cannot hold: lighting (saving writes no LED bytes; the daemon sends lighting live in every mode), and the G-Shift layer and other non-native buttons (software only; already reported as `NotOnboard` problems).

## Non-goals and anti-goals

- No per-row actions (no "copy this value to the mouse"); the only action stays "Save to mouse".
- Lighting is not compared, and the widget says so. It must never show a lighting difference it cannot know.
- No flash writes, ever, from this feature. Reading sectors is what the daemon already does; this adds no new reads beyond the macro sectors a slot's buttons point at (see constraints).
- A false "all matches" is the worst outcome: if a sector can't be read, or its CRC is bad, the widget says "can't compare", never "same".

## Constraints

- Mouse safety rules in CLAUDE.md apply: reads only; never touch the firmware-update features; one program at a time on the mouse.
- Only `tavo-daemon` links `tavo-hidpp`; the GUI and CLI get the diff over IPC. Types live in `tavo-core`/`tavo-ipc`; `mise run schema` after changing them.
- Tests never open a real HID device. Fixtures are hex strings.
- `held()` in `engine.rs` reads a sector once until a save; the diff must reuse that cache, not read again on each request.
- A slot holds 16 binding entries and no G-Shift layer; the macro sectors for slot N are `macro_sectors(N, count)`.
- The macro body format is documented in `docs/protocol.md` (opcodes `01`, `02`, `03`, `40`-`46`, `60`, `FF`; `00`-`1F` are 1 byte, `40`-`5F` are 3 bytes with big-endian arguments). Only an encoder (`macro_bytes`) exists; the decoder is new and needs its own tests from fixtures.

## Approaches considered

1. **Typed diff computed in the daemon (chosen by the user).** Decode what the mouse holds (profile sector with `onboard_profile`, plus a new macro decoder for the sectors its buttons point at), compile what a save would write with the existing `image()`, decode that the same way, and diff field by field into rows. Sent over IPC; the GUI and CLI only draw it. Cost: a macro decoder, an IPC field and a schema change.
2. **Byte diff labelled from the layout.** Cheapest, but the output is hex ranges, not "G6: Ctrl+V -> unset".
3. **Diff in the GUI.** Needs the compile rules (what falls back to slot 1, what a slot can't hold) copied into the GUI, which would drift.

## The design

Daemon (`profiles/engine.rs`, `onboard/`):
- A new decoder in `tavo-hidpp/src/decode.rs` turns a macro sector body into a list of steps (the inverse of `macro_bytes`); an unknown opcode becomes an explicit "unknown" step that compares by bytes.
- A new function in `onboard/` takes (held profile sector, held macro sectors, compiled image) and returns `Vec<DiffRow>`: `{ setting: label, profile: text, mouse: text }`, only for differing settings, plus a count of matching ones. Labels are the window's own ("DPI stage 3", "G6 button", "Report rate").
- Computed in `refresh_onboard` next to the existing state, kept with it, and returned with the profile reply. If any needed sector is unreadable or fails its CRC, the result is `Unknown` with a reason, and rows are not produced.
- `OutOfDate` stays the byte-for-byte test; the rows are the semantic view of it. `OutOfDate` with no rows is allowed: it means only bytes tavo doesn't read differ (LED bytes, padding, a macro moved to another offset with the same steps). The widget then shows "Differs in bytes tavo doesn't read", never "matches".
- Rows compare what a save would write with what the slot holds, setting by setting, so a value the profile leaves unset also differs when the slot holds something other than the slot-1 base it would be filled from (slots 2-5; e.g. the factory 1000 Hz). For `default` (slot 1 is its own base) unset values never differ, so its rows are rare and its out-of-date state is mostly the unread bytes above.
- Macros: a button's binding is followed only if its sector is one of `macro_sectors(slot, count)`. A pointer anywhere else is shown as a difference ("points at a macro outside this slot"), not as "can't compare". A macro body ends at `FF` or the end of its sector; `60` (jump), `02` and `03` are kept as steps and not followed. Macros are compared step by step.
- Staleness is as today: sectors are read once until a save or a reconnect, so a change made behind the daemon's back (G HUB) shows only after one of those. The widget shows when the slot was last read, so a stale list is visible.

IPC (`tavo-ipc`, `tavo-core`): a diff type (rows, matching count, not-stored lines) as a new field on `ProfileReply` only (not on the profile list), computed for every slot profile in `refresh_onboard` and kept beside the state; `OnboardStatus` stays `Copy`. Regenerate `schema/`.

GUI: a widget under `widgets/` (pages may not use kit components directly) used from `on_the_mouse()` in `pages/profiles.rs`: a three-column list (setting, profile, on the mouse), "N more settings match", the not-stored note ("Lighting and the G-Shift layer aren't stored on the mouse"), and a "can't compare" state with its reason. Empty and `Saved` show "Matches the mouse". It also feeds the reworded out-of-date notice: a "See what differs" action is a possible later step, not part of this.

CLI: `tavo profile show` prints the rows under the existing "on-board slot" line.

Fake daemon (`tavo-gui/src/fake`): produces diffs from the seeded profiles so the window and its tests run without a mouse.

## Left to the builder

Exact row wording and ordering; how a macro is summarised in one line; the IPC field name; whether the GUI list scrolls or truncates past a number of rows; test fixture choice (real sectors from `docs/protocol.md`).

## Calls made by the author (not yet confirmed by the user)

- The diff covers only what a slot stores; lighting is one explanatory line.
- G-Shift and other non-native buttons are listed as "not stored", not as differences.
- Rows are produced in the daemon, so the GUI and CLI cannot disagree.
- Rows are exactly what a save would change, including values a slot 2-5 profile leaves unset (they would become slot 1's). For `default` unset values never differ.
- Staleness of the read sectors is accepted as it is today; the widget shows when the slot was last read.
- A macro sector that fails its CRC, or an image that can't be built, gives "can't compare" with the reason, and no rows.

## Correction (2026-12-07, after the final review)

A slot does hold a G-Shift layer (bytes 96..160; `docs/protocol.md` H4 proved it on the mouse), so the diff compares it too: rows are "G-Shift G6 button" and "G-Shift G6 macro", and its macro pointers are followed. The not-stored note says only that lighting isn't stored. A button off (`FF FF FF FF`) reads "Off" on both sides, and the report rate is compared by its stored byte (0 and 1 both read as 1000 Hz).
