# Follow-ups

Open items that exist nowhere else: not in a spec, a plan or a code comment. Remove an item when it's done.

## Project 5: tray (built 2026-12-04, merged to main at `68d8143`)

Design: `superpowers/specs/2026-12-04-tray-design.md`. Plan: `superpowers/plans/2026-12-04-tray.md`. It was built before
projects 3 and 4 **(user, option A)**, so two parts are switched off until those land.

### When project 3 lands (daemon runs as admin)

1. **Turn on elevation for the tray start.** `crates/tavo-daemon/src/main.rs` passes `false` to
   `tray::start_tray` (see the `shortcut:` comment there). Pass `is_elevated()` instead.
2. **Check first, by hand:** run `explorer.exe <path to tavo-tray.exe>` from an elevated process while no shell is
   running yet, and make sure it doesn't start a second Explorer shell. The daemon retries this 12 times at sign-in. If
   it can start a shell, wait for the shell to be up first (a `Shell_TrayWnd` window, or `explorer.exe` running in the
   session) before each try. (Final review, Important finding.)
3. **Ignore `TAVO_TRAY_PATH` in an elevated daemon.** On the direct-start path (non-default instance with `--tray`),
   an admin daemon would run whatever that user-writable variable names, as admin. (Final review recommendation.)
4. **The tray reaching an admin daemon's pipe** depends on project 3's check that a normal process can connect (the
   pipe's integrity label). Test it with the tray, not only the CLI.
5. Project 3's plan doesn't mention any of this: the project 3 worktrees work from their own copy of it.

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

### When project 4 lands (GUI)

- **Open tavo turns on by itself** once `tavo-gui.exe` is next to `tavo-tray.exe` (or `TAVO_GUI_PATH` is set).
  The tray finds the GUI once, at start, so restart the daemon after installing the GUI.
- **Replace the placeholder icon** (a circle drawn in `crates/tavo-tray/src/ui.rs`, `shortcut:` comment) with the
  app's icon via `include_bytes!`.
- The GUI design (`superpowers/specs/2026-12-04-gui-design.md`, Non-goals) says settings that need the tray are shown
  disabled "until it exists". It exists now.
- The GUI's tray requirements (single-instance, `connect_or_start`, never admin) are already in the GUI design.

### Checks by hand, not done yet

With G HUB closed, and only with the user's OK to run the default instance (it opens the mouse):

- [ ] At sign-in with Start with Windows on, the icon appears.
- [ ] Task Manager → Details → Elevated column: `tavod.exe` yes, `tavo-tray.exe` and the window it opens no (needs
      project 3).
- [ ] Left-click opens the window; a second left-click brings it to the front (needs project 4).
- [ ] Quit tavo removes the icon, and the mouse is back on its onboard profile.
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

## Process

- **Don't create a branch in the shared working tree while other sessions use it.** During project 5, the
  `tray` branch was checked out in the main working tree, and another session's project 4 commits landed on it. They
  reached main through the merge. Use a separate worktree for branch work.
