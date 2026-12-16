# Changelog

Generated from commit messages by `mise run changelog`. Don't edit it by hand.

## v0.1.0 - 2026-12-16

### Features

- OnboardDiff type and ProfileReply.onboard_diff
- **hidpp:** decode macro bodies
- **daemon:** diff a held slot against a compiled image
- **daemon:** serve the on-board diff
- **gui:** fake daemon on-board diff
- **gui:** on-board diff list in "On the mouse"
- **cli:** on-board diff in profile show
- **gui:** the Save to mouse dialog lists what the save changes
- **gui:** show where a profile's settings come from, as a grouped list or a matrix
- build a Windows MSI with cargo-packager
- MSI inspection and install test scripts
- changelog and prepare-release
- **cli:** --version
- GitHub Actions test and release workflows
- exe icon on tavod, tavo and tavo-tray; PNG-compress the big icon frames
- **installer:** start page with install folder, Tavo artwork, no console flashes
- **installer:** Install button, PNG artwork, all-PNG icon frames
- **installer:** 2x artwork with gradient and glow, so scaled displays aren't blocky

### Fixes

- **daemon:** tell windows when the on-board diff changes
- **gui:** the diff note says the G-Shift layer is not compared
- on-board diff compares the G-Shift layer; review minors
- **gui:** mark the default DPI stage by its place, not its number
- **daemon:** a mouse that answers is no longer stuck "asleep"
- remove the autostart task as SYSTEM, and name the real UpgradeCode source
- **gui:** use PRODUCT_NAME for the remaining static "Tavo" strings
- **gui:** colour inheritance layers from the root, so the top profile keeps its colour
- **test:** two CI-only test failures; stop mise run installing every tool
- **build:** read the changelog version from Cargo.toml, not cargo pkgid through exec

### Docs

- mark screens the user has not approved
- hardware checks left after the GUI build
- Task 26 skipped; real-mouse checks stay open
- colour picker on the Lighting page (design)
- on-board diff followups
- session notes
- session notes for the G502 diagram G7/G8 fixes
- make local paths relative
- followup for the gpui-kit 1.0 upgrade, waiting on gpui-fast#267
- packaging and release in CLAUDE.md

### Refactoring

- drop the redundant uninstall gating of the Launch checkbox

### Other

- async-hid for app code, hidapi only in the probe example
- Linux and macOS are real targets, ported after Windows works
- frames and decoders
- connection with reply/notification split
- abort connection tasks on drop so HID handles close
- Device API, safety gates, flash writer, probe example
- daemon contract copied from oldproject-ipc
- device manager, G HUB guard, RPC
- warn on settings a mouse can't do
- profile, settings and edit types
- absent profile auto_switch means true
- profile resolver with sources
- choose the active profile
- choose: duplicates skip auto_switch off, more tests
- file format ported from oldproject-config
- config store ported from oldprojectd
- focus service and profile engine
- profiles, config edits and problems
- bound the engine stop, keep the problems announcer alive, drop auto_created
- profile and config commands
- config check counts unlocated problems, show resolved problems
- retry failed writes, let focus settle, keep picks until focus moves
- fix link paths, show why a profile is active, default stage is applied
- retry timer only ends the waiting; tavo: unlink tries the path as given
- tray lock, exe lookup, shared detached spawn
- daemon stop waits for the tray to close
- start the tray, through Explorer when elevated
- tray icon with Open and Quit, closes with the daemon
- end-to-end test, run:tray, docs
- note what to check before the tray start uses elevation
- follow-ups from project 5
- merge notes for project 3 branches
- GUI design session notes
- keys, button actions and macros
- file form for gshift and profile buttons
- typed buttons, G-Shift and macros
- button names only as g1 to g16
- left-click rule and button problems
- remap table, slot select, encoders
- compile profiles to on-board images
- disable base buttons bound to firmware macros
- save a whole on-board slot
- Typer and SendInput
- button engine and macro runner
- render the new profile problems
- bound repeating macro passes to 10 ms
- host mode, remap table and on-board switching
- profile cycle, previous and select buttons
- release held keys before waiting for the mouse on stop
- type alias for a test case tuple (clippy type_complexity)
- format ipc and cli files
- regenerate for the routes and onboard doc changes
- start the tray elevated-aware (pass is_elevated)
- an elevated process ignores TAVO_TRAY_PATH / TAVO_GUI_PATH
- project 3 follow-ups for the tray done; hand checks added
- with_daemon.rs (unformatted on main)
- project 3 checks, decisions and deferred findings
- keep ignoring both exe env vars when elevated
- retry slot 1 after reconnect; unknown buttons stay native
- tray checks done during H2
- project 3 merged; mouse state after the hardware checks
- notes and caveats from the project 3 hardware session
- Material icons with a Lucide setting
- crate, window, fonts, icon
- temporary kit smoke page
- screen capture and sign-off list
- Palette and theme files
- session and fake daemon
- record the smoke results and delete the smoke page
- widgets for the shell
- shell, sidebar and device switcher
- single instance, raise, never admin, app icon
- profile details and changes
- count the default DPI stage as its own row
- mouse diagram
- record the sidebar screen sign-off
- page widgets
- our own window doesn't switch the profile
- tree selects without toggling, hover text
- Buttons page
- DPI page
- Lighting page
- Macros page
- Profiles page
- record the page sign-offs
- Enter doesn't confirm destructive dialogs
- Settings
- a number field types wherever it is clicked
- button tester
- record sign-offs; note that later reviews are waived
- light knob on an off switch, inputs type wherever clicked
- blocked and empty states
- a text step with a newline or tab is shown, not edited
- a fake build leaves the clipboard alone
- delete and move work right after a new name
- the DPI-lights switch is disabled for now
- daemon restart
- problems and read-only profiles
- dialogs can wait, close and drop Cancel
- dialogs
- scan for games
- notices
- IPC connector
- autostart, open folders, docs
- only the default instance changes autostart
- config edits and change events
- settings keys
- backups, battery history reset, diagnostics
- device presence, kinds and notice events
- say what keep stage keeps
- a settings edit writes only what the client changed
- cycle lighting and disabling a profile's lighting
- running apps and game scan
- quit G HUB
- button tester mode
- lights off on lock or sleep
- while-running app links
- when a slot was last saved
- quit G HUB only from an LGHUB folder
- colour picker on the Lighting page
- right-click menus, reset to mouse profile or factory, battery action
- added diff handoff
- **gui:** upgrade gpui-kit to 1.0.0 (gpui-fast 0.1.23)
- **gui:** back to gpui-kit 0.13.0 (gpui-fast 0.1.22)
- finish the rename to tavo
- ignore .superpowers/
- store and check out text files with LF line endings
- AGPL-3.0 license and a README
- release profile (fat LTO), LZX-compressed MSI cabinet, Tavo_<version>_x64.msi name
- **release:** install the pinned toolchain first; fetch cargo-packager prebuilt with cargo-binstall
- fix locked mise installs; cache rustup, mise, target/ and sccache
- **deps:** bump jdx/mise-action from 5.5.0 to 5.6.0 (#1)
- install cargo-packager through mise and cache it; save the rustup cache right after install

