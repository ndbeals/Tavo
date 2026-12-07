# Button defaults: where an unset button's action comes from

Written 2026-12-07. Notes from working out why the window said G7 was "DPI down" when it cycles DPI.
Not a spec. Verified against the code and `docs/protocol.md`, not yet against the real mouse.

## The short version

- Actions live in two places: **G HUB's host profile** (on the PC) and **the mouse's flash** (onboard slots 1 to 5).
  G HUB does not keep them in sync. `protocol.md:131`: its host profile is separate (host G6 = DPI shift, onboard G6 = F16).
- Our daemon treats **flash slot 1** as the baseline in host mode. A button no profile sets keeps slot 1's binding.
  That is why an unset button does the same in host mode and onboard mode.
- The window used to hardcode the factory roles ("G7, DPI down"). The user's slot 1 has G7 = cycle DPI.

## Slot 1 on this mouse (`protocol.md:118-128`)

| Button | Factory (sector 2) | Slot 1 (user profile) |
|---|---|---|
| G1-G5 | mouse buttons 1-5 | same |
| G6 | DPI shift (sniper) | key F16 |
| G7 | previous DPI | **cycle DPI** |
| G8 | next DPI | key F16 |
| G9 | battery indicator | macro at sector 6 |
| G10 / G11 | tilt right / left | same |

## How the daemon builds the action (host mode)

`effective()` in `crates/tavo-daemon/src/profiles/routes.rs:46`:

1. Start from slot 1's bindings, converted by `fallback_action()` (line 15) into a `ButtonAction`.
   If slot 1 couldn't be read, only G1-G5 stay their own mouse buttons.
2. Lay the profile's resolved `buttons` over that. A profile binding replaces slot 1's for that button.
3. G-Shift: an unset G-Shift button acts as its normal action.

DPI stages follow the same rule (`dpi_stages`, `profiles/engine.rs:1075`): slot 1's stages, the profile's over them.

## Who runs the action: the route (`route()`, `routes.rs:113`)

- **Native**: a mouse-button binding inside the remap table, unless G-Shift binds the button to something else.
  The remap table keeps the entry, so the firmware runs it. Works even if the daemon dies.
- **Software**: everything else. The remap table gets entry `0` for that button, so the firmware does nothing and only
  sends a spy event (HID++ feature `0x8110`). The daemon's button engine then runs the action.

## Examples

1. **Default profile, G7 unset.** Effective G7 = slot 1's cycle DPI. Press G7: spy event, then the engine's stage counter
   moves up one and the daemon calls `set_dpi` with that stage's value. It does **not** send a "DPI Up" action to the mouse.
   (`buttons/engine.rs:262-293`.)
2. **A profile sets G6 = DPI shift 400.** That replaces slot 1's F16 for that profile. G7 and G8 still fall back to slot 1.
3. **G1 unset.** Slot 1 says mouse button 1, so it is Native. The firmware clicks, the daemon is not involved.
4. **G8 unset.** Slot 1 says key F16, so the daemon types F16 with `SendInput`.
5. **G9 unset, firmware macro in slot 1.** The daemon can't run firmware macros, so `fallback_action` gives `Off` and G9
   does nothing in host mode. The engine reports `ProfileProblem::FirmwareMacroButton` (`engine.rs:559`).
   The window shows "Unchanged" for it (`mouse_defaults` leaves macros out).

## What changed in the code (2026-12-07)

- `ProfileReply.mouse_defaults` (`tavo-ipc/src/types.rs`): model key, then button name (`g7`), then `ButtonAction`, from slot 1.
  Built by `Engine::mouse_defaults()` (`profiles/engine.rs`), filled in `rpc.rs` `profile_get`. `schema/` regenerated.
- Window (`tavo-gui/src/pages/buttons_vm.rs`): `current()` picks the profile's binding, else the slot 1 default.
  `button_title(button, current)` gives "G7, DPI cycle"; callouts use the same text, or "Unchanged" when nothing is known.
- The fake daemon gives G7 = cycle DPI so `run:gui:fake` shows it.

## Right-click menu on a button (2026-12-07)

- **Change binding**: a submenu of the kinds, as the panel's action select.
- **Reset to mouse profile (F16)**: takes this profile's binding away, so the button runs what slot 1 holds (or what
  the parent profile gives, then it reads "Reset to inherited (...)"). Not called "default": it is the mouse's own profile.
- **Reset to factory (DPI shift)**: binds the button to what the mouse shipped with, read from the mouse's ROM profile
  (`factory_defaults` in `profile.get`, from `Device::factory_profile`). Off in the G-Shift layer, for a button whose
  factory action we can't run (G9, the battery indicator), when the ROM can't be read, and when the button already runs it.
- Right-click between buttons: "Reset all to defaults". The header has "Reset to defaults" (takes back every binding the
  profile sets on the mouse, both layers).

## Battery action (2026-12-07)

`ButtonAction::Battery` (written `"battery"`, window label "Battery level") is the firmware's G9 action (special code
`0x0C`, `SpecialAction::BatteryIndicator`). On-board it compiles back to that code. In host mode the daemon runs it:
`DeviceManager::show_battery` reads the battery and shows level 1 to 5 on the DPI lights (LED_CONTROL fn 5, as the DPI level
does) for 2 s, whatever the DPI lights setting says, then shows the stage held at the press again (or gives the lights back
when the setting is off). Level = a fifth of the charge per light; with no learned curve it follows the voltage with made-up
thresholds (`battery_level`). **Not yet tried on the mouse.** G9's factory action is this, so "Reset to factory" now works there.

## Open points

- **Slot 1 is read once** at connect (plus a retry if that read failed). Change slot 1 in G HUB while the daemon runs and the
  daemon keeps the old copy. Not checked: whether only a reconnect refreshes it.
- **Not tested on the real mouse.** "G7 = cycle DPI in slot 1" comes from `protocol.md`, which was captured earlier.
- **Not checked in G HUB:** whether it ever syncs host profile and flash (a "save to onboard memory" option, say).
  Compare G6 and G7 in its onboard-memory view against its host profile to settle it.
- **Reset text** ("Reset to inherited ...") doesn't mention the slot 1 default yet.
- Test failures seen alongside this work, not caused by it as far as known:
  `guards::pages_never_use_kit_components` (`fake/gallery.rs`, `pages/profiles.rs`) and
  `shell::problems::tests::broken_profile_is_read_only_everywhere` (Profiles tab count 5, expected 4).
