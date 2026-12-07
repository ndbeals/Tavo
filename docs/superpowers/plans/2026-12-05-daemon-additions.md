# Daemon additions

Notes per D item of the "Daemon additions" outlines in `2026-12-04-gui-build.md`.

## D1: Config edits and change events

Built:
- `Edit` has every former `Change` but `SetSettings`; `MouseSetting`, `NewProfile`, `LinkWhen`, `ZoneLighting` and `Effect` moved to `tavo-core`.
- `running_apps` on `Profile` and `ProfileSummary` (file key `running_apps`, written only when not empty); `tavo profile link --running`; `profile list` marks those links.
- `Event::ConfigChanged` and `Event::History` on `Topic::Profiles`, both in the snapshot. Protocol 0.3.0.
- The window's connector sends every `Edit`, refetches on `ConfigChanged` and follows `History`.

Decisions:
- `ProfilesReply` also carries `history`, so the window has it before a request is answered.
- `config.edit`, `config.undo` and `config.redo` answer only once the change is published.
- Macro names are no longer ids: any 1 to 64 characters on one line, not all spaces. The window names new macros "New macro" and lets them be renamed freely, which the old rule refused. An older daemon rejects a file with such a name.
- Cycle and breathing lighting, and disabling a profile's lighting, are refused (the whole batch) until D5. D5 has to fold `ZoneLighting` into `Lighting`, or keep it as the edit's form.
- `SetOnboardSlot` allows a slot another profile holds, as a hand edit does; it shows as the `DuplicateSlot` problem, and the window's dialog doesn't offer such a slot.
- `SetSettings` stays in the window's `Change` until D2.

Unverified:
- No daemon, CLI or window was run by hand: all of it is tested in-process, on temp folders.
- A macro with no steps and a `Text("")` step are accepted and saved. What the mouse does with an empty repeating macro saved to an on-board slot is untried (no flash was written).
- Running links are stored and shown but switch nothing until D11.

## D2: Settings keys

Built:
- `Settings { app, daemon, gui }`, `DaemonSettings` and `GuiSettings` live in `tavo-core`. In `settings.toml` the app and daemon keys are top-level, `gui` is `[gui]`; `Edit::SetSettings` writes only changed keys.
- Wired: `switch_delay_ms`, `never_switch_apps`, `dpi_on_switch`, `battery_poll_minutes`, `backup_minutes`, `backup_keep`, `log_level` (all apply live).
- `ProfilesReply.settings` is now the whole `Settings` (protocol stays 0.3.0: not released since D1).
- The window sends `Edit::SetSettings`; its `Change` type is gone.
- `SetSettings` is `{ from, settings }`: only values that differ between the two are written, so a window with a stale copy can't undo a pin, the lighting lock or `auto_switch`. A list (`never_switch_apps`) is one value.

Decisions:
- Ranges are the window's: wait 0 to 5000 ms, battery warning 1 to 50 %, poll 1 to 1440 min, backup every 1 to 1440 min, keep 1 to 200. Outside them is a file error, and the whole file keeps its last good value.
- A never-switch app is treated as our own windows are: it neither changes the profile nor ends a manual pick. Its entries match as app links do (name, path or folder).
- "Keep stage" keeps the position in the ascending list of stages, clamped to the new profile's. A mouse the daemon wasn't running buttons for (just connected, woken, or leaving an on-board profile) starts on the default stage.
- `--log-level` or `RUST_LOG` beats the `log_level` key.
- `battery_warn_percent` is the window's to use; `quit_ghub_on_start` (D7), `lights_off_on_lock` (D9) and `dpi_lights` (D10) are only stored.

Unverified:
- No test for the live battery poll, backup limits or log level changes; nothing run by hand. "Keep stage" is untried on a mouse.

## D3: Backups, battery history, diagnostics

Built:
- `config.backups`, `config.restore`, `device.reset_battery_history`, `daemon.diagnostics`; `Backup` moved to `tavo-ipc`. Protocol stays 0.3.0.
- The window's connector maps all four.

Decisions:
- A daemon backup is the copy of one file, so a `Backup` is the settings or one profile. The window therefore says "settings" or "1 profile", not which profile.
- Kept copies (unsaved, before upgrade) are listed along with the rolling ones.
- Resetting the battery history deletes the device's CSV. G HUB's curve, when installed, is used before the learned one, so the percentage may not change.
- Diagnostics are built from counts, switches, device product names and battery readings only: no log lines, and no text from any config file.

Unverified:
- Nothing run by hand.

## D4: What the sidebar and notices need

Built:
- `devices.list` entries are `DeviceEntry` (the `DeviceInfo` fields, `kind`, `presence`); `DeviceKind` and `Presence` moved to `tavo-core`.
- Events `presence`, `dpi`, `write_failed`; `battery` has `read_at`; `active_profile` has `app` (file name only). Protocol stays 0.3.0.
- `tavo-hidpp`: `Device::open` reads capabilities only of a mouse, trackpad or trackball. Safety gates unchanged.
- The daemon keeps only name and kind of anything else and drops its handle, so no RPC, profile pass or shutdown can reach it.
- CLI: `devices` marks asleep and offline devices and lists others as "left alone"; commands pick among reachable mice.
- The window's connector takes kind and presence from the daemon, follows the new events, and reads DPI only from connected mice.

Decisions:
- A mouse that appears still gets only `device_added`; `presence` also announces a keyboard or other device appearing.
- A device that doesn't say its kind, or has no name, isn't listed.
- G HUB taking the mice lists them as offline.
- `write_failed` for retries is sent when the first try and 3 retries have all failed with the link up; any pass counts, not only the timed retry. A refusal by the mouse is sent once until that setting succeeds. A failed DPI button press is sent each time.
- `dpi` covers the daemon's own changes (engine, DPI buttons, `device.set_dpi`), not ones the mouse makes by itself on an on-board profile.

Unverified (no hardware used):
- Keyboards and headsets: only the fake. Headset as device type 8 is from the HID++ spec, not seen.
- A non-mouse appearing behind a receiver whose mouse is already open isn't seen until that receiver is opened again; its presence is followed only while the receiver is open.
- The receiver's link-down report is still unconfirmed on the G502 (as before), so "asleep" is too.
- Nothing run by hand.

## D5: Lighting: cycle, breathing, disable

Built:
- `Lighting::Cycle` and `Lighting::Breathing` (file keys `effect`, `period_ms`, `brightness`); cycle is sent as `docs/protocol.md` records it. Persist is 00 on every effect write.
- `lighting_off` on `MouseSettings` and `ResolvedMouse`: inherited, sends every zone as off, and under the lighting lock comes from the lock holder only.
- `profile.get` gives `unlocked_lighting` (by mouse model key). The window shows and edits the profile's own lighting under a lock; the read-only cards and `lighting_locked_by` are gone.
- `ProfileProblem::UnsupportedEffect` (a warning): an effect the zone doesn't list, and breathing. Neither is sent.
- `profile.save` warns when the profile disables lighting. Protocol stays 0.3.0.

Decisions:
- A period is 500 to 20000 ms (the window's bounds) and a brightness 1 to 100 %. Outside them is a file error, a refused edit or a refused `device.set_lighting`. The window's slider sends 1 when dragged to 0.
- A zone whose effect isn't sent keeps what the mouse already shows.

Unverified:
- **Pending hardware check (needs the user's OK, G HUB closed): breathing's effect bytes.** Capture them from G HUB, or try libratbag's layout with persist 00, record them in `docs/protocol.md`, then write the encoder, its test `breathing_encodes_as_recorded`, and drop the window's note.
- Cycle is tested against the layout in `docs/protocol.md`, not sent to a mouse from our code. What intensity 0 does is unknown, so it is refused.
- After a disable ends, a zone that no profile in the chain sets (or sets to breathing) stays off until the mouse is back on its slot's lighting (onboard mode or a power cycle, untried): slot 1's LED bytes aren't decoded.
- Nothing run against a dev daemon or a mouse; the window was only captured as a fake build (screen 14).

## D6: Running apps and game scan

Built:
- `apps.running`: the executables of windows the taskbar would show (visible, titled, unowned, not a tool window), one row per path, ours left out by file name.
- `games.scan` (`games.rs`): Steam (`libraryfolders.vdf` and `appmanifest_*.acf`), Epic (`.item` manifests), GOG (registry), Xbox. Each game names the profile that already links it.
- `RunningApp`, `Game` and `Store` moved to `tavo-ipc`. The window's connector maps both calls. Protocol stays 0.3.0.

Decisions:
- A profile links a game when one of its "in focus" or "while running" links is the game's folder or inside it. A name link, or a folder holding several games, doesn't count.
- A game whose folder is gone, is a drive's root or was already listed by an earlier store is left out, as are Steam's redistributables and Epic's add-ons and unfinished installs.
- Xbox: each drive's `.GamingRoot` names the install folder (`XboxGames` without one); a folder there with `Content` in it is a game, named as the folder is.

Unverified:
- Nothing run against this PC's windows or stores: only the parsers, on made-up files.
- `.GamingRoot`'s layout is not documented by Microsoft, and whether a running Xbox game's path is under that folder (the folder link would then match it) is untried. Games installed from the Microsoft Store into `WindowsApps` aren't found.
- Suspended Store apps may be listed, and a Store app shows as `ApplicationFrameHost.exe`, as it does to focus switching.

## D7: Quit G HUB

Built:
- `ghub.quit`, `ghub_restarted` on `devices.list` and `restarted` on the `ghub_running` event, and `quit_ghub_on_start` (still off by default), tried once at start. Protocol stays 0.3.0.
- The window's connector maps the quit, the "couldn't quit" page and the restarted page, which now names the service as Windows does: "LGHUB Updater Service".

Decisions:
- A process is chosen only by its executable's full path being inside G HUB's install folder, compared component by component without case. Never the updater, nothing under the daemon's own folder, and nothing whose path can't be read.
- The folder is where `LGHUBUpdaterService`'s program is, else `Program Files\LGHUB`; either only if `lghub_agent.exe` is in it.
- Each process is ended with `TerminateProcess`, after reading its path again through the same handle. G HUB gets no chance to save anything.
- A quit fails if after 5 s a chosen process, or any `lghub_agent.exe`, is still running; the message names it.
- Only the default instance with devices (not `--no-hid`) may quit; others don't even list processes.

Unverified:
- **The quit has never run against a real process**: listing with paths, ending, and finding the folder are untried (tests use made-up lists). Needs the user's OK.
- Whether the updater brings G HUB back after this, and how soon, is untried; so is whether any process in the folder refuses a non-elevated daemon.
- The window's confirm dialog names the agent and the tray app; the quit also closes G HUB's window and any other program in its folder.

## D8: Tester mode

Built:
- `device.button_test(id, enabled)`: the mouse gets a remap table of G1 as left click and nothing else (RAM), its bindings leave the button engine (macros stop, held keys let go) and button events keep coming. Protocol stays 0.3.0.
- It ends when the asking connection closes, when the mouse's link drops or it is removed (G HUB starting too), and on shutdown, which puts the factory table back as before.
- The window's connector maps it, and the tester page asks again once a sleeping mouse or a lost daemon is back.

Decisions:
- Refused while an on-board profile is active: testing it would take the mouse out of its slot and back (feature 0x8100 calls). Switching to an on-board profile mid-test changes no mode or slot until the test ends.
- A refusal is a message on the page; switching profile doesn't ask again until the page is reopened.
- After a test the mouse is on the profile's default DPI stage, also with "keep stage".

Unverified:
- Nothing run against a mouse or a dev daemon: only the fake device. That G1 alone in the table leaves every other button silent, the wheel's tilt included, is untried on hardware.

## D9: Lights off on lock or sleep

Built:
- `session_win.rs`: a hidden window gets the session's lock and unlock messages and the suspend and resume broadcasts (default instance only). New `windows` features: `Win32_System_RemoteDesktop`, `Win32_System_LibraryLoader`, `Win32_Graphics_Gdi`.
- With `lights_off_on_lock`, the engine sends off to the zones it lights (RAM, persist 00) while locked or suspending, and gives them back on unlock and resume, when the setting is turned off, and on shutdown while locked.

Decisions:
- A zone the daemon never sent anything is left lit: slot 1's LED bytes aren't decoded, so it couldn't be given back. With no lighting set in any profile, the setting does nothing.
- A suspend is held up 500 ms so the writes can go out (a fixed wait).
- Locked and then resumed stays dark until the unlock. A daemon started while locked takes the session as unlocked.

Unverified:
- Nothing run against Windows or a mouse: the tests send made-up events. Untried: that the window gets either message, that 500 ms is enough, Modern Standby's behaviour, and a daemon running elevated from the scheduled task.
- A daemon killed while dark leaves the zones off until the next start or the mouse's power cycle.

## D10: DPI level on the DPI lights

Built, 2026-12-06, not yet run on a mouse. With `dpi_lights` on, each DPI change (a DPI button, or the profile engine's DPI write) sends `LED_CONTROL` 0x1300 fn 5 `01 00 02 00 NN`, NN = the stage's position from 1. Stages past 5 show nothing. A failed send is only logged. The window's switch is enabled.

Unverified (hardware check with the user, G HUB closed): that fn 5 writes RAM only; whether the lights go back to normal by themselves (G HUB sends `01 00 01` about 3 s later; not sent here, add it if they stay lit).

## D11: While-running links

Built:
- `Switcher::choose` takes the running processes: pin, manual pick, the front app's "in focus" link, a "while running" link, `default`. Focusing a running-linked app ends a pick.
- The daemon lists the processes (`procs_win::running`, full paths) every 2 s, only while switching is on and some profile with `auto_switch` has a "while running" link. Every instance does this; it only reads. No protocol change.

Decisions:
- Our own programs never count as running. A never-switch app that is merely running still matches a "while running" link.
- Several running links match: the profile whose app was most recently in front (the last 64 apps are remembered), else the lowest id. A link's kind (path, folder, name) gives no priority here.
- The active profile's app is the running one: the path last in front, else the process's path or name.

Unverified:
- Never run against this PC's processes; how much a listing costs, and which paths an unelevated daemon can't read, are untried.

## D12: When a slot was last saved

Built:
- `OnboardStatus.saved_at` (unix seconds): the newest `backup-sector<N>-<unix>.hex` of the slot's sector in the instance's backup folder (`onboard::last_written`). The window shows it. No new file, nothing in the config folder. Protocol stays 0.3.0.

Decisions:
- A save that failed after its backup counts, and so does `debug.bind` writing that sector.
- With no mouse read since the daemon started, there is no sector, so no time.
- The backup folder isn't kept per mouse: two mice with the same sector numbers would share the time.

Unverified:
- Nothing run against a mouse; whether the window's line matches a real save is untried.
