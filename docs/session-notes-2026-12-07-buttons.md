# Session notes, 2026-12-07: button defaults, right-click menus, factory reset, battery action

What was built is in commit `fd0d845` and explained in `docs/button-defaults.md`. This file holds what only lived in the
conversation: what is unverified, the findings, the shortcuts taken and the follow-ups.

## State when the session ended

- **The real daemon was stopped** (stopped for the ROM probe, never restarted). Start it: `mise run build`, then
  `mise run run:cli -- daemon start` (opens the real mouse). G HUB's `lghub_agent.exe` must not be running.
- Everything is committed locally, nothing pushed. `.superpowers/` is left untracked on purpose: it holds
  `.last-token` and server pid files. It is not in `.gitignore`; add `/.superpowers/` if it keeps showing up.
- Commit `fd0d845` also holds a parallel Claude session's uncommitted work (on-board diff, DPI page, `priority*.rs`,
  tray build files). Another session was editing this tree throughout; several "file changed on disk" notices were its edits.

## Never run on the real mouse or window (check these first)

1. **Battery action** (`DeviceManager::show_battery`, `devices.rs`): reads the battery, shows level 1 to 5 on the DPI lights
   (LED_CONTROL fn 5), waits 2 s, restores. No scripted-device test covers it. The log shows fn 5 refused at times
   (`HID++ error 0x02`), so it may just warn. Look for "battery button" in the log. The on-board path (compiled to
   special `0x0C`, firmware runs it) is also untried.
2. **The right-click menus in the real window.** Tests cover the menu contents (`menu_entries` logic, reset settings) but
   nothing opened a menu. The design leans on the kit's `ContextMenu`: the innermost trigger stops the click, and the
   diagram's menu reads a per-frame `Cell` set by a right-mouse-down handler that runs first (listener order). If a menu
   shows for the wrong button, or two open, look at `diagram/mod.rs` and the kit's `context_menu.rs`.
3. **The refresh fix.** The window fetched profiles before the daemon read slot 1, so `mouse_defaults` was empty. The daemon
   now sends `Event::ConfigChanged` after each flash read (connect, retry, re-read after a save). Found from the daemon log
   and the code; no test covers the event, and it was not seen working in the window.
4. **"Reset to factory"** was never clicked on a real mouse.
5. The G-Shift layer's reset wording.

## Findings worth keeping

- **ROM profile (read-only probe, G502 LIGHTSPEED, 2026-12-07):** `cargo run -p tavo-hidpp --example probe -- profile 257`
  prints the factory profile (sector `0x0101`): G1-G5 mouse, G6 DPI shift, G7 previous DPI, G8 next DPI, G9 battery
  indicator, G10 tilt right, G11 tilt left; 1000 Hz; 400/800/1600/3200/6400. `0x0100` returns junk (name in CJK, CRC bad),
  `0x0102` is refused (error 0x02): one ROM profile. The ROM CRC does not match. Other models are unverified; the code
  reads `0x0101` blindly and goes without factory buttons if the read fails (`Device::factory_profile`). The
  profile-descr "OOB profile count" byte (index 4) was not read or used.
- **Where an unset button's action comes from:** slot 1 of the mouse's flash (`effective()` in `profiles/routes.rs`), see
  `button-defaults.md`. G HUB's host profile and the flash are separate stores; G HUB does not sync them (host G6 = DPI
  shift, onboard G6 = F16). Not checked: whether G HUB ever syncs them.
- **G HUB's depot** (`C:\ProgramData\LGHUB\depots\894860\g502_wireless\default_configurations.json`): the default
  button config maps every G button to its own native button (macro ids `0f82f693-5b78-4cf5-867e-02NN...`, NN = button
  number; `01XX` are keyboard usages), so it never names "DPI shift". It also carries the default DPI table and 1000 Hz.
  Only the connected model's folder is downloaded, so the depot has no other models. Its files are Logitech's: don't copy
  them into the repo without thinking about redistribution.
- **Real device name** is "G502 LIGHTSPEED Wireless Gaming Mouse", so its model key is
  `g502-lightspeed-wireless-gaming-mouse`. Window tests and the fake daemon use `model_key("G502 LIGHTSPEED")`.
- **Daemon log:** `%LOCALAPPDATA%\tavo\data\logs\tavod.log.<date>` (also `tavo-gui.log`, `tavo-tray.log`).

## Decisions made (the user's calls and mine)

- A button's "default" has two meanings, kept apart in the menu: **Reset to mouse profile (X)** removes this profile's
  binding so slot 1 (or the parent profile) decides; **Reset to factory (X)** binds the ROM profile's action. The user did not
  want slot 1 called a "default".
- **Reset all / "Reset to defaults" has no confirm step**; the config undo history is the way back. Add a confirm if wanted.
- Factory defaults come from the mouse's ROM, not a table in the code (the hardcoded G502 table was removed).
- The battery action reuses `Event::ConfigChanged` for "slot 1 was read", a stretch of its meaning (doc comment updated).
  A dedicated event would be cleaner.

## Shortcuts taken (marked `shortcut:` in the code)

- `battery_level` (`devices.rs`): with no learned curve there is no percentage, so the voltage decides with made-up
  thresholds (4100/3950/3850/3750 mV). Replace with a learned or measured curve.
- `show_battery` restores the DPI stage held at the press, so a DPI change inside the 2 s is overwritten.

## Follow-ups, roughly in order

1. Run the checks above on the real mouse and window.
2. A scripted-device test for `show_battery`; a test that the engine sends `ConfigChanged` after a flash read.
3. `tavo profile show` (CLI) prints neither `mouse_defaults` nor `factory_defaults`; it could.
4. A slot 1 firmware macro (G9 in the user's profile) is left out of `mouse_defaults`, so the button shows "Unchanged" and
   the engine reports `FirmwareMacroButton`. A nicer label ("firmware macro") would help.
5. `Reset to inherited (unchanged)` still appears for a non-default profile when nothing is known.
6. Slot 1 is read once at connect. Edit it in G HUB while the daemon runs and the daemon keeps the old copy; not checked
   whether only a reconnect refreshes it.
7. Other models' factory profiles: probe each (`profile 257`, read-only) before trusting the sector number.
8. `PROTOCOL_VERSION` stays `0.3.0` although `profile.get` gained `mouse_defaults` and `factory_defaults` (both
   `#[serde(default)]`, so older clients still work). Bump it if you version additive changes.
9. A clippy `type_complexity` warning on `DeviceDpi::mice` (`profiles/engine.rs`) came from the other session's code.

## Rules that were followed and should keep being

- Ask before touching the real mouse; stopping the daemon puts the mouse back in onboard mode. The probe only reads.
- Never run a flash write or the firmware-update features. Nothing in this session wrote flash.
- `mise run schema` after changing IPC types (done for both new fields and the event doc).
