# On-board diff Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Show, per slot profile, the list of settings where what the mouse's slot holds differs from what "Save to mouse" would write, in the Profiles page and `tavo profile show`.

**Architecture:** The daemon decodes the held slot (profile sector plus the macro sectors its buttons point at) and the compiled image with the same decoders, diffs them into rows, caches the result beside the existing `OnboardState`, and returns it as a new field on `ProfileReply`. The GUI widget and the CLI only draw it. No flash writes.

**Tech Stack:** Rust workspace; `tavo-hidpp` decoders; tokio daemon; JSON-RPC schema via `mise run schema`; gpui-kit (pages use only `crate::widgets`).

**Spec:** `docs/superpowers/specs/2026-12-07-onboard-diff-design.md`

## Global Constraints

- Reads only: never write flash, never touch DFU features `0x00C2`/`0x00D0`. Tests never open a real HID device; fixtures are hex strings.
- Only `tavo-daemon` links `tavo-hidpp`. `tavo-gui` and `tavo-cli` link only `tavo-core` and `tavo-ipc`.
- Run `mise run schema` after changing IPC/core types. Pages may not use `gpui_kit::component::` (guard test `guards::pages_never_use_kit_components`).
- A macro sector for slot N is one of `macro_sectors(N, sector_count)`; a macro body ends at `FF` or the sector end; opcodes `00`-`1F` are 1 byte, `40`-`5F` are 3 bytes with big-endian arguments; `60`, `02`, `03` are kept as steps, not followed.
- `OutOfDate` stays the byte-for-byte test. Never show "matches" when a sector is unreadable or fails its CRC.
- Work in a tree with other uncommitted changes: re-read a file right before editing it, and don't fix errors in files you didn't change. Run one cargo command at a time. Commit locally only, never push; commit only the files this plan touches.

## Review Focus

- A held macro sector fails its CRC or can't be read: widget says "can't compare" with the reason, no rows (Task 3, Task 4).
- A button's macro pointer is outside `macro_sectors(slot, count)`: shown as a difference, not followed (Task 3).
- `OutOfDate` with no rows: the widget says "Differs in bytes tavo doesn't read", never "matches" (Task 3, Task 6).
- `default` (slot 1 is its own base): unset values never differ (Task 3).
- A profile with no slot / no mouse connected: no diff at all, the box looks as before (Task 4, Task 6).

---

### Task 1: Diff types and the IPC field

**Files:**
- Modify: `crates/tavo-core/src/onboard.rs`, `crates/tavo-ipc/src/types.rs` (`ProfileReply`, line ~118), `schema/*.json` (generated)
- Test: the schema test `tavo-ipc schema::tests::schema_files_are_current`

**Interfaces:**
- Produces (in `tavo_core`, re-exported like `OnboardProfile`):
  ```rust
  #[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
  pub struct DiffRow { pub setting: String, pub profile: String, pub mouse: String }
  #[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
  pub struct OnboardDiff {
      /// Differing settings only, in window order: report rate, DPI stages 1-5, default stage, shift stage, G1-G16, macros.
      pub rows: Vec<DiffRow>,
      /// How many compared settings are the same.
      pub matching: u32,
      /// Why nothing could be compared; then `rows` is empty.
      pub cannot_compare: Option<String>,
      /// The slot differs in bytes tavo doesn't read (set by the engine, Task 4).
      pub unread_bytes_differ: bool,
      /// Settings a slot can't hold for this profile (from `NotOnboard` problems), one line each.
      pub not_stored: Vec<String>,
      /// Unix seconds the slot was last read from the mouse.
      pub read_at: Option<u64>,
  }
  ```
- Produces: `ProfileReply.onboard_diff: Option<OnboardDiff>` with `#[serde(default)]`.

- [ ] **Step 1:** Add the two types and the field. Fix every `ProfileReply { .. }` literal the compiler reports with `onboard_diff: None` (daemon `rpc.rs`, fake daemon, tests).
- [ ] **Step 2:** Run `mise run schema`, then `mise exec -- cargo nextest run -p tavo-ipc`. Expected: pass.
- [ ] **Step 3:** Commit `feat: OnboardDiff type and ProfileReply.onboard_diff`.

### Task 2: Macro decoder

**Files:**
- Modify: `crates/tavo-hidpp/src/encode.rs` (`MacroOp`), `crates/tavo-hidpp/src/decode.rs`
- Test: `crates/tavo-hidpp/src/decode.rs` tests module

**Interfaces:**
- Produces: `pub fn macro_ops(body: &[u8]) -> Vec<MacroOp>` in `decode.rs`; `MacroOp` gains `Jump { sector_offset: u16 }` (opcode `60`, 3 bytes) and `Unknown(u8)` (one byte, any other opcode), both encoded back by `macro_bytes` so decode then encode round-trips. `MacroOp` must derive `Debug, Clone, PartialEq` (add if missing).
- Consumes: the opcode table in `docs/protocol.md` ("Macros" section) and `macro_bytes` for the inverse.

- [ ] **Step 1: Failing tests.** `macro_ops_decode_the_proven_macro`: `43 00 04 40 00 32 44 00 04 40 00 32 02 FF` gives `[Key{down:true,mods:0,usage:4}, Delay(50), Key{down:false,mods:0,usage:4}, Delay(50), RepeatWhileHeld, End]`. `macro_ops_stop_at_end_or_sector_end`: bytes after `FF` are ignored; a body with no `FF` and a truncated 3-byte op at the end yields the ops before it plus `Unknown(op)` for the cut opcode. `macro_ops_round_trip`: `macro_bytes(&macro_ops(x)) == x` for the proven macro, one with `03`, `01`, `41/42`, `45/46`, `60`, and an unknown opcode `7E`.
- [ ] **Step 2:** Run `mise exec -- cargo nextest run -p tavo-hidpp macro_ops`. Expected: FAIL (not defined).
- [ ] **Step 3: Implement** `macro_ops`: loop over the body; opcode length from the table (`00`-`1F` 1, `40`-`5F` 3, `FF` End and stop); a truncated multi-byte op becomes `Unknown(opcode)` and stops.
- [ ] **Step 4:** Run the same command. Expected: PASS. Run `mise exec -- cargo nextest run -p tavo-hidpp` for regressions.
- [ ] **Step 5:** Commit `feat(hidpp): decode macro bodies`.

### Task 3: The diff function

**Files:**
- Create: `crates/tavo-daemon/src/onboard/diff.rs` (declare in `onboard/mod.rs`)
- Test: `crates/tavo-daemon/src/onboard/diff_tests.rs` (`#[cfg(test)] #[path]` like `compile_tests.rs`)

**Interfaces:**
- Consumes: `tavo_hidpp::decode::{onboard_profile, macro_ops, crc_ok}`; `Compiled` / `SaveImage` (`onboard/compile.rs`); `macro_sectors(slot, count)`; `OnboardDiff`, `DiffRow` (Task 1).
- Produces:
  ```rust
  /// What the mouse holds for one slot: its profile sector and each macro sector read, by number
  /// (None: read failed).
  pub struct HeldSlot { pub profile: Option<Vec<u8>>, pub macros: BTreeMap<u16, Option<Vec<u8>>> }
  pub fn diff(held: &HeldSlot, compiled: &Compiled, slot: u8, sector_count: u8) -> OnboardDiff
  /// The macro sectors of `held.profile`'s buttons that lie inside `macro_sectors(slot, count)`
  /// (what the engine must read; Task 4).
  pub fn pointed_macro_sectors(profile: &[u8], slot: u8, sector_count: u8) -> Vec<u16>
  ```
  `read_at` and `unread_bytes_differ` are left at default; the engine sets them.

- [ ] **Step 1: Failing tests** (build both sides from `compile` fixtures as in `compile_tests.rs`, hex fixtures for held bytes):
  - `identical_slots_have_no_rows`: `rows == []`, `matching > 0`, `cannot_compare == None`.
  - `report_rate_and_stage_differ`: held 500 Hz / stage 3 = 1200, compiled 1000 Hz / 1600 give rows `Report rate: 1000 Hz | 500 Hz` and `DPI stage 3: 1600 | 1200` in that order.
  - `a_button_row_names_the_button`: G6 compiled `ctrl+v`, held unset gives setting `G6 button` (profile text from the binding, "Ctrl+V"; mouse "unset").
  - `macro_steps_are_compared`: same macro pointer, bodies differing in one `Delay`: one row `G9 macro` whose texts differ.
  - `a_pointer_outside_the_slots_macro_sectors_differs`: held G9 points at a sector not in `macro_sectors`: row with mouse text `macro outside this slot`; the sector is not read (not in `held.macros`).
  - `unreadable_or_bad_crc_cannot_compare`: `held.profile == None`, a bad-CRC profile sector, and a pointed macro sector that is `None` or bad-CRC each give `cannot_compare == Some(reason)` and `rows == []`.
  - `default_unset_values_never_differ`: compile slot 1 over its own base with nothing set; rows empty.
  - `not_stored_lists_not_onboard_problems`: a `NotOnboard` problem in `compiled.problems` appears in `not_stored` as its `why` text with the button name.
- [ ] **Step 2:** Run `mise exec -- cargo nextest run -p tavo-daemon onboard::diff`. Expected: FAIL.
- [ ] **Step 3: Implement** `diff`: decode both profile sectors with `onboard_profile`; compare field by field in the order named in Task 1, counting equal ones in `matching`; buttons are compared by binding, and for `Binding::Macro`/`StopMacro` whose sector is in `macro_sectors` the macro bodies (via `macro_ops`, stopping at `End`) are compared, with row text a short summary (step count and the first op kinds). Row texts: stages "N", rate "N Hz", bindings via a small `binding_text(&Binding) -> String` in `diff.rs` ("Left click", "Ctrl+V", "DPI shift", "unset", ...). Checks run first: any needed sector missing or failing `crc_ok` returns `cannot_compare`.
- [ ] **Step 4:** Run the same command. Expected: PASS.
- [ ] **Step 5:** Commit `feat(daemon): diff a held slot against a compiled image`.

### Task 4: The engine computes and serves it

**Files:**
- Modify: `crates/tavo-daemon/src/profiles/engine.rs` (`refresh_onboard` ~804, shared state ~68, `onboard_status` ~239), `crates/tavo-daemon/src/rpc.rs` (profile get ~277)
- Test: `engine_tests.rs` and `rpc.rs` tests, using the existing fake-device rigs

**Interfaces:**
- Consumes: `diff`, `pointed_macro_sectors`, `HeldSlot` (Task 3); `held()`.
- Produces: shared state field `diffs: BTreeMap<ProfileId, OnboardDiff>`; `pub fn onboard_diff(&self, id: &ProfileId) -> Option<OnboardDiff>` on the engine; `ProfileReply.onboard_diff` filled for a profile that has a slot.

- [ ] **Step 1: Failing tests.** `out_of_date_slot_has_rows` (engine rig where held slot 2 differs in DPI stage 2: `onboard_diff` has that row and the state is `OutOfDate`); `saved_slot_has_no_rows`; `unreadable_macro_sector_cannot_compare` (reads fail for the pointed sector); `out_of_date_with_no_rows_flags_unread_bytes` (held differs only in LED bytes 208..253 plus a recomputed CRC: `unread_bytes_differ == true`, `rows == []`); `profile_get_returns_the_diff` in `rpc.rs`; `no_mouse_no_diff` (`onboard_diff == None`).
- [ ] **Step 2:** Run `mise exec -- cargo nextest run -p tavo-daemon onboard_diff out_of_date saved_slot`. Expected: FAIL.
- [ ] **Step 3: Implement** in `refresh_onboard`: for each slot profile, besides the existing state loop, build `HeldSlot` (profile sector plus `pointed_macro_sectors` read through `held()`), call `diff`, set `unread_bytes_differ = (state == OutOfDate && rows.is_empty() && cannot_compare.is_none())` and `read_at` (now, Unix seconds), store in `shared.diffs` replaced wholesale like `onboard`. Where the existing code sets `Unknown`, store a `cannot_compare` diff with the reason ("the mouse didn't answer", "no slot", the `image()` error text). `rpc.rs` fills `onboard_diff: self.engine.onboard_diff(&id)`.
- [ ] **Step 4:** Run the same command, then `mise exec -- cargo nextest run -p tavo-daemon`. Expected: PASS.
- [ ] **Step 5:** Commit `feat(daemon): serve the on-board diff`.

### Task 5: Fake daemon

**Files:**
- Modify: `crates/tavo-gui/src/fake/daemon.rs` (`onboard()` ~319, profile reply builder), `crates/tavo-gui/src/fake/seed.rs` if a seeded out-of-date profile is needed
- Test: `fake/changes.rs` tests (existing `out_of_date` tests ~763-840)

**Interfaces:**
- Produces: the fake builds `ProfileReply.onboard_diff` for a profile with a slot: rows from the resolved DPI stages, report rate and buttons that differ between its `written` content and `content(id)`; `cannot_compare: None`; `not_stored` always lists `"Lighting isn't stored on the mouse"`.

- [ ] **Step 1: Failing test** `fake_diff_lists_what_changed_since_the_save`: after `daemon.save` then a DPI stage edit, the profile reply has one row `DPI stage N`; after another save, no rows.
- [ ] **Step 2:** Run `mise exec -- cargo nextest run -p tavo-gui fake_diff`. Expected: FAIL. **Step 3:** implement. **Step 4:** Expected: PASS.
- [ ] **Step 5:** Commit `feat(gui): fake daemon on-board diff`.

### Task 6: The widget

**Files:**
- Create: `crates/tavo-gui/src/widgets/onboard_diff.rs` (declare and export in `widgets/mod.rs`)
- Modify: `crates/tavo-gui/src/pages/profiles.rs` (`on_the_mouse`, ~930), `crates/tavo-gui/src/fake/screens.rs` (a dev screen id `25e-diff`)
- Test: `widgets/tests.rs` and `profiles.rs` tests

**Interfaces:**
- Consumes: `OnboardDiff` (Task 1).
- Produces: `pub struct OnboardDiffList` (`IntoElement`), `OnboardDiffList::new(diff: &OnboardDiff, now: SystemTime)`. Element ids: `diff-row` with index, `diff-note`, `diff-cannot`.

- [ ] **Step 1: Failing tests** (widget test with a window like `Tree` in `widgets/tests.rs`): rows show as three columns (setting, profile, on the mouse) `diff-row` 0..n; `rows == [] && !unread` shows "Matches the mouse"; `unread_bytes_differ` shows "Differs in bytes tavo doesn't read" and not "Matches"; `cannot_compare` shows `diff-cannot` with the reason and no rows; `not_stored` lines and the fixed line "Lighting and the G-Shift layer aren't stored on the mouse" appear in `diff-note`; "N more settings match" shows when `matching > 0`; "read 3 min ago" uses `read_at`. Page test: with the fake daemon's out-of-date profile selected, `diff-row` is shown inside "On the mouse"; a profile with no slot shows no list.
- [ ] **Step 2:** Run `mise exec -- cargo nextest run -p tavo-gui onboard_diff`. Expected: FAIL.
- [ ] **Step 3: Implement** the widget with theme palette and fonts as in `tag.rs`/`list.rs` (mono 12 for values, `muted_text` for the header); in `on_the_mouse` add it under the slot line when `detail.reply.onboard_diff` is some. Add the `25e-diff` dev screen.
- [ ] **Step 4:** Run `mise exec -- cargo nextest run -p tavo-gui` (includes the pages guard and the problems tab-stop test; update the stop count only if a new focusable control was added, which it shouldn't be). Expected: PASS.
- [ ] **Step 5:** Commit `feat(gui): on-board diff list in "On the mouse"`.

### Task 7: CLI

**Files:**
- Modify: `crates/tavo-cli/src/render.rs` (`render_resolved`, line ~409)
- Test: `render.rs` tests module

- [ ] **Step 1: Failing tests** `show_prints_the_diff_rows` (rows print one per line under the slot line as `  DPI stage 3: 1600 (profile) / 1200 (mouse)`), `show_says_cannot_compare`, `show_says_unread_bytes`; no diff prints nothing new.
- [ ] **Step 2:** Run `mise exec -- cargo nextest run -p tavo-cli show_`. Expected: FAIL. **Step 3:** implement. **Step 4:** Expected: PASS.
- [ ] **Step 5:** Commit `feat(cli): on-board diff in profile show`.

### Task 8: Final checks

- [ ] **Step 1:** `mise run lint`, `mise run test`, `mise run schema` (no diff expected). Fix only what this plan touched; report pre-existing warnings.
- [ ] **Step 2:** `graphify update .`
- [ ] **Step 3:** In `docs/followups.md` add: the diff doesn't cover lighting (LED bytes undecoded) and caches sectors until a save or reconnect.
- [ ] **Step 4:** Commit `docs: on-board diff followups`.
