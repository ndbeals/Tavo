# Project 3: Buttons and Macros Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Every button G1–G11 bindable to anything (native where the remap table allows, software otherwise), the four macro kinds plus text written by hand in the profile files, G-Shift, profile buttons, an on-board fallback per profile, "Save to mouse", and an admin daemon so typing reaches admin apps.

**Architecture:** `tavo-core` gets typed button actions, keys and macros, and the resolver gains G-Shift, macros and the left-click rule. `tavo-config` reads and writes them. `tavo-hidpp` gets the remap table, slot select, sector count, firmware encoders and one save API. The daemon keeps each mouse in host mode through the profile engine's existing write planner, feeds software bindings to a new button engine that types through a `Typer` (`SendInput` on Windows), compiles on-board profiles to flash images, and saves them on request. Autostart becomes an elevated scheduled task.

**Tech Stack:** Rust 2024, tokio, `windows` 0.62 (`Win32_UI_Input_KeyboardAndMouse`, `Win32_UI_Shell`), jsonrpsee, schemars, usage-rs 7, `toml_edit` through `tavo-config`.

**Spec:** `docs/superpowers/specs/2026-12-03-buttons-macros-design.md` (parents: `2026-12-03-architecture-design.md`, `2026-12-03-profiles-design.md`; protocol facts: `docs/protocol.md`).

## Global Constraints

- Everything in `CLAUDE.md` applies: only `tavo-daemon` links `tavo-hidpp` and `tavo-config`; the CLI links only `tavo-core` and `tavo-ipc`; `unsafe` only in modules with `#![allow(unsafe_code)]` and a `// SAFETY:` comment per block; CLI flags with `usage-rs` 7.
- **Never send anything to features `0x00C0`–`0x00C3` or `0x00D0`.** Flash is written only by `FlashWriter`, and in this project only by `tavo profile save` (Task 11) and the existing debug commands. No test writes flash or opens a real device; no test calls `SendInput` for real.
- Host mode whenever the daemon has the mouse; on shutdown spy stop then onboard mode (as now).
- File form exactly as the spec's "File format" block: a binding is `"off"` or a one-key table (`mouse`, `key`, `media`, `dpi`, `profile`, `macro`, `stop`, `tilt`, `gshift`); macros at the profile's top level with `kind = "once" | "while_held" | "toggle" | "sequence"`; steps `tap`, `down`, `up`, `wait`, `text`, `click`, `media`; `tap` holds 20 ms; `onboard = 2..=5`, not inherited, not allowed in `default`.
- Button names in files are `g1`…`g16`. Mouse buttons: `left`=1, `right`=2, `middle`=3, `back`=4, `forward`=5 (firmware mask bit n-1).
- Firmware encodings (from `docs/protocol.md`): binding `80 01 [mask BE]` mouse, `80 02 [mods] [usage]` key, `80 03 [usage BE]` consumer, `90 [code] 00 00` special (1 tilt left, 2 tilt right, 3 next DPI, 4 previous DPI, 5 cycle DPI, 6 default DPI, 7 DPI shift, `0B` G-Shift), `0S SS [off BE]` run macro, `1S SS [off BE]` stop macro, `FF FF FF FF` off. Macro opcodes `01` wait release, `02` repeat while held, `03` repeat until cancelled, `40 [ms BE]` delay, `41/42 [mask BE]` mouse down/up, `43/44 [mods] [usage]` key down/up, `45/46 [usage BE]` consumer down/up, `FF` end.
- Profile sector layout: byte 0 report interval ms, 1 default stage index, 2 shift stage index, 3..13 five stages u16 LE, 32..96 G1–G16 bindings, 96..160 G-Shift bindings, 160..208 name UTF-16LE, 208..253 LED (undecoded, copied), 253..255 CRC (`sector_with_crc`).
- Run one crate's tests at a time: `mise exec -- cargo nextest run -p <crate> <filter>`. `mise run lint`, `test`, `build` once, in Task 13. After IPC type changes: `mise run schema`. After code changes: `graphify update .`. Commit locally after each task; never push.

## Review Focus

1. **The daemon stops, or the mouse disappears, while a key is held down by a binding or a macro.** Expected: every held key and button is released (no stuck Shift or W). Tests: `stop_releases_everything` (Task 8), `removed_mouse_releases_held_keys` (Task 9).
2. **The mouse sleeps or power-cycles in host mode** (it forgets host mode, the remap table and spy). Expected: the next successful write re-sends mode, remap and spy. Test: `retry_resends_host_setup` (Task 9).
3. **A hand edit or profile switch while a toggle macro runs.** Expected: the macro stops and releases what it holds before the new bindings take effect. Test: `switching_bindings_releases_held_keys` (Task 8).
4. **G HUB starts while the daemon has the mouse in host mode.** Expected: the button engine stops all macros at once (the device is let go). Test: `ghub_running_stops_macros` (Task 9).
5. **A save fails part-way** (rate limit, mouse asleep, read-back mismatch). Expected: the directory is written last, so a failed save never enables a half-written slot, and the error names the backup files. Tests: `directory_written_last`, `failed_save_names_backups` (Task 6).

---

### Task 1: Keys and button actions in `tavo-core`

**Files:**
- Create: `crates/tavo-core/src/config/keys.rs`, `crates/tavo-core/src/config/buttons.rs`
- Modify: `crates/tavo-core/src/config/mod.rs` (modules and re-exports)
- Test: `crates/tavo-core/src/config/buttons_tests.rs`

**Interfaces:**
- Produces (all `Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema` unless noted):
  - `pub struct KeyCombo { pub mods: u8, pub key: u8 }`: `mods` HID modifier bits (1 Ctrl, 2 Shift, 4 Alt, 8 Win), `key` HID keyboard usage, 0 = modifiers only. Serialized as its text (`#[serde(try_from = "String", into = "String")]`, `#[schemars(with = "String")]`).
  - `pub struct Media(pub u16)` (consumer usage), serialized as its name the same way.
  - `pub enum MouseButton { Left, Right, Middle, Back, Forward }` with `fn number(self) -> u8` (1..=5) and `fn from_number(u8) -> Option<MouseButton>`.
  - `pub enum DpiAction { Shift, Next, Previous, Cycle, Default }`; `pub enum Tilt { Left, Right }`.
  - `pub enum ProfileAction { Cycle, Previous, Select(ProfileId) }`.
  - `pub enum ButtonAction { Off, Mouse(MouseButton), Key(KeyCombo), Media(Media), Dpi(DpiAction), Profile(ProfileAction), Macro(String), Stop(String), Tilt(Tilt), GShift }`, `#[serde(rename_all = "snake_case")]`.
  - `pub enum Step { Tap(KeyCombo), Down(KeyCombo), Up(KeyCombo), Wait(u16), Text(String), Click(MouseButton), Media(Media) }`, snake_case.
  - `pub enum MacroDef { Once { steps: Vec<Step> }, WhileHeld { steps: Vec<Step> }, Toggle { steps: Vec<Step> }, Sequence { press: Vec<Step>, hold: Vec<Step>, release: Vec<Step> } }`, `#[serde(tag = "kind", rename_all = "snake_case")]`.
  - `pub enum Route { Native, Software, NotOnboard }`, snake_case: how a button's binding runs (shown by `profile show`; lives here so `tavo-ipc` can carry it).
  - `pub fn button_number(name: &str) -> Option<u8>`: `"g1"`..`"g16"` → 1..=16.
  - `pub fn action_text(a: &ButtonAction) -> String`: the file form, e.g. `key = "ctrl+c"`, `"off"`.
  - In `keys.rs`: `pub fn parse_combo(text: &str) -> Result<KeyCombo, String>`, `pub fn combo_text(c: &KeyCombo) -> String`, `pub fn parse_media(text: &str) -> Result<Media, String>`, `pub fn media_name(m: Media) -> Option<&'static str>`, `pub fn scan_code(usage: u8) -> Option<(u16, bool)>` (set-1 scan code, extended flag), `pub fn modifier_usages(mods: u8) -> Vec<u8>` (`0xE0` Ctrl, `0xE1` Shift, `0xE2` Alt, `0xE3` Win, in that order), `pub fn media_vk(m: Media) -> Option<u16>`, `pub fn us_char(c: char) -> Option<(u8, u8)>` (mods, usage on a US layout).

- [ ] **Step 1: Write the failing tests** in `buttons_tests.rs`:
  - `combo_parsing`: `parse_combo("a") == Ok(KeyCombo { mods: 0, key: 0x04 })`; `"F16"` → key `0x6B`; `"ctrl+c"` → `{ mods: 1, key: 0x06 }`; `"Ctrl+Shift+Esc"` → `{ mods: 3, key: 0x29 }`; `"shift"` → `{ mods: 2, key: 0 }`; `"ctrl+"` and `"bogus"` are `Err` (the message for `"bogus"` names a close key when one exists).
  - `combo_text_round_trips`: for `"a"`, `"f16"`, `"ctrl+c"`, `"shift"`: `parse_combo(&combo_text(&parse_combo(t)?)) == parse_combo(t)`.
  - `media_names`: `parse_media("play_pause") == Ok(Media(0xCD))`; `next` `0xB5`, `previous` `0xB6`, `stop` `0xB7`, `mute` `0xE2`, `volume_up` `0xE9`, `volume_down` `0xEA`.
  - `button_names`: `button_number("g1") == Some(1)`, `"G11"` → `Some(11)`, `"g0"`, `"g17"`, `"left"` → `None`.
  - `action_json_shapes`: `serde_json::to_value(ButtonAction::Key(parse_combo("ctrl+c")?))` == `json!({"key":"ctrl+c"})`; `ButtonAction::Off` == `json!("off")`; `MacroDef::Once { steps: vec![Step::Wait(50)] }` == `json!({"kind":"once","steps":[{"wait":50}]})`.
  - `us_layout`: `us_char('a') == Some((0, 0x04))`, `us_char('A') == Some((2, 0x04))`, `us_char('!') == Some((2, 0x1E))`, `us_char('é') == None`.
- [ ] **Step 2: Run** `mise exec -- cargo nextest run -p tavo-core buttons`. Expected: FAIL (modules missing).
- [ ] **Step 3: Implement** `keys.rs` and `buttons.rs`. Key names are case-insensitive, joined with `+`: `a`–`z`, `0`–`9`, `f1`–`f24`, `enter`, `escape`/`esc`, `backspace`, `tab`, `space`, `minus`, `equal`, `left_bracket`, `right_bracket`, `backslash`, `semicolon`, `quote`, `grave`, `comma`, `period`, `slash`, `caps_lock`, `print_screen`, `scroll_lock`, `pause`, `insert`, `home`, `page_up`, `delete`, `end`, `page_down`, `right`, `left`, `down`, `up`, `num_lock`, `kp_0`–`kp_9`, `kp_divide`, `kp_multiply`, `kp_minus`, `kp_plus`, `kp_enter`, `kp_period`, `menu`; modifiers `ctrl`, `shift`, `alt`, `win`. One static table `(name, usage, scan, extended)`; scan codes from Microsoft's keyboard scan code specification, set 1. Media VKs: `VK_MEDIA_PLAY_PAUSE` 0xB3, next 0xB0, previous 0xB1, stop 0xB2, `VK_VOLUME_MUTE` 0xAD, up 0xAF, down 0xAE. Suggestions use `closest_name`'s approach (`strsim` is already a workspace dependency; add it to `tavo-core`).
- [ ] **Step 4: Run** the same command. Expected: PASS.
- [ ] **Step 5: Commit** `git commit -m "tavo-core: keys, button actions and macros"`.

---

### Task 2: Typed buttons, G-Shift and macros in profiles

**Files:**
- Modify: `crates/tavo-core/src/config/profile.rs`, `crates/tavo-core/src/config/resolve.rs`, `crates/tavo-config/src/types/profile.rs`, `crates/tavo-config/src/files/profile.rs`, `crates/tavo-cli/src/render.rs` (button lines), daemon tests that build `MouseSettings` or `Profile` literals
- Create: `crates/tavo-config/src/types/buttons.rs` (readers and writers for actions, steps and macros)
- Test: `crates/tavo-config/tests/fixtures/profile.toml` (extend), `crates/tavo-config/tests/roundtrip.rs`, `crates/tavo-config/src/files/profile_tests.rs`, `crates/tavo-core/src/config/resolve_tests.rs`

**Interfaces:**
- Consumes: Task 1 types.
- Produces:
  - `Profile` gains `pub onboard: Option<u8>` (`#[serde(default)]`) and `pub macros: BTreeMap<String, MacroDef>` (`#[serde(default)]`). `default_profile()` sets both empty.
  - `MouseSettings.buttons: BTreeMap<String, ButtonAction>` (was JSON) and new `pub gshift: BTreeMap<String, ButtonAction>`.
  - `ResolvedMouse.buttons: BTreeMap<String, Sourced<ButtonAction>>`, new `pub gshift: BTreeMap<String, Sourced<ButtonAction>>` (only what G-Shift sets; callers overlay it on `buttons`).
  - `Resolved` gains `pub macros: BTreeMap<String, Sourced<MacroDef>>` (merged per name over the chain, like buttons) and `pub onboard: Option<u8>` (the profile's own value, never inherited).

- [ ] **Step 1: Write the failing tests:**
  - `resolve_tests.rs` `buttons_gshift_and_macros_inherit_per_entry`: parent sets `g4 = Key(ctrl+c)`, `gshift.g4 = Key(ctrl+v)`, macro `spray`; child sets `g6 = Dpi(Shift)` and its own `spray` → resolved child has `g4` from parent, `g6` from child, `gshift.g4` from parent, `macros["spray"].from == child`; `onboard` of a child with `onboard = Some(3)` is `Some(3)` and of its own child is `None`.
  - `profile_tests.rs` `reads_the_spec_example`: the spec's whole "File format" TOML block (copy it into the test) reads without diagnostics into the expected `Profile` (spot-check `g4`, `g3 == Off`, `gshift.g4`, `combo`'s three parts, `onboard == Some(3)`).
  - `profile_tests.rs` `button_mistakes_are_located`: `g4 = { key = "ctrl+c", mouse = "left" }` → one error at `g4`'s line saying a button is one table with one key; `g4 = { keyy = "a" }` → error suggesting `key`; `g5 = { key = "bogus" }` → error at the value; `onboard = 1` → error "onboard must be 2–5 (slot 1 is default's)"; `kind = "sequence"` with `steps` → error naming `press`, `hold`, `release`.
  - `roundtrip.rs`: the extended fixture (add the spec example's `buttons`, `gshift`, `macros`, `onboard`) round-trips text-identically through read → `to_value` → patch.
- [ ] **Step 2: Run** `mise exec -- cargo nextest run -p tavo-core resolve` then `-p tavo-config`. Expected: FAIL (fields missing).
- [ ] **Step 3: Implement.** Core field changes and `merge` additions (macros merge for every chain, not under `lighting_only`). In `tavo-config`, replace `button_value_shape`/`json_from_node`/`json_to_value` with `types/buttons.rs`: `impl FileType for ButtonAction`, `Step`, `MacroDef` (shapes as `Shape::OneOf` of one-key tables and the `"off"` string; `MacroDef` as a table with `kind` choice and `steps` or `press`/`hold`/`release`). Profile file gets `onboard` (`Optional`, int `2..=5`) after `auto_switch` and `macros` (map by id, `Default` empty) after `mice`; `MouseSettings` gets `gshift` after `buttons`. Button keys must pass `button_number` (error otherwise). Update `BUTTONS_DOC` (drop "not applied yet") and render.rs's button lines to `action_text`.
- [ ] **Step 4: Run** both crates' tests, then `mise exec -- cargo check --workspace --tests`. Expected: PASS / clean.
- [ ] **Step 5: Commit** `git commit -m "Profiles: typed buttons, G-Shift and macros"`.

---

### Task 3: Button problems and the left-click rule

**Files:**
- Modify: `crates/tavo-core/src/config/resolve.rs`, `crates/tavo-daemon/src/profiles/problems.rs` (`describe` arms), `crates/tavo-daemon/src/profiles/engine.rs` (`problems()` adds `slot_problems`)
- Test: `crates/tavo-core/src/config/resolve_tests.rs`, `crates/tavo-daemon/src/profiles/problems.rs` tests

**Interfaces:**
- Produces new `ProfileProblem` variants: `MissingMacro { profile, mouse: String, button: String, gshift: bool, name: String }`, `GShiftInGShift { profile, mouse, button }`, `NoLeftClick { profile, mouse, gshift: bool }`, `DuplicateSlot { profile, slot: u8 }`, `OnboardOnDefault`, `ToggleWithoutStop { profile, name: String }`, `NotOnboard { profile, mouse: String, button: String, why: String }` (warning), `FirmwareMacroButton { mouse: String, button: String }` (warning). `is_warning` covers the two warnings plus the existing ones.
- `pub fn has_native_left(buttons: &BTreeMap<String, Sourced<ButtonAction>>) -> bool`: true when any of `g1`–`g5` is `Mouse(Left)` or `g1` is absent.
- `pub fn slot_problems(profiles: &BTreeMap<ProfileId, Profile>) -> Vec<ProfileProblem>`: `OnboardOnDefault` and `DuplicateSlot` (second by id order).
- `resolve` behaviour: per mouse, if the normal set or the normal set overlaid with `gshift` fails `has_native_left`, push `NoLeftClick { profile: <from of g1 in the failing set>, .. }` and take the buttons **and** gshift of the first suffix `chain[i..]` that passes; if none passes, both maps are empty. `MissingMacro` for each `Macro`/`Stop` naming a macro not in the resolved `macros`; `GShiftInGShift` for a `GShift` inside `gshift`.

- [ ] **Step 1: Write the failing tests** (`resolve_tests.rs`): `unset_g1_counts_as_left_click` (no buttons → no problem); `rebinding_g1_needs_another_left` (`g1 = Key(a)` alone → `NoLeftClick`, resolved buttons fall back to the parent's; with `g2 = Mouse(Left)` added → no problem); `left_click_on_g6_does_not_count`; `gshift_set_is_checked_too` (`gshift.g1 = Key(a)` → `NoLeftClick { gshift: true }`); `failing_default_uses_no_overrides`; `missing_macro_reported`; `gshift_inside_gshift_reported`; `slot_problems_find_duplicates_and_default`. In `problems.rs` tests: `button_problems_are_located` (`NoLeftClick` at `mice.<mouse>.buttons.g1` or `gshift.g1`; `MissingMacro` at the button; `DuplicateSlot`/`OnboardOnDefault` at `onboard`; `FirmwareMacroButton` in `default`'s file at `mice.<mouse>.buttons`; `ToggleWithoutStop` at `macros.<name>`).
- [ ] **Step 2: Run** `-p tavo-core resolve` and `-p tavo-daemon problems`. Expected: FAIL.
- [ ] **Step 3: Implement** in `resolve.rs` and `describe`; `ProfileEngine::problems` extends with `slot_problems(profiles)`.
- [ ] **Step 4: Run** the same. Expected: PASS.
- [ ] **Step 5: Commit** `git commit -m "Profiles: left-click rule and button problems"`.

---

### Task 4: HID++ calls and firmware encoders

**Files:**
- Create: `crates/tavo-hidpp/src/encode.rs`
- Modify: `crates/tavo-hidpp/src/device.rs`, `crates/tavo-hidpp/src/lib.rs` (`pub mod encode;`)
- Test: `encode.rs` tests, `device.rs` tests

**Interfaces:**
- Produces:
  - `Device::remap_table(&self) -> Result<Vec<u8>, HidppError>`: spy fn 3; returns the leading non-zero bytes of the **first** read (cached in a `OnceCell<usize>` length), `01 02 03 04 05` on the G502.
  - `Device::set_remap_table(&self, table: &[u8]) -> Result<(), HidppError>`: spy fn 4; refused when longer than 16.
  - `Device::set_current_profile(&self, slot: u8) -> Result<(), HidppError>`: `ONBOARD_PROFILES` fn 3 `[0, slot]`; refused unless `1..=5`.
  - `Device::sector_count(&self) -> Result<u8, HidppError>` (getProfilesDescr byte 6, read with `sector_size`'s cached call) and `sector_size` made `pub`.
  - `encode::binding_bytes(b: &Binding) -> [u8; 4]`: inverse of `decode::binding` (`Unknown { bytes }` → bytes).
  - `pub enum MacroOp { Key { down: bool, mods: u8, usage: u8 }, Mouse { down: bool, mask: u16 }, Consumer { down: bool, usage: u16 }, Delay(u16), WaitRelease, RepeatWhileHeld, RepeatUntilCancelled, End }` and `encode::macro_bytes(ops: &[MacroOp]) -> Vec<u8>`.

- [ ] **Step 1: Write the failing tests:** `binding_round_trip` (every binding in `fixtures::SECTOR1` at offsets 32..96 and 96..160: `binding_bytes(&decode::binding(b)) == b`); `proven_macro_bytes` (`Key down a, Delay 50, Key up a, Delay 50, RepeatWhileHeld, End` == `hex("43000440003244000440003202FF")`); `stop_binding_bytes` (`StopMacro { sector: 6, offset: 0 }` → `10 06 00 00`); `remap_table_reads_leading_buttons` and `set_remap_table_sends_fn4` (fake transport: reply `01 02 03 04 05 00…` → `vec![1,2,3,4,5]`; writes go to spy index fn 4); `slot_select_range` (`set_current_profile(0)` and `(6)` refused without sending).
- [ ] **Step 2: Run** `mise exec -- cargo nextest run -p tavo-hidpp encode remap slot`. Expected: FAIL.
- [ ] **Step 3: Implement** the four device methods and `encode.rs`.
- [ ] **Step 4: Run** `mise exec -- cargo nextest run -p tavo-hidpp`. Expected: PASS.
- [ ] **Step 5: Commit** `git commit -m "tavo-hidpp: remap table, slot select, encoders"`.

---

### Task 5: Compiling a profile to flash images

**Files:**
- Create: `crates/tavo-daemon/src/onboard/mod.rs`, `crates/tavo-daemon/src/onboard/compile.rs`, `crates/tavo-daemon/src/onboard/compile_tests.rs`
- Modify: `crates/tavo-daemon/src/main.rs` (`mod onboard;`)

**Interfaces:**
- Consumes: `Resolved` (Task 2/3), `encode` (Task 4), `keys::us_char` (Task 1).
- Produces:
  - `pub struct SaveImage { pub slot: u8, pub profile: Vec<u8>, pub macros: Vec<(u16, Vec<u8>)> }`: whole sectors, CRC included.
  - `pub struct Compiled { pub image: SaveImage, pub problems: Vec<ProfileProblem> }`.
  - `pub fn macro_sectors(slot: u8, sector_count: u8) -> Vec<u16>`: sectors `s` in `6..sector_count` with `(s - 6) % 5 == slot - 1` (saving one slot never touches another's).
  - `pub fn compile(resolved: &Resolved, mouse: &str, slot: u8, name: &str, base: &[u8], macro_sectors: &[u16]) -> Result<Compiled, String>`: `base` is slot 1's current sector (its length is the sector size); `Err` only when the macros don't fit.

Rules (spec "Save to mouse"): unset fields keep `base`'s bytes; stages beyond 5 are dropped with `NotOnboard`; shift → index of the first stage with that DPI, else `base`'s byte and `NotOnboard`; G-Shift area = normal set overlaid with `gshift`, unset → `base`'s 96..160 bytes; name truncated to 24 UTF-16 units, zero padded; macros packed in order of first use into `macro_sectors` (a macro never crosses a sector; each sector ends `FF` and gets a CRC); `Profile` actions and `sequence` macros → `FF FF FF FF` + `NotOnboard`; `toggle` with no `Stop` binding to it in the same set → `FF FF FF FF` + `ToggleWithoutStop`; text chars without `us_char` skipped + `NotOnboard`; step `tap` → key down, `Delay(20)`, key up (`click` and `media` alike); `once` ends `End`, `while_held` `RepeatWhileHeld, End`, `toggle` `RepeatUntilCancelled, End`.

- [ ] **Step 1: Write the failing tests:** `nothing_set_keeps_base` (empty `Resolved` over `SECTOR1`: bytes 0..160 and 208..253 equal `SECTOR1`'s; CRC valid); `fields_land_where_the_layout_says` (report rate 1000 → byte 0 = 1; stages 400/800/1600 → bytes 3..9 LE; default stage 2 → byte 1 = 1; shift 400 → byte 2 = 0; `g6 = Key(f16)` → bytes 52..56 = `80 02 00 6B`; `gshift.g4 = Key(ctrl+v)` → bytes 108..112 = `80 02 01 19`); `while_held_macro_matches_proven_bytes` (`spray` = tap a, wait 50, repeat; sector bytes start `43 00 04 40 00 14 44 00 04 40 00 32 02 FF` and the binding is `00 06 00 00` for slot 1); `toggle_needs_a_stop_button`; `stop_binding_points_at_the_macro` (`g5 = Stop("run")` → `1S SS [off]` of `run`); `profile_buttons_and_sequences_are_not_onboard`; `macro_sectors_by_slot` (`macro_sectors(1, 16) == [6, 11]`, `(5, 16) == [10, 15]`, `(3, 8) == []`); `macros_that_dont_fit_are_an_error`.
- [ ] **Step 2: Run** `mise exec -- cargo nextest run -p tavo-daemon compile`. Expected: FAIL.
- [ ] **Step 3: Implement** `compile.rs`.
- [ ] **Step 4: Run** the same. Expected: PASS.
- [ ] **Step 5: Commit** `git commit -m "tavod: compile profiles to on-board images"`.

---

### Task 6: `FlashWriter::save_slot`

**Files:**
- Modify: `crates/tavo-hidpp/src/flash.rs`
- Test: `flash.rs` tests (fake transport, `fixtures::directory`, `sector_reads`, `sector_write_acks`)

**Interfaces:**
- Produces `pub async fn save_slot(&mut self, dev: &Device, slot: u8, profile: &[u8], macros: &[(u16, Vec<u8>)], used: &[u8]) -> Result<Vec<PathBuf>, HidppError>`: returns the backup paths.

Behaviour: refuse (before any write) unless `slot` is `1..=5` with a directory entry; the directory's CRC is good; every buffer is `sector_size` long with a good CRC; every macro sector passes `check_sector`, is below `sector_count` and holds no directory profile; the rate budget has room for all sectors of this save (one check: last write ≥ 2 s ago and `writes + n ≤ 16` in the window). Then back up every sector it will write (`backup-sector<N>-<unix>.hex`), write and verify macros, then the profile sector, then — only if it changes — the directory: entry `slot` enabled, entries whose slot is not in `used` disabled, others unchanged. This is the only code that writes sector 0. It does not call `setCurrentProfile` (the daemon re-applies its slot). Errors after the first write name the backup paths, as `set_binding` does.

- [ ] **Step 1: Write the failing tests:** `save_writes_macros_profile_then_directory` (order of `memoryAddrWrite` sectors in `ctl.writes()`: macros, profile, 0); `directory_written_last` (read-back mismatch on the profile sector → no write to sector 0); `directory_untouched_when_unchanged` (slot 1 already enabled, `used = [1]` with 2–5 already disabled → no sector-0 write); `unused_slots_disabled`; `save_refuses_bad_input` (slot 6, wrong length, bad CRC, macro sector equal to a profile sector, sector ≥ count — none writes anything); `save_budget_checked_once` (13 sectors already in the window and a 4-sector save → refused before writing); `failed_save_names_backups`.
- [ ] **Step 2: Run** `mise exec -- cargo nextest run -p tavo-hidpp save`. Expected: FAIL.
- [ ] **Step 3: Implement** `save_slot` (reuse `backup`, `write_sector`, `verify`, `checked_directory`).
- [ ] **Step 4: Run** `-p tavo-hidpp`. Expected: PASS.
- [ ] **Step 5: Commit** `git commit -m "FlashWriter: save a whole on-board slot"`.

---

### Task 7: The `Typer` and `SendInput`

**Files:**
- Create: `crates/tavo-daemon/src/input/mod.rs`, `crates/tavo-daemon/src/input/sendinput_win.rs`
- Modify: `crates/tavo-daemon/Cargo.toml` (`windows` features `Win32_UI_Input_KeyboardAndMouse`), `main.rs` (`mod input;`)

**Interfaces:**
- Produces:
  - `#[derive(Debug, Clone, PartialEq)] pub enum Input { Key { usage: u8, down: bool }, Mouse { button: MouseButton, down: bool }, Media { media: Media, down: bool }, Text(String), HWheel(i32) }`
  - `pub trait Typer: Send + Sync + 'static { fn send(&self, input: Input); }` (never blocks the caller).
  - `pub struct NoTyper;` (logs at debug; used by non-default instances and non-Windows).
  - `#[cfg(test)] pub struct FakeTyper(pub std::sync::Mutex<Vec<Input>>)` with `fn take(&self) -> Vec<Input>`.
  - `pub enum Raw { Scan { code: u16, extended: bool, up: bool }, Unicode { unit: u16, up: bool }, Vk { vk: u16, up: bool }, Mouse { flags: u32, data: i32 } }` and `pub fn to_raw(input: &Input) -> Vec<Raw>` (pure).
  - `#[cfg(windows)] pub struct SendInputTyper` with `pub fn new() -> SendInputTyper`: one dedicated thread fed by a `std::sync::mpsc` channel calls `SendInput` per `Input` (the only `unsafe`, with `// SAFETY:`).

- [ ] **Step 1: Write the failing tests** (`input/mod.rs`): `key_uses_scan_codes` (`Key { usage: 0x04, down: true }` → `[Scan { code: 0x1E, extended: false, up: false }]`; right arrow → `extended: true`); `text_is_unicode_down_up` (`"é"` → `[Unicode{0xE9,false}, Unicode{0xE9,true}]`; a non-BMP char gives two units each); `mouse_buttons_and_wheel` (`Back` down → `MOUSEEVENTF_XDOWN` with `XBUTTON1`; `HWheel(120)` → `MOUSEEVENTF_HWHEEL` data 120); `media_uses_vk`.
- [ ] **Step 2: Run** `mise exec -- cargo nextest run -p tavo-daemon input`. Expected: FAIL.
- [ ] **Step 3: Implement** (flag constants as plain `u32` in `mod.rs` so the tests build everywhere).
- [ ] **Step 4: Run** the same. Expected: PASS.
- [ ] **Step 5: Commit** `git commit -m "tavod: Typer and SendInput"`.

---

### Task 8: The button engine and macro runner

**Files:**
- Create: `crates/tavo-daemon/src/buttons/mod.rs`, `buttons/engine.rs`, `buttons/macros.rs`, `buttons/engine_tests.rs`
- Modify: `main.rs` (`mod buttons;`), `crates/tavo-ipc/src/types.rs` (`Event::Macro`), `schema/`

**Interfaces:**
- Consumes: `Typer`, `Input` (Task 7); `ButtonAction`, `MacroDef`, `Step`, `ProfileAction`, `keys::modifier_usages` (Task 1).
- Produces:
  - `#[derive(Debug, Clone, PartialEq)] pub struct DpiStages { pub stages: Vec<u16>, pub default_index: usize, pub shift: Option<u16> }`
  - `#[derive(Debug, Clone, PartialEq)] pub struct Bindings { pub normal: BTreeMap<u8, ButtonAction>, pub gshift: BTreeMap<u8, ButtonAction>, pub macros: BTreeMap<String, MacroDef>, pub dpi: DpiStages }`: only buttons the daemon runs (keys are G numbers).
  - `pub trait DpiSink: Send + Sync + 'static { fn set_dpi(&self, id: &DeviceId, dpi: u16); }` (never blocks).
  - In `tavo-ipc/src/types.rs`: `Event::Macro { id: DeviceId, name: String, running: bool }` (topic `Buttons`), sent when a macro starts and stops (spec: for the tray and GUI later). Run `mise run schema`.
  - `pub struct ButtonEngine`: `pub fn start(typer: Arc<dyn Typer>, dpi: Arc<dyn DpiSink>, profile: mpsc::UnboundedSender<ProfileAction>, events: broadcast::Sender<Event>) -> ButtonEngine`; `pub fn set_bindings(&self, id: DeviceId, bindings: Option<Bindings>)` (`None`: the daemon doesn't run this mouse's buttons now); `pub fn buttons(&self, id: DeviceId, pressed: Vec<u8>)`; `pub fn release_all(&self)`; `pub async fn stop(&self)`. All but `stop` just send a command to the engine's task.

Behaviour (spec "Kinds", "Stopping releases everything", "DPI in host mode", "Tilt"): presses and releases come from diffing `pressed` sets; the action is chosen at press time from `gshift` overlaid on `normal` while any `GShift` button is held, and the release goes to the same action. `Key`: modifiers down then key; up in reverse. `Mouse`, `Media`: down/up. `Tilt`: `HWheel(-120)` left / `120` right at press, again every 50 ms while held. `Dpi`: `Shift` sets `shift` on press and the current stage on release; `Next`/`Previous` stop at the ends; `Cycle` wraps; `Default` goes to `default_index`; new bindings reset the stage to `default_index`. `Profile`: sent on the channel at press. Macros run on their own tasks: `once` ignores presses while running; `while_held` starts a new pass after each pass while held; `toggle` stops on the next press of the same button or a `Stop`; `sequence` runs `press`, loops `hold` while held, and on release cancels `hold` at once and runs `release`. `tap` = down, 20 ms, up. Every stop path (macro stop, G-Shift press or release, `set_bindings` for that mouse, `release_all`, `stop`) aborts running macros of that mouse and sends an up for every key and button a binding or macro holds down.

- [ ] **Step 1: Write the failing tests** (`#[tokio::test(start_paused = true)]`, `FakeTyper`, a recording `DpiSink`): `key_combo_press_release_order`; `once_ignores_presses_while_running`; `while_held_repeats_until_release`; `toggle_stops_on_second_press`; `toggle_stops_on_stop_button`; `sequence_press_hold_release`; `switching_bindings_releases_held_keys` (a `down = "w"` macro running, new bindings → `Key { 0x1A, down: false }` sent); `gshift_uses_alternate_and_stops_macros`; `dpi_shift_restores_stage`; `dpi_next_previous_cycle`; `tilt_repeats_while_held`; `profile_buttons_reach_the_channel`; `stop_releases_everything`; `macro_events_start_and_stop`.
- [ ] **Step 2: Run** `mise exec -- cargo nextest run -p tavo-daemon buttons`. Expected: FAIL.
- [ ] **Step 3: Implement** the engine as one tokio task owning per-mouse state; macro tasks share a per-mouse `Arc<Mutex<HeldSet>>` so the engine can release what an aborted task held.
- [ ] **Step 4: Run** the same. Expected: PASS.
- [ ] **Step 5: Commit** `git commit -m "tavod: button engine and macro runner"`.

---

### Task 9: Host mode, remap and on-board switching in the profile engine

**Files:**
- Create: `crates/tavo-daemon/src/profiles/routes.rs` (+ tests in `routes_tests.rs`)
- Modify: `profiles/apply.rs`, `profiles/apply_tests.rs`, `profiles/engine.rs`, `profiles/engine_tests.rs`, `profiles/mod.rs`, `devices.rs`, `rpc.rs`, `main.rs`, `crates/tavo-cli/src/render.rs` and `main.rs` (drop `HOST_MODE_WARNING`)

**Interfaces:**
- Consumes: Tasks 2–4, 7, 8.
- Produces:
  - `routes.rs`: `pub fn fallback_action(b: &Binding) -> (ButtonAction, bool)` (firmware binding of slot 1 → action; `true` when it was a firmware macro, which becomes `Off`; profile specials and unknowns → `Off`); `pub fn effective(resolved: &ResolvedMouse, slot1: Option<&OnboardProfile>) -> (BTreeMap<u8, ButtonAction>, BTreeMap<u8, ButtonAction>)` (normal and G-Shift sets with unset buttons filled from slot 1); `pub fn remap(normal: &BTreeMap<u8, ButtonAction>, len: usize) -> Vec<u8>` (entry for G(i+1) = mouse button number when `Mouse(b)`, else 0); `pub fn host_bindings(normal, gshift, macros, dpi: DpiStages, remap_len: usize) -> Bindings` (drops buttons the remap makes native); `pub fn route(g: u8, action: &ButtonAction, remap_len: usize) -> Route`.
  - `apply.rs`: `Write` gains `Mode(Mode)`, `Slot(u8)`, `Remap(Vec<u8>)`, `Spy(bool)`, `ReportRate(u16)`; `Applied` gains `mode`, `remap`, `spy`, `report_rate` (`Option`s); new `pub struct Target { pub onboard_slot: Option<u8>, pub dpi: Option<u16>, pub report_rate: Option<u16>, pub remap: Option<Vec<u8>>, pub lighting: Vec<(u8, Lighting)> }`; `plan_writes(target: &Target, slot_moved: bool, applied: &Applied) -> Vec<Write>` in this order — on-board target: `Spy(false)`, `Slot(s)`, `Mode(Onboard)`, lighting; host target: `Slot(1)` only if `slot_moved`, `Mode(Host)`, `Remap`, `Spy(true)`, `ReportRate`, `Dpi`, lighting; each left out when `applied` already has it.
  - `ManagedDevice` gains `pub slot_moved: AtomicBool`: set by a `Slot(s)` write (`s != 1`), cleared by `Slot(1)`.
  - `ProfileEngine::start` gains `buttons: Arc<ButtonEngine>`; the engine reads slot 1 (directory entry 0's sector) on mouse add instead of the enabled profile, calls `set_bindings(id, Some(..))` after a host apply, `set_bindings(id, None)` for an on-board profile, removal or `GhubRunning { running: true }`, and `buttons.stop()` in `stop()`. `FirmwareMacroButton` warnings come from `problems()` using the stored slot-1 profiles.
  - A `DpiSink` impl in `engine.rs`: per mouse a latest-wins `watch` and a task calling `Device::set_dpi`.
  - `main.rs`: start `ButtonEngine` (typer: `SendInputTyper::new()` for the default instance with HID, else `NoTyper`), a task forwarding `Event::Buttons` to `buttons.buttons(..)` (`release_all` on `Lagged`), a task forwarding `ProfileAction`s to `engine.profile_action` (Task 10; until then log them).
  - `devices.rs`: `probe` no longer resets host mode (the engine takes it); `shutdown` calls `set_current_profile(1)` first when `slot_moved`.
  - `rpc.rs`: `device_spy` returns `Ok(())` without touching the mouse (doc: button reporting is always on while the daemon has the mouse); remove `spy_owner`, `stop_spy`, `stop_spy_when_closed`.

- [ ] **Step 1: Write the failing tests:** `routes_tests.rs` — `remap_keeps_mouse_bindings_native` (`g1 Mouse(Left), g2 Mouse(Right), g4 Key(a)`, len 5 → `[1, 2, 0, 0, 0]`; `g1 Mouse(Right), g2 Mouse(Left)` → `[2, 1, …]`); `unset_buttons_fall_back_to_slot_1` (from `SECTOR1`: `g6` → `Key(f16)`, `g7` → `Dpi(Cycle)`, `g9` (macro) → `Off` with the flag set); `host_bindings_skip_native_buttons`. `apply_tests.rs` — `host_target_order`, `onboard_target_order`, `leaving_onboard_writes_slot_1`, `nothing_when_unchanged`. `engine_tests.rs` — `connect_takes_host_mode_in_order` (fake writes: `setOnboardMode(2)`, spy fn 3, fn 4 with `01 02 03 04 05`, spy fn 3, fn 1); `onboard_profile_switches_slot_and_mode`; `retry_resends_host_setup`; `removed_mouse_releases_held_keys` and `ghub_running_stops_macros` (button engine with `FakeTyper` sees the release); `software_bindings_reach_the_button_engine`. `devices.rs` — replace `host_mode_reset_on_open` with `shutdown_restores_slot_1_only_when_moved`. `rpc.rs` — replace `spy_stops_when_client_disconnects` with `spy_is_always_on`.
- [ ] **Step 2: Run** `mise exec -- cargo nextest run -p tavo-daemon`. Expected: the new tests FAIL.
- [ ] **Step 3: Implement** the changes above.
- [ ] **Step 4: Run** `-p tavo-daemon` then `-p tavo-cli`. Expected: PASS.
- [ ] **Step 5: Commit** `git commit -m "tavod: host mode, remap table and on-board switching"`.

---

### Task 10: Profile buttons

**Files:**
- Modify: `crates/tavo-daemon/src/profiles/choose.rs`, `choose_tests.rs`, `engine.rs`, `engine_tests.rs`, `main.rs`

**Interfaces:**
- Produces: `pub fn linked(profiles: &BTreeMap<ProfileId, Profile>, path: &str) -> Vec<ProfileId>` (every `auto_switch` profile with any link matching `path`, id order); `ProfileEngine::profile_action(&self, a: ProfileAction)`: `Select(id)` → `pick(id)` (unknown id: warn, nothing else); `Previous` → `pick` of the profile active before the current one (kept in `Shared.previous`, updated whenever the active id changes); `Cycle` → the next after the active one in `linked(focus)` followed by `default`, wrapping. A pin still wins (`Switcher::choose` order is unchanged).

- [ ] **Step 1: Write the failing tests:** `choose_tests.rs` `linked_lists_every_match`; `engine_tests.rs` `cycle_walks_linked_then_default`, `previous_goes_back`, `select_unknown_is_ignored`, `pin_beats_profile_buttons`.
- [ ] **Step 2: Run** `-p tavo-daemon choose engine`. Expected: FAIL.
- [ ] **Step 3: Implement**, and wire the `ProfileAction` task in `main.rs` to `engine.profile_action`.
- [ ] **Step 4: Run** the same. Expected: PASS.
- [ ] **Step 5: Commit** `git commit -m "tavod: profile cycle, previous and select buttons"`.

---

### Task 11: Save to mouse, on-board status and routes over IPC and CLI

**Files:**
- Create: `crates/tavo-daemon/src/onboard/save.rs`
- Modify: `crates/tavo-ipc/src/types.rs`, `api.rs`, `crates/tavo-daemon/src/rpc.rs`, `profiles/engine.rs`, `crates/tavo-cli/src/cli.rs`, `main.rs`, `render.rs`, `schema/` (regenerated)

**Interfaces:**
- Produces:
  - IPC: `PROTOCOL_VERSION = "0.2.0"`; `pub enum OnboardState { Saved, OutOfDate, Unknown }`; `pub struct OnboardStatus { pub slot: u8, pub state: OnboardState }`; `ProfileSummary.onboard: Option<OnboardStatus>` (`default` is slot 1); `pub struct ProfileReply { pub resolved: Resolved, pub routes: BTreeMap<String, BTreeMap<String, Route>>, pub onboard: Option<OnboardStatus> }` (routes by mouse key then button name); `pub struct SaveReply { pub sectors: Vec<u16>, pub backups: Vec<String>, pub warnings: Vec<String> }`; `DaemonInfo.elevated: bool` (filled in Task 12; `false` until then).
  - API: `profile.get` returns `ProfileReply`; new `#[method(name = "profile.save")] async fn profile_save(&self, id: ProfileId) -> RpcResult<SaveReply>`.
  - Daemon: `save.rs` `pub async fn save(devices: &DeviceManager, engine: &ProfileEngine, id: &ProfileId) -> RpcResult<SaveReply>`: refused for a profile that is neither `default` nor has `onboard`, when no connected mouse has onboard profiles, or when compile fails; reads slot 1 as base, `sector_size`/`sector_count`, compiles (Task 5), calls `save_slot` with `used = {1} ∪ every profile's onboard slot` under the device's `flash` mutex, then has the engine reset that mouse's `Applied` and refresh status. `ProfileEngine::onboard_status(&self) -> BTreeMap<ProfileId, OnboardState>`: worked out at mouse add, config change and after a save by compiling each slot's profile and comparing with the slot's sectors read from the mouse. `ProfileEngine::problems` adds the compile problems of `default` and every on-board profile. shortcut: status and save use the first connected mouse with onboard profiles; key by device if anyone has two.
  - CLI: `ProfileCommand::Save(IdArg)` — "Save a profile to the mouse's on-board memory (writes flash)"; prints sectors written, backups and warnings. `profile list` adds `[slot N]` or `[slot N, out of date]`; `profile show` adds per button `(native)`, `(software)` or `(not on-board)` and drops `(not applied yet)` for stages, shift, report rate and buttons.

- [ ] **Step 1: Write the failing tests:** `types.rs` `reply_json_shapes` (`OnboardState::OutOfDate` → `"out_of_date"`); `rpc.rs` `save_refuses_a_host_profile`, `save_without_a_mouse_is_refused`, `profile_get_has_routes`; daemon `onboard_status_compares_with_the_mouse` (fake mouse whose slot 1 equals the compiled image → `Saved`; after a hand edit → `OutOfDate`); `save_writes_through_save_slot` (fake transport sees macro, profile, then directory writes; reply lists them); CLI `parses_profile_save` and render tests for the new markers.
- [ ] **Step 2: Run** `-p tavo-ipc`, `-p tavo-daemon rpc onboard`, `-p tavo-cli`. Expected: FAIL.
- [ ] **Step 3: Implement**, then `mise run schema`.
- [ ] **Step 4: Run** the same three. Expected: PASS.
- [ ] **Step 5: Commit** `git commit -m "Save to mouse, on-board status and button routes"`.

---

### Task 12: Admin daemon through a scheduled task

**Files:**
- Modify: `crates/tavo-ipc/src/autostart.rs`, `crates/tavo-ipc/src/win32.rs`, `crates/tavo-ipc/src/lifecycle.rs`, `crates/tavo-ipc/Cargo.toml` (`windows` feature `Win32_UI_Shell` if `win32.rs` uses it), `crates/tavo-daemon/src/rpc.rs` (`elevated`), `crates/tavo-cli/src/cli.rs`, `main.rs`, `render.rs`

**Interfaces:**
- Produces:
  - `pub const TASK_NAME: &str = "tavo"`; `pub fn create_task_args(exe: &Path) -> Vec<String>` = `["/create", "/tn", "tavo", "/tr", <command_for(exe)>, "/sc", "onlogon", "/rl", "highest", "/it", "/f"]`; `pub fn set_autostart(enabled: bool, exe: &Path) -> io::Result<()>`: runs `schtasks` elevated (`/create …` or `/delete /tn tavo /f`) and removes the old Run-key value either way; `pub fn autostart_task_exists() -> bool` (`schtasks /query /tn tavo` exits 0; not elevated). `autostart_command` and its Run-key reading go.
  - `win32::run_elevated(program: &str, args: &[String]) -> io::Result<i32>` (`ShellExecuteExW` with verb `runas`, waits, returns the exit code; UAC declined → `PermissionDenied`) and `win32::is_elevated() -> bool` (token elevation).
  - `connect_or_start`: for the default instance, when `autostart_task_exists()`, starts the daemon with `schtasks /run /tn tavo` instead of spawning it (no child to watch; same connect loop and timeout).
  - `DaemonInfo.elevated` = `is_elevated()`; the daemon logs a warning at start when not elevated.
  - No `daemon stop --force` exists in the CLI, so the spec's note about it needs no code; `tavo daemon stop` already asks the daemon over IPC.
  - CLI: `DaemonCommand::Autostart(AutostartArgs { pub state: String })` (`on`/`off`; prints that Windows asks for permission once); `daemon status` shows `admin: yes|no` and, when no, "typing won't reach apps running as admin; run `tavo daemon autostart on`".

- [ ] **Step 1: Write the failing tests:** `create_task_args_shape` (exact vector for `C:\x\tavod.exe`, with `/tr` = `"C:\x\tavod.exe" --instance default`); `autostart_refuses_a_relative_or_missing_exe` (kept, now before any `schtasks` call); CLI `parses_daemon_autostart`; render test for `admin: no` and its hint. No test runs `schtasks` or shows UAC.
- [ ] **Step 2: Run** `-p tavo-ipc autostart`, `-p tavo-cli`. Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** the same, then `mise run schema` (DaemonInfo changed). Expected: PASS.
- [ ] **Step 5: Commit** `git commit -m "Admin daemon through a scheduled task"`.

---

### Task 13: Docs, full checks, then hardware checks with the user

**Files:**
- Modify: `CLAUDE.md` (crate table roles: daemon "device manager, G HUB guard, profile engine, button engine, RPC server"; "Running it safely": the daemon keeps the mouse in host mode and may run as admin through the `tavo` scheduled task; `tavo daemon stop` still restores onboard mode), `docs/protocol.md` ("Macros in host mode": tavod now runs them; add a "Results" line per hardware check)

- [ ] **Step 1:** `mise run fmt`, then `mise run lint`. Expected: no warnings.
- [ ] **Step 2:** `mise run test`. Expected: all pass.
- [ ] **Step 3:** `mise run build`, then `graphify update .`.
- [ ] **Step 4: Commit** `git commit -m "Docs for project 3"`.
- [ ] **Step 5 (main session only, not a subagent): hardware checks H1–H4** from the spec, each only after the user's OK, G HUB closed, one at a time. H1 (remap table, RAM) through a temporary probe subcommand or the debug RPC; H2 (admin daemon + normal CLI; `SendInput` into an admin window; if the CLI gets access denied on the pipe, append `S:(ML;;NW;;;ME)` to `pipe_sddl` in `crates/tavo-ipc/src/transport/listener.rs` and update its test); H3 (tilt as G10/G11); H4 (first real `tavo profile save default` — the only flash write). Record each result in `docs/protocol.md`. If H1 shows G1–G5 can't leave the table, add the spec's fallback (non-mouse bindings on G1–G5 only work on-board, with a config warning) as a follow-up task before calling the project done.
