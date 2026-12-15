# Follow-ups

Open items that exist nowhere else: not in a spec, a plan or a code comment. Remove an item when it's done.

## Project 5: tray (built 2026-12-04, merged to main at `68d8143`)

Design: `superpowers/specs/2026-12-04-tray-design.md`. Plan: `superpowers/plans/2026-12-04-tray.md`. It was built before
projects 3 and 4 **(user, option A)**.

### When project 3 lands (daemon runs as admin)

Project 3's plan doesn't mention any of this: the project 3 worktrees work from their own copy of it.

**Merging main into a project 3 branch** (merge, don't rebase). Expect conflicts in
`crates/tavo-ipc/src/lifecycle.rs`, where the tray changed:

- the creation flags moved into `pub fn spawn_detached(cmd: &mut Command)`, which `spawn_daemon` now calls. Project
  3's `connect_or_start` change (`schtasks /run` when the task exists) must keep using it on the non-task path;
- `find_exe`, `TRAY_EXE_ENV` and `GUI_EXE_ENV` are new;
- `stop_daemon` waits up to 3 s for the tray's lock and can return `StopOutcome::StoppedTrayOpen`. If project 3
  changes `force_stop` (`schtasks /end`), it still doesn't need to wait for the tray: the tray closes by itself
  when the daemon's pipe closes.

Also new: `Paths.tray_lock_file` / `tray_pid_file` (`instance.rs`) and `lock::acquire_tray` / `probe_tray`.

The tray connects with `tavo_ipc::connect` and calls only `daemon.shutdown`, so it's the simplest client for
testing that a normal-user process can reach the admin daemon's pipe.

### Checks by hand, not done yet

With G HUB closed, and only with the user's OK to run the default instance (it opens the mouse):

- [ ] At sign-in with Start with Windows on, the icon appears.
- [x] Task Manager → Details → Elevated column: `tavod.exe` yes, `tavo-tray.exe` and the window it opens no (needs
      project 3). Done 2026-12-04 (H2), shown indirectly: a non-admin query can't read `tavod.exe`'s command line but can read `tavo-tray.exe`'s.
- [ ] At sign-in, the elevated scheduled-task daemon's tray start (`explorer.exe <path to tavo-tray.exe>`, retried
      12 times) doesn't start a second Explorer shell while none is up yet. If it can, wait for the shell
      (`Shell_TrayWnd`, or `explorer.exe` in the session) before each try. Check before the elevated tray start
      ships to main.
- [x] A normal-user `tavo-tray` and `tavo` CLI can connect to the admin daemon's pipe (the pipe's integrity label). Done 2026-12-04 (H2): `daemon status` from a normal prompt showed `admin: yes`, and the tray stopped the admin daemon.
- [ ] Left-click opens the window; a second left-click brings it to the front (needs project 4).
- [x] Quit tavo removes the icon, and the mouse is back on its onboard profile. Done 2026-12-04: quitting from the tray menu stopped the daemon, the tray exited, and tilt worked again in onboard mode.
- [ ] `tavo daemon stop` removes the icon; so does killing `tavod.exe` in Task Manager.
- [ ] Restarting Explorer brings the icon back (`tray-icon` 0.28 handles `TaskbarCreated`; not tried).
- [ ] Right-click → Quit tavo while the menu is open closes cleanly (not tried).

Safe to try now, no mouse: `mise run build`, then `TAVO_INSTANCE=dev mise run run:daemon -- --tray`.

### Deferred minor findings (final review)

- `stop_daemon` (`crates/tavo-ipc/src/lifecycle.rs`) returns an error if probing the tray lock fails after the daemon
  has already stopped; `tavo daemon stop` would print an error for a stop that worked. Fix: treat a probe error as
  `StoppedTrayOpen`.
- Open tavo isn't shown as the menu's default (bold) item, as the design says; `muda` may not support that. Fix the
  code or the design's wording.
- `quit_is_bounded` (`crates/tavo-tray/src/session.rs`) checks only an upper bound; add
  `assert!(start.elapsed() >= STOP_TIMEOUT)`.
- Three near-identical lock-polling loops: `wait_lock_free` (daemon `tray.rs`), `wait_tray_free` (`lifecycle.rs`),
  `wait_tray` (`crates/tavo-tray/tests/with_daemon.rs`).
- `crates/tavo-tray/tests/with_daemon.rs` run against an old `tavod.exe` (built before `--tray`) fails after 10 s
  with "the daemon didn't start the tray". Run `mise run build` first.

### Decisions made during the build (not in the design)

- The tray's message loop (`crates/tavo-tray/src/msg_loop.rs`) also creates the thread's message queue up front
  (`PeekMessageW`), so a "daemon gone" signal sent before the loop starts isn't lost. That's one more `unsafe` block.
- `tavo-tray` depends only on `tavo-ipc` (it uses nothing from `tavo-core`).
- These stand as built (the final review set them aside): an Explorer-started tray ignores `TAVO_INSTANCE`;
  `daemon stop --force` doesn't wait for the tray; a daemon stopped within about 5 s of starting can leave the tray
  in its connect retry for up to 5 s (`daemon stop` then says the tray hasn't closed); the tray doesn't check the
  daemon's protocol version.

## Project 3: buttons and macros (built 2026-12-04, merged to main 2026-12-05)

Design: `superpowers/specs/2026-12-03-buttons-macros-design.md`. Plan: `superpowers/plans/2026-12-03-buttons-macros.md`.
Built on branch `worktree-project-3-buttons` and merged to main ("Merge project 3: buttons and macros"). Hardware checks
H1–H7 all passed on 2026-12-04/05 (results in `protocol.md`). They found and fixed four bugs: the factory remap table,
the slot-1 retry after a reconnect, modifier keys never being sent, and the slot select order. 422 tests pass.

### Open checklist

- [x] H1–H5 (2026-12-04/05).
- [ ] The second-shell check and the pipe check under "Checks by hand" in the project 5 section above. The elevated
      tray start (`8fccd87`) must not reach main until the second-shell check passes.
- [x] Hand checks H6–H7 below.
- [x] Merged to main 2026-12-05; `graphify update .` run and the planning folder deleted. The project 3 worktree (`.claude/worktrees/project-3-buttons`) is kept for now; remove it with `git worktree remove` when done.
- [x] Task 12 side branch and its scratchpad worktree removed.
- [ ] Does slot select persist? With the daemon stopped, select slot 2 (probe), switch the mouse off and on, see
      whether it comes back on slot 2, then select slot 1 again. If it persists, slot select is a non-volatile write:
      keep it rare (it already is).
- [ ] First real on-board profile (`onboard = 2..5`): save it, focus its app, check the mouse switches to that slot
      and back to slot 1 when focus leaves. Untested on hardware.

### Hardware facts the code relied on (now checked)

| Check | Assumption in the code | If wrong |
|---|---|---|
| H1 remap table (RAM) | **Done 2026-12-04, all confirmed** (results in `protocol.md`): button count is byte 5 (11), `00` makes a button software-only, swaps are native, the table takes 11 entries. The factory table turned out to be `01`…`0B`, and shutdown now writes that | Nothing left. G1–G5 can leave the table, so the spec's G1–G5 fallback isn't needed |
| H2 admin daemon | **Done 2026-12-04, confirmed**: the task XML is accepted, `daemon start` runs the admin daemon through the task, a normal CLI connects (`admin: yes`), the tray runs as the user and stopped the daemon over the pipe, and tilt via `SendInput` scrolled an admin Notepad | Nothing left |
| H3 tilt | **Done 2026-12-04, confirmed**: tilt arrives as G10/G11 spy events in host mode | Nothing left |
| H4 first save (flash, once) | **Done 2026-12-05, confirmed**: the G-Shift area is at offset 96, a macro at offset 0 runs on-board, and the status reads "saved" after the save. Macro offsets above 0 are still unproven | If a profile with two macros in one sector misbehaves on-board, check the packing in `tavod/src/onboard/compile.rs` (byte offsets), and add the sector-spill test |
| H5 link loss | **Done 2026-12-05, confirmed** (results in `protocol.md`). One bug fixed (`250b9cf`: slot-1 read after reconnect not retried). One unexplained failure seen once in the admin run (tilt stopped 10–40 s after a reconnect) and not reproduced | If tilt or other software buttons die after a power cycle, keep `tavod.log` (in `%LOCALAPPDATA%\tavo\data\logs`) and note the time |

Also checked, without an H number:
- `schtasks /create /xml` accepts the generated XML (H2/H6).
- The typing thread empties its queue on exit: in H7 Shift came up when the daemon stopped.
- Still unknown: whether `setCurrentProfile` writes to flash (see the open checklist).

### Checks by hand

With G HUB closed, and only with the user's OK to run the default instance:

- [x] H6 (2026-12-04): one UAC prompt, task `tavo` created; read back from Task Scheduler: no time limit, no battery conditions, IgnoreNew, highest privileges.
- [x] H7 (2026-12-05): a once macro held Shift; while it ran letters came out uppercase, and when `tavo daemon stop` ran they went lowercase, so stopping released the key. The first try found that the daemon never sent Ctrl/Shift/Alt/Win (fixed in `Type modifier keys…`). Pressing G9 again while the macro ran did nothing, as intended (`once` ignores presses while running).

### Decisions made during the build (not in the design)

| Decision | Why | Cost if wrong |
|---|---|---|
| G-Shift is written `{ gshift = true }` and a profile button `{ profile = "cycle" \| "previous" \| "<id>" }` | The spec's file form beats the plan's `rename_all`. "cycle" and "previous" are reserved: a profile with either id can't be picked by a button | A serde change |
| Only `g1`…`g16` are accepted as button names in files (`G4` and `g04` are errors) | Different spellings broke per-button inheritance | None |
| An unset button whose slot-1 binding runs a firmware macro is written `FF FF FF FF` in saved slots, with a `FirmwareMacroButton` warning | Copying the pointer could run another slot's macro bytes | Those buttons do nothing on-board until bound in the file |
| A repeating macro pass (`while_held`, `toggle`, a sequence's `hold`) takes at least 10 ms | A loop with no waits pinned a core and flooded the typing queue, which delayed the key-ups that stop sends | Macros with no waits top out at 100 passes/s |
| A button that G-Shift rebinds leaves the remap table: both its actions run in software, and it no longer counts as native left click | Otherwise G-Shift fired the native action as well (G-Shift+G4 pasted *and* went Back) | Those buttons depend on the daemon running |
| `default` and the second of two profiles with the same `onboard` slot get no slot, and save refuses them | The error was reported but the slot was still used | A stray `onboard` key in `default` blocks saving `default` until it's removed |
| `save_slot` refuses when another enabled slot's macro buttons point into a sector being written | G HUB's slot 1 may still use sectors 6–7 | The user may have to save `default` first |
| The autostart task is created from XML with no time limit and no battery conditions | `schtasks /create` defaults kill the daemon after 72 h and skip it on battery | An XML file to maintain |
| An elevated process ignores `TAVO_TRAY_PATH` **and** `TAVO_GUI_PATH` and uses only the sibling exe | Both are user-writable, and both would run as admin | The user decided to keep both (2026-12-04). Cost: someone who starts a non-default instance as admin by hand has to put the exe next to `tavod.exe` |
| `tavo daemon start` prints the not-admin hint. Switching to an out-of-date on-board profile logs a warning | The spec says so; the plan left both out | One line each |
| Slot select comes after onboard mode, both when switching to an on-board profile and at shutdown. A host-mode "slot 0" read doesn't count as the mouse having moved slots | Hardware check 2026-12-05: the mouse refuses setCurrentProfile in host mode (error 0x02) and reports slot 0 there. The spec's order was slot, then mode | Unverified: switching to a real on-board profile in slots 2–5, since no profile uses one yet |
| The DPI LED indicator is built (D10, `dpi_lights`) but untried on a mouse | The spec left it to the builder | Whether the lights go back to normal by themselves |

### State of the mouse after the hardware checks

- Slot 1 holds `default` as saved on 2026-12-05 after H4. G6 = F16 (as before), G9 = off, and everything else is as G HUB left it. The project 1 test macro that G9 used to run is gone; its bytes are in the backups.
- Backups of every sector the saves overwrote: `%LOCALAPPDATA%\tavo\data\backups\backup-sector{1,6}-1796430993.hex` (before H4) and `backup-sector1-1796433785.hex` (before the revert). No command restores them yet.
- Autostart is off: the task pointed at the worktree's build, so it was removed. Turn it on from main's build to do the sign-in checks.

### Notes from the hardware session (2026-12-04/05)

- **Saving an empty profile does not undo bindings.** Unset buttons keep slot 1's current bytes, so to revert a
  binding on the mouse, write the old binding explicitly and save. The H4 revert set `g6 = { key = "f16" }` and
  `g9 = "off"`.
- **Windows doesn't auto-repeat keys sent by software.** A macro step `down = "w"` shows as one `w` in a text
  editor, though games that read key state see it held. To test a held key by eye, hold Shift and type.
- **The first second after `daemon start` belongs to the firmware.** Presses before the daemon takes host mode run
  slot 1's own bindings, so a G9 pressed then typed slot 1's `hi`.
- **Debug logging:** `tavod.exe --instance default --log-level info,tavod=debug` logs every HID++ notification
  (spy button events are `feature=10`). The scheduled task can't pass the flag, so run tavod directly (not admin).
  Logs are in `%LOCALAPPDATA%\tavo\data\logs`.
- **An elevated tray start leaves an Explorer helper running:** `explorer.exe /factory,{75dff2b7…} -Embedding`,
  about 30 MB. It is the tray's parent and is not a second shell (the taskbar Explorer has no arguments). Keep this in
  mind for the sign-in second-shell check.
- **Checking elevation without Task Manager:** a non-admin process can't read an elevated process's command line
  (`Get-CimInstance Win32_Process` shows it blank).
- **Sector 6 still holds the H4 test macro (`hi`) bytes**, with nothing pointing at them. Harmless; the next save
  with macros overwrites it.
- **Since the H5 fix:** while slot 1 is unread, the daemon sends no DPI and leaves G6–G11 to the firmware until a
  read succeeds. A mouse with an empty profile directory is re-read every 5 s (reads only, but a warning each time).
- **G HUB's updater service (`lghub_updater.exe`) ran during every check** with no interference. The G HUB guard
  only looks for `lghub_agent.exe`.
- **The probe commands used for H1 (`remap`) and the slot check (`slot`) were temporary** and never committed.
  `protocol.md` describes what they sent, if they are needed again.
- **The design spec was not updated.** Where hardware disagreed with it (factory remap table, slot select order),
  `protocol.md` and the decisions table above are the current truth.

### Follow-up work

- A command to restore a sector backup (`backup-sector<N>-<unix>.hex`). Today a bad save can only be undone by
  saving again.

### Known limits

- Save and on-board status use the first connected mouse that has on-board profiles (`shortcut:` comment in
  `tavod/src/onboard/save.rs`).
- `tavo mode` / `device.set_mode` bypass the profile engine. After `tavo mode onboard` the engine still thinks the
  mouse is in host mode, so software buttons stay dead until a write fails.
- Non-Windows builds break: `lifecycle.rs` and the daemon call `is_elevated` without `#[cfg(windows)]`. Porting is
  a non-goal for now.
- `connect_or_start` ignores `StartOptions` (the exe path) when the autostart task exists.
- `lifecycle::concurrent_connect_or_start_yields_one_daemon` timed out (10 s) twice under load and passed on rerun.
  It looks flaky.

### Deferred minor findings (final review's triage)

**Cheap, worth doing soon:**
- `profile show`: DPI problems are reported as button `"stage 6"` / `"shift"`, so `describe` points at a config
  path that doesn't exist (`onboard/compile.rs`).
- A G-Shift `NoLeftClick` error is always placed at `gshift.g1`, even when the normal set's `g1` caused it.
- `HeldSet::send` sends a key-up even while another owner still holds that key (e.g. a held Shift button and a
  macro tapping `shift+a`).
- A button held while bindings go off and on again (`set_bindings(None)` then `Some`) fires again as a new press.
- `while_held` ignores a re-press during its last pass.

**Can wait:**
- `combo_text` writes an unnamed key as `0x..`, which `parse_combo` rejects.
- The text-skip warning says the button can't be saved, but only some characters are dropped.
- `compile` panics on a base sector shorter than 208 bytes instead of returning `Err`.
- `save_slot` accepts the same macro sector twice and doesn't check the target sector against the sector count.
- `\n` and `\t` in `text` steps go out as Unicode, which many apps ignore. Use `tap = "enter"` instead.
- Doc and comment drift: `action_text`'s doc example, the "resolver finds the first three" doc on `ProfileProblem`
  (also in the schema), and the `MAKE` comment in `tavo-config/tests/roundtrip.rs`.
- Test gaps: no direct tests for `has_native_left`, `release_all`, `StopAllMacros` encoding, a save failing part-way
  then re-reading flash, or a stuck write during stop.

### Process notes

- The user cut per-task reviews short partway through the run. Tasks 10 and 12 had no per-task review, Task 8's fix
  wasn't re-reviewed, and Tasks 3 and 4 skipped the failing-test-first step. The final whole-branch review covered
  all of it.
- Task 12 was built in parallel in a scratchpad worktree, because the sandbox refuses a second worktree under
  `.claude/worktrees/` from a session already inside one.

## Project 4: window

Design: `superpowers/specs/2026-12-04-gui-design.md`. Plan: `superpowers/plans/2026-12-04-gui-build.md`.

- Macro recording is a stub: "Record" and "Delays: as recorded" are drawn disabled.
- The tray looks for `tavo-gui.exe` once, at start: restart the daemon after first building or installing the
  window.
- "Start with Windows" in a window on another instance still registers the default instance's task, pointing at
  the `tavod.exe` beside that window.

## Process

- **Don't create a branch in the shared working tree while other sessions use it.** During project 5, the
  `tray` branch was checked out in the main working tree, and another session's project 4 commits landed on it. They
  reached main through the merge. Use a separate worktree for branch work.

## Hardware checks left by the GUI build

The plan's Task 26 (real-mouse pass) was skipped on 2026-12-05 at the user's request: nothing below has been tried.
They need the user's OK and G HUB closed.

- Cycle lighting and "disable lighting" on the mouse (cycle is tested only against `protocol.md`).
- Breathing: find its bytes in RAM only; until then it is stored and never sent.
- DPI lights (D10, built, untried): turn on "Show the DPI level…", press the DPI button, and check the lights show the stage, RAM only, and go back to normal (else send `01 00 01` ~3 s later).
- Button tester: with only G1 left in the table, every other button is silent, wheel tilt included. A daemon crash
  during a test leaves them dead until a power cycle.
- "Couldn't apply" notices rely on a link-down report never seen on the G502: switch profiles while it sleeps.
  Check that it shows as "Asleep" too.
- The daemon receives Windows lock and suspend messages (lights off), and lists real processes ("while running").
- "Quit G HUB" has never ended a real process; a non-elevated daemon may be refused.
- Game scan has never read real stores.
- Save an empty repeating macro on-board; check "saved ago" after a real save.

## On-board diff (built 2026-12-07)

- Not tried on a real mouse: the list is checked only against fixtures and the fake device. Open the Profiles page on a slot 2-5 profile with a known difference and compare by hand (needs the user's OK and G HUB closed). Reads only.
- It doesn't cover lighting: a save writes no LED bytes and they aren't decoded, so a slot that differs only there shows "Differs in bytes tavo doesn't read".
- It caches sectors until a save or a reconnect (as the state does). A change made behind the daemon's back (G HUB) shows only after one of those; the list says when the oldest sector it used was read.
- A slot's LED-only difference has no test: for `default` the base is the slot itself, so only a renamed profile reaches "unread bytes" in the engine tests.

## gpui-kit 1.0 upgrade (tried 2026-12-14, back on 0.13.0 until gpui-fast has a fix)

`tavo-gui` is on `gpui-kit` 0.13.0 (`gpui-fast` 0.1.22) on purpose. The upgrade to `gpui-kit` 1.0.0 (`gpui-fast` 0.1.23) is done
in code, so it only waits on the fix below. Commit `1684583` has it; `f67a30a` went back to 0.13.0.

**Why it waits.** On `gpui-fast` 0.1.23 the window isn't redrawn until it is moved, even a click that opens a new page, and
in `mise run run:gui:fake` too, so it isn't IPC. Cause (read from the sources, not seen at runtime): the VSync worker in
`gpui_platform_windows` skips a window that can't be presented yet, before it takes the window's frame request. The window is
created hidden and shown a moment later, so the request is left pending. Later requests coalesce into it and wake nothing.
0.1.22 took the request first. No setting turns this off: the manifest, the `gpui-pre` default feature and the renderer
options were checked and don't matter.

**Upstream.** [longbridge/gpui-fast#267](https://github.com/longbridge/gpui-fast/pull/267), "windows: Resume pending frame
requests when a window becomes visible", opened 2026-12-14 and still open when checked on 2026-12-15, with no review.
`gpui-fast` has issues turned off, so it is a pull request only. 0.1.23 is the newest release.

**When a `gpui-fast` release has it** (0.1.24 or later; check its changelog or `frame_schedule.rs` for the retry on a skipped window):

1. `gpui-kit` in the root `Cargo.toml` back to `1.0.0` (or the newest 1.x that needs the fixed `gpui-fast`), then `cargo update -p gpui-kit`.
2. Check by hand in `mise run run:gui:fake`: click through pages and open a dialog, with no window moves. Every click must redraw at once.
3. Re-apply what 1.0 needs, all in `1684583` (`git show 1684583`):
   - `open_window` is async: `open_root` returns a task and `main.rs` waits for it; tests block on it with `foreground_executor().block_test`.
   - the dialog layer focuses its first button on open: `widgets/dialog.rs` `show()` focuses the card right after `open_dialog`, so a stray Enter on a destructive dialog doesn't land on Cancel.
   - `Shell::open` sets `was_blocked` from the loaded state and opens the fake-screen dialog through `defer_in`, as the window now opens a tick after its session.
   - in the profile overrides, drop `gpui-pre` and `gpui-pre-platform`, add `gpui-fast-d3d11`, and `rustybuzz` is `harfrust`.
4. Remove this section and the "Kept below 1.0" comment in `Cargo.toml`.

**To try 1.0 sooner.** Vendor `gpui-fast-windows` 0.1.23 with the diff of #267 under `[patch.crates-io]` on a branch (not done; the
diff wasn't checked against 0.1.23). Not worth it unless the release is slow.
