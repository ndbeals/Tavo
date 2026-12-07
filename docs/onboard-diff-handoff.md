# On-board diff: what's built, what's open (handoff, 2026-12-07)

Written at the end of the session that built it, for whoever picks it up. The design is in
`docs/superpowers/specs/2026-12-07-onboard-diff-design.md`, the plan in
`docs/superpowers/plans/2026-12-07-onboard-diff.md`. Both are still untracked.

## What exists

Per slot profile, the daemon works out which stored settings differ between what the mouse's slot
holds and what "Save to mouse" would write. The window and the CLI only draw it. Reads only; nothing
here writes flash.

| piece | where |
|---|---|
| `DiffRow`, `OnboardDiff`, `ProfileReply.onboard_diff` | `tavo-core/src/onboard.rs`, `tavo-ipc/src/types.rs`, `schema/` |
| macro decoder `macro_ops`, `MacroOp::{Jump, UnknownWide, Unknown}` | `tavo-hidpp/src/decode.rs`, `encode.rs` |
| the diff itself (`diff`, `pointed_macro_sectors`, `HeldSlot`) | `tavo-daemon/src/onboard/diff.rs` (+ `diff_tests.rs`) |
| cached per slot, announced on change, `onboard_view` | `tavo-daemon/src/profiles/engine.rs` (`refresh_onboard`, `held_slot`), `rpc.rs` |
| list widget | `tavo-gui/src/widgets/onboard_diff.rs`, used in `pages/profiles.rs` (`on_the_mouse`) |
| Save to mouse dialog | `tavo-gui/src/dialogs/save_to_mouse.rs` |
| fake daemon + dev screen `25e-diff` | `tavo-gui/src/fake/` |
| CLI | `tavo-cli/src/render.rs` (`render_diff`, in `profile show`) |

Commits (mine, on `main`, base `1470bed`): `16bae81` `7b4b82b` `5d6ebf5` `20725f3` `fad57d5` `7062288`
`ad53006` `ce76308` (the 8 plan tasks), `a09614b` `14306e9` (final-review fixes), `c57b643` (G-Shift layer and
review minors), `7a26735` (Save dialog). Nothing was pushed.

## Read this before reviewing or merging

- **The early commits contain other work.** Tasks 1-8 committed whole files, so the user's
  uncommitted work in the same files (standalone profiles, notice wording, resizable tree,
  `factory_defaults`, ...) is inside them. `c57b643` and later contain only the feature's hunks
  (staged with `git apply --cached` on filtered hunks). A review of `1470bed..HEAD` will show
  unrelated changes; the feature-owned files are the table above.
- **HEAD may not build on its own.** `widgets/mod.rs` declares `mod split` and `mod context_menu`,
  whose files were untracked when committed. Check before tagging or bisecting.
- **Untracked, not committed:** the spec (with its new "Correction" section: a slot *does* hold a
  G-Shift layer), the plan, and `.superpowers/sdd/2026-12-07-onboard-diff/` (ledger, review package).
  The ledger's rulings are copied below; delete the workspace once you've read them. Don't `git add` it.
- **Still uncommitted and not mine:** `factory_defaults` lines in `render.rs`, `rpc.rs`,
  `fake/daemon.rs` and the schema files. Another session was adding them.
- Source files here are LF in the working copy; git warns about CRLF on commit. A format hook also
  rewrites files after edits, so `git diff` can show formatting-only hunks.

## Not verified

- **The real mouse.** Everything is checked against hex fixtures and the scripted fake device. To
  check by hand (needs the user's OK, G HUB closed, reads only): open the Profiles page on a slot
  2-5 profile with a known difference and compare. Do not run the probe or hardware tests for it.
- **A slot 2-5 where only LED bytes differ.** For `default` the base is the slot itself, so the engine
  tests only reach "Differs in bytes tavo doesn't read" through a renamed profile (name bytes).
- **Looks.** Widget tests check element ids and wording, not layout or colours. The `25e-diff` screen
  and the changed `26-save` dialog have not been seen by the user (`docs/gui-screens.md`).
- **Lint and the full suite** were last run before the Save-dialog commit (843 tests, only the
  existing `type_complexity` warning on `DeviceDpi.mice` in `engine.rs`). After it only the GUI
  suite ran (315 passed).
- **One test-run hang, never explained.** `mise run test` once sat ~10 minutes on a leaked dev
  instance `tavod.exe --instance t-...` (nextest: "1 leaky") while a `cargo build` was running
  elsewhere. A rerun was clean. If it recurs, look at `crates/tavo-daemon/tests/lifecycle.rs`.

## Behaviour worth knowing

- `OutOfDate` is still the byte-for-byte test. The rows are the readable view of it. `OutOfDate` with no
  rows means only bytes the diff doesn't read differ (LED bytes, name, padding, a macro moved with the
  same steps): the widget says so and never says "matches".
- A false "matches" is the worst outcome. Any unread sector, bad CRC, short sector, or a byte test
  that couldn't finish gives "Can't compare: <reason>" and no rows.
- Compared: report rate (by its stored byte: 0 and 1 both read 1000 Hz, the row says "stored as 0"),
  five DPI stages, default and shift stage, G1-G16 in both the normal and G-Shift layer, and the
  steps of the macros those buttons point at. 40 settings in all (`SETTINGS` in `diff.rs`).
- A button of `FF FF FF FF` reads "Off" on both sides. A macro pointer outside `macro_sectors(slot, n)`
  is a difference ("macro outside this slot") and isn't followed. Opcodes `60`, `02`, `03` are steps,
  not followed. A macro moved to another offset with identical steps is not a difference.
- The engine sends `ConfigChanged` when state or diffs change (windows fetch on it). Without it the
  window kept an old diff, including a green "Matches the mouse" after an edit.
- `read_at` is the oldest read among the sectors used, so "read 3 min ago" shows staleness.
- Sectors stay cached until a save or reconnect. A change G HUB makes behind the daemon's back shows
  only after one of those.
- The Save dialog shows the diff only for the profile's current slot (and for `default`). With a
  different slot picked, or no slot yet, it shows the old list of the profile's own settings plus a
  note, because the diff of another slot isn't known. The diff in the dialog is the cached one, not
  re-read when the dialog opens.

## Open / possible follow-up

- Re-read the slot when the Save dialog opens, so its diff isn't stale. Needs a daemon call that
  drops the cache for one slot (reads only).
- Diff the slot a save is *about to move to* (it needs the daemon to diff for a slot, not only the
  profile's own).
- The jump opcode `60` is read as 3 bytes; nothing in the repo confirms its length. It only affects
  the text of a macro step on the mouse side.
- When one macro sector is unreadable the whole list says "can't compare" (the spec asked for that);
  rows from the readable part are hidden.
- The fake's `not_stored` stays empty and its diff compares resolved settings, not bytes, so it can
  disagree with the real daemon in corner cases. `25a-outofdate` relies on that ("out of date with no
  row").
- A fresh whole-branch review after the G-Shift and dialog changes: the first review (`1470bed..ce76308`)
  predates them.
- Plan Task 5 said the fake lists "Lighting isn't stored" in `not_stored`; it doesn't, because the widget
  adds that line itself.

## Rulings made during the build (from the ledger)

- No worktree: worked in the user's tree, as told.
- Tasks 1-4 committed whole files (see above). From `c57b643` on, only own hunks.
- Task 4: the "OutOfDate with no rows" test uses a renamed default profile, not LED bytes.
- Task 4: state Unknown forces the diff to "can't compare" with rows cleared.
- Task 4: `Mouse.sectors` stores `(bytes, unix read time)`.
- Task 5: the fake's `not_stored` stays empty.
- Task 6: widget wording lives in pure functions (`summary`, `matching_line`, `read_line`, `notes`) that are
  tested directly; ids are tested for presence. Added the `25e-diff` row to `docs/gui-screens.md`
  (a guard test requires every screen id there), marked not seen by the user.
- Task 7: the CLI also prints `not stored:` lines and "N more settings match".
- Final review: fixed the stale-diff race (event) and the false "G-Shift isn't stored" note; then, at
  the user's request, added the G-Shift layer and fixed the minors. The earlier ruling to leave
  G-Shift out was reversed.
