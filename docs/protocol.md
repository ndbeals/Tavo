# G502 LIGHTSPEED: decoded HID++ calls

Frame: `[report 10|11] [device 01] [feature index] [function<<4 | sw_id] [params…]`. G HUB's sw_id is `0xA`, ours is `0xB`.
Feature indexes are from `docs/g502-features.md`. Source capture: `captures/001-dpi.pcapng` (DPI changes, G HUB in host mode).

## ADJUSTABLE_DPI (0x2201, index 0x0C)

| Function | Params | Meaning | Confidence |
|---|---|---|---|
| 3 setSensorDpi | `[sensor 00] [dpi u16 BE]` | `10 01 0c 3a 00 01 90` = 400 DPI. Reply echoes the function with no data | Confirmed: values 400/1200/2400/2600/2900 are the user's DPI stages, matches libratbag. Replayed from Rust (`cargo run -- dpi 1600`), read back with function 2 getSensorDpi `[00]` → `[00] [dpi u16 BE] …` |

## LED_CONTROL (0x1300, index 0x08): DPI level indicator

| Function | Params | Meaning | Confidence |
|---|---|---|---|
| 5 | `01 00 02 00 NN` | Show DPI level `NN` (1–5) on the DPI LEDs, sent right after each DPI change | Observed only |
| 5 | `01 00 01` | Back to normal, about 3 s later | Observed only |
| 6 | `01 00` | Read state; reply `01 04` | Observed only |

## REPORT_RATE (0x8060, index 0x0B)

| Function | Params | Meaning | Confidence |
|---|---|---|---|
| 0 getReportRateList | | Reply byte 0: bit n set = (n+1) ms supported. G502: `0x8B` → 1000/500/250/125 Hz | Confirmed by our tool, matches libratbag + Solaar |
| 1 getReportRate | | Reply byte 0 = interval in ms | Confirmed by our tool |
| 2 setReportRate | `[ms]` | `02` = 500 Hz. **Rejected with error 0x02 (invalid argument) in onboard mode**; needs host mode | Confirmed: G HUB is set to 500 Hz and sends `02` |

## ONBOARD_PROFILES (0x8100, index 0x09): what G HUB does on startup

Source: `captures/002-ghub-startup.pcapng`. Function numbers match libratbag's `CMD_ONBOARD_PROFILES_*`.

| Function | Params | Seen at startup | Notes |
|---|---|---|---|
| 0 getProfilesDescr | | yes | |
| 1 setOnboardMode | `01` onboard / `02` host | `01` twice while reading, then `02` at the end | Mode switch, not a flash write. G HUB sends it on every start |
| 2 getOnboardMode | | yes | Reply byte 0: 1 = onboard, 2 = host |
| 4 getCurrentProfile | | yes | |
| 5 memoryRead | `[00] [page] [00] [offset]` | 196 times | Reads all profile memory, 16 bytes per call. Read-only. Works in host mode too (hardware test `read_sector_in_host_mode`, 2026-12-03: sector 0 read in full) |
| B getCurrentDpiIndex | | yes | |

After switching to host mode G HUB immediately sends setReportRate(`02`), then sets DPI and LEDs.
With G HUB quit, the mouse is back in onboard mode (1000 Hz, 800 DPI from its saved profile).

## COLOR_LED_EFFECTS (0x8070 v4, index 0x07)

Sources: `captures/002-ghub-startup.pcapng` (discovery), `captures/005-led-fixed-red.pcapng` (G HUB set primary → cyan, yellow, red). Function numbers from libratbag.

| Function | Params | Reply / meaning | Confidence |
|---|---|---|---|
| 0 getInfo | | `02 00 03 00 04`: byte 0 = 2 zones | Observed |
| 1 getZoneInfo | `[zone]` | `[zone] [location u16 BE] [effect count]`: zone 0 = primary (1), zone 1 = logo (2), 4 effects each | Observed, matches libratbag |
| 2 getZoneEffectInfo | `[zone] [index]` | `[zone] [index] [effect id u16 BE] [caps u16] [period u16]`. Both zones: 0 = off (id 0), 1 = fixed (id 1), 2 = cycle (id 3), 3 = breathing (id 0x0A) | Observed |
| 3 setZoneEffect | `[zone] [effect index] [10 effect bytes] [persist]` | Takes the effect's **index**, not its ID (cycle = id 3 but sent as `02`). G HUB sends persist byte (param 12) = `00`, RAM only. libratbag sends `01` (RAM + flash) | Confirmed in captures. Replayed from Rust in onboard mode: `led 0 00ff00` (primary green), `led 1 0000ff` (logo blue) |
| D | `[zone] [?] [?]` | Sent every 4–16 s while idle, alternating zones. Probably effect sync | Guess |

Effect bytes:
- Fixed: `[r] [g] [b] [02]`. G HUB red = `11 01 07 3e 00 01 ff 00 00 02`. Meaning of `02` unknown (libratbag calls this byte "effect"). There is no intensity byte: tavo dims the `rgb` itself for a `fixed` brightness below 100 % (not yet tried on the mouse)
- Cycle: `[00×5] [period ms u16 BE] [intensity %]`. G HUB startup: primary 16000 ms / 40%, logo 8000 ms / 10%

Event 0 (sw_id 0, from the mouse): `[zone] [u16]` every few seconds, e.g. `01 0f 9e`. Probably the cycle position, answered by function D.

## BATTERY_VOLTAGE (0x1001, index 0x06)

| Function | Params | Reply | Confidence |
|---|---|---|---|
| 0 getBatteryInfo | | `[mV u16 BE] [flags]`. Flags: bit 7 = external power, then bits 0–2: 0 charging, 1 full, 2 not charging. Bit 5 = critical | Confirmed by our tool (4126 mV, flags 00). Flag bits from the Linux kernel |

Event 0 (sw_id 0) has the same layout (kernel: `EVENT_BATTERY_VOLTAGE_STATUS_BROADCAST`).

The mouse only reports voltage. G HUB turns it into a percentage with its power model,
`C:\ProgramData\LGHUB\depots\<id>\g502_wireless\battery.xml` (device PID `0x407F`):
- `<discharge>`: rows of minutes, volts, mWh used so far. Our tool: percent = 1 − (mWh used at this voltage / total mWh). Roughly confirmed: our 96% vs G HUB's 95% about an hour later (not the same moment)
- `<charging>`: volts → percent while charging
- `<blocks>`: power draw (mW) per part: sensor, MCU, each report rate (1 ms = 8.16 mW … 8 ms = 2.23 mW), and each lighting effect. Probably used for G HUB's "time remaining" estimate

## Onboard profiles in flash: how G HUB changes DPI in onboard mode

Source: `captures/003-onboard-profile-save.pcapng` (onboard memory mode on, "save profile to mouse").
G HUB can't change one DPI value in onboard mode. Saving a profile **rewrites whole flash sectors**:

| Function | Params | Meaning |
|---|---|---|
| 6 memoryAddrWrite | `[sector u16 BE] [offset u16 BE] [length u16 BE]` | Start a write. Seen: `00 01 00 00 00 ff` = sector 1, offset 0, 255 bytes |
| 7 memoryWrite | 16 data bytes | 16 frames per sector |
| 8 memoryWriteEnd | | Commit the sector |
| C setCurrentDpiIndex | `[stage]` | `04` = 5th stage, sent after the profiles |

One save wrote **7 sectors**: 0 (directory), 1 (your profile), 2–5 (factory-default profiles, overwritten), 6 (all `FF`).
Every sector ends with a 2-byte CRC at offset 253: CRC-16/CCITT, seed `FFFF`, stored big-endian (libratbag `hidpp_crc_ccitt`). Confirmed: `cargo run -- profile` reads sector 1 back with a matching CRC.

Sector 0 (directory): 4 bytes per profile, `[sector u16 BE] [enabled] [FF]`: `00 01 01 FF` = sector 1 enabled; 2–5 present but disabled.

Profile sector layout, matching libratbag's `hidpp20_internal_profile`:

| Offset | Bytes | Field | Your profile 1 |
|---|---|---|---|
| 0 | 1 | report interval, ms | `02` = 500 Hz |
| 1 | 1 | default DPI stage (0-based) | `04` |
| 2 | 1 | DPI-shift (sniper) stage | `00` |
| 3 | 10 | 5 DPI stages, u16 **little-endian** | 400 / 1200 / 2400 / 2600 / 2900 |
| 32 | 64 | 16 button bindings, 4 bytes each; binding n = button G(n+1). See "Button bindings" below | `80 01 00 01` = mouse button 1, … |
| 160 | 48 | profile name, UTF-16LE | `PROFILE_NAME_DEFAULT` |
| 208 | … | LED settings | not decoded |
| 253 | 2 | CRC | |

Factory profiles 2–5: 1000 Hz, stages 400 / 800 / 1600 / 3200 / 6400.

### Button bindings (4 bytes, libratbag `union hidpp20_button_binding`)

| Bytes | Meaning |
|---|---|
| `80 01 [mask u16 BE]` | Mouse button; bit n = button n+1 |
| `80 02 [mods] [key]` | Keyboard key, HID usage; mods = HID modifier bits (1 Ctrl, 2 Shift, 4 Alt, 8 Win) |
| `80 03 [usage u16 BE]` | Consumer control (media keys) |
| `90 [code] 00 [profile]` | Special: 1 tilt left, 2 tilt right, 3 next DPI, 4 prev DPI, 5 cycle DPI, 6 default DPI, 7 DPI shift, 8–A profile next/prev/cycle, B G-shift, C battery indicator, … 11 scroll up |
| `0S SS [offset u16 BE]` | Run macro at sector `SSS` (12 bits), offset (Solaar `ButtonBehavior.MACRO_EXECUTE`) |
| `1S SS [offset u16 BE]` | **Stop** that macro (Solaar `MACRO_STOP`). Confirmed: G8 = `10 06 00 00` stops the `03` macro on G9 |
| `2…` | Stop all macros (Solaar `MACRO_STOP_ALL`). Untested |
| `FF …` | Disabled / unused |

| Button | Factory (sector 2) | User profile (sector 1) |
|---|---|---|
| G1–G5 | mouse buttons 1–5 | same |
| G6 | DPI shift (sniper) | key F16 |
| G7 | previous DPI | cycle DPI |
| G8 | next DPI | key F16 |
| G9 | battery indicator | macro at sector 6 (sector is all `FF` = empty) |
| G10 / G11 | tilt right / tilt left | same |

**ROM profile (read-only, 2026-12-07, G502 LIGHTSPEED, G HUB closed, nothing written):** `memoryRead` of sector `0x0101` returns the
factory profile: 1000 Hz, stages 400/800/1600/3200/6400, G1-G5 mouse buttons 1-5, G6 DPI shift, G7 previous DPI, G8 next DPI, G9
battery indicator, G10 tilt right, G11 tilt left, name empty. Its CRC does not match. Sector `0x0100` returns bytes that are
no profile, and `0x0102` is refused (HID++ error 0x02), so there is one ROM profile. The daemon reads `0x0101` once on connect for
"Reset to factory". Other models are unverified: if `0x0101` is refused the factory buttons are simply absent.

G6 = sniper, G7/G8 = DPI down/up and G10/G11 = tilt match the factory roles, which is how binding n = G(n+1) was worked out.
Confirmed: the user profile column matches G HUB's on-board profile view (G6 F16, G7 cycle DPI, G8 F16, G9 macro). G HUB's desktop/host profile is separate (there G6 is DPI shift). G HUB shows G9 as a left-click repeat macro, but sector 6 was written as all `FF`: the user changed the profile in G HUB after that save, so the flash is out of date. Why it's empty: Logitech says only "No Repeat" macros work in on-board memory (https://support.logi.com/hc/en-au/articles/22102343233943); repeat-while-held, toggle and sequence macros don't. G HUB still writes the macro binding but leaves the macro sector blank (`FF` = END), so G9 probably does nothing on-board.

The flash format itself does support macros (libratbag `hidpp20.h`): opcodes `01` wait for release, `02` repeat while pressed, `03` repeat until cancelled, `40` delay (u16), `41`/`42` mouse button down/up, `43`/`44` key press/release, `45`/`46` consumer down/up, `60` jump, `FF` end. **Confirmed: `02` repeat-while-pressed works on-board**, which G HUB won't write. `cargo run -- macro-write 6 43000440003244000440003202FF` (press a, 50 ms, release a, 50 ms, `02`, `FF`) made G9 type `aaaa…` while held and stop on release, with G HUB closed. So `02` at the end = "jump back to the start while the button is still held".

**`03` repeat-until-cancelled: loops forever.** Same macro ending in `03` started on a tap and kept typing after release. Pressing G9 again, left click and other buttons did **not** stop it; only switching the mouse off and on did. What "cancel" means is undocumented: libratbag only defines `03` (issue #1153: repeat "not supported"), and Solaar has no macro support. **Confirmed: the cancel is a second button bound to MACRO_STOP** (`1S SS [offset]`, behavior nibble from Solaar) pointing at the same macro. Test: G9 = `03` macro, G8 = `10 06 00 00` (`cargo run -- bind G8 10060000`); tap G9 starts endless typing, G8 stops it. Re-pressing the start button does not. `2…` (MACRO_STOP_ALL) untested. Don't put `03` on a button without a stop binding. G9 was put back to the `02` macro afterwards. Opcode lengths: `00`–`1F` 1 byte, `40`–`5F` 3 bytes (args big-endian), `FF` end.

### Macros in host mode

The mouse doesn't run them. G HUB does:
- In host mode G HUB starts MOUSE_BUTTON_SPY (0x8110, index 0x0A). The mouse then reports every button press to G HUB as an event (`00 MM` bitmask, capture 001)
- 0x8110 functions, from captures 002/003 and confirmed with `cargo run -- spy`:

| Function | Params | Reply | Meaning |
|---|---|---|---|
| 0 | | `0B` | Button count: 11 (G1–G11) |
| 3 | | `01 02 03 04 05 06 07 08 09 0A 0B` | Current remap table, one entry per button (the mouse's own state, H1). A shorter write zeroes the rest |
| 4 | `01 02 03 04 05` | | Set remap table, RAM only. Entry n = what G(n) does natively: `01`–`05` mouse buttons 1–5, `00` = software only (spy events still arrive). Capture 002 showed G HUB writing 5 bytes |
| 1 | | | Start spy. G HUB sends it right after setOnboardMode(host). **Read fn 3 first**: without it the mouse sent no button events to tavod (2026-12-03 end-to-end run); with fn 3 then fn 1 every press arrived |
| 2 | | | Stop spy. G HUB sends it before setOnboardMode(onboard) |

- Spy events: `[mask u16 BE]`, bit n = G(n+1), `00 00` = all released. Our tool saw G1, G4–G9 press/release in host mode
- Left click still clicks normally while spying: a table entry keeps its button native, and spy events arrive either way (H1)
- Not tested: whether spy works in onboard mode
- G HUB then types the macro itself through its virtual keyboard driver (`LGHUBDEVICE\VID_046D&PID_C232`, "Logitech G HUB Virtual Keyboard" in Device Manager)

That's why repeat/toggle macros only work while G HUB runs. `tavod` now runs them itself in host mode (button engine over the same spy events).

- setCurrentProfile / getCurrentProfile (0x8100 fn 3 / fn 4), probe check 2026-12-05:
  - In onboard mode, getCurrentProfile returned `00 01` (slot 1) and setCurrentProfile `[00 01]` succeeded.
  - In host mode, getCurrentProfile returned `00 00` (no slot) and setCurrentProfile `[00 01]` failed with HID++ error 0x02 (invalid argument).
  - So the slot can only be selected in onboard mode. The daemon goes to onboard mode first and then selects the slot, both when switching to an on-board profile and at shutdown. The spec's order (slot, then mode) was wrong.

- Which project 3 commands touch flash (2026-12-05):

  | Command | Sent when | Flash? |
  |---|---|---|
  | memoryRead (0x8100 fn 5) | connect, reconnect, after a save; results cached | No. Reads don't wear flash (microcontroller flash is NOR; Logitech's exact chip unverified) |
  | setOnboardMode (fn 1) | connect, shutdown, on-board switches | No: the mouse forgets host mode when switched off (H5) |
  | spy remap table (0x8110 fn 4) | connect, profile switches, shutdown | No: RAM (H1) |
  | setCurrentProfile (fn 3) | only when an on-board profile becomes or stops being active, at shutdown after one, or when a crash left the mouse on another slot | Unknown. The mouse's own profile button sends the same command |
  | memoryWrite (fn 6/7/8) | only `tavo profile save` | Yes, once per sector, with a backup first |

### Hardware checks (project 3)

Results:
- H1 (remap table, RAM), 2026-12-04, probe `remap` command (temporary, removed after):
  - getProfilesDescr: `01 03 01 05 01 0B 10 00 FF 0A 04`: byte 5 = 11 buttons, byte 6 = 16 sectors, sector size 255.
  - The table before the run was `01`…`0B` (11 entries, not `01`…`05`), so shutdown now writes `01`…`0B`.
  - G4 = `00` (`01 02 03 00 05`): Back no longer went back in the browser, and the spy still reported G4. **`00` makes a button software-only.**
  - `02 01 03 04 05`: left button opened the context menu. **Swaps are native.**
  - An 11-entry write was accepted and read back. Writing `01`…`0B` restored the original. A 5-byte write zeroes entries 6–16.
  - So G1–G5 can leave the table: the spec's G1–G5 fallback isn't needed.
- H2 (admin daemon + normal CLI, SendInput into an admin window): pending (run with the user)
- H3 (tilt as G10/G11), 2026-12-04, probe `spy`: **confirmed.** Tilting the wheel left and right in host mode arrives as spy events G10 and G11 (one press and release per tilt, about 100–500 ms long).
- H4 (first real `tavo profile save default`), 2026-12-05: **confirmed.** Test profile: G9 = once macro `text "hi"`, G6 = G-Shift, G-Shift+G4 = `ctrl+v`. The save wrote sectors 6 (macro) and 1 (slot 1); the directory was unchanged because slots 2–5 were already disabled. Backups went to `%LOCALAPPDATA%\tavo\data\backups`. Re-reading the mouse afterwards gave status "saved". With the daemon stopped (onboard mode), G9 typed "hi" and G6+G4 pasted, while left, right and tilt worked as before.
  - Proven: the G-Shift area is at offset 96, `text` compiles through the US layout, and a run-macro binding at offset 0 works.
  - Still unproven: macro offsets above 0 (two macros sharing a sector).
- H5 (receiver device-connection report `10 01 41 PP FF ..`, link down = bit 6 of FF), 2026-12-04/05: **confirmed.** Switching the mouse off logs `link changed up=false` within about 1 s, and switching it on logs `up=true` (5 power cycles over two runs). After reconnect the daemon re-takes host mode and spy events keep arriving.
  - Bug found and fixed (`250b9cf`): the first slot-1 read right after reconnect can time out (seen once, 3 s after link-up), and it wasn't retried, so G6–G11 went dead. Now unknown buttons keep their factory remap entry and the read is retried every 5 s.
  - Unexplained, seen once: in the admin (scheduled-task) run, tilt worked right after the reconnect but not about 10–40 s later. Not reproduced in 3 power cycles of a non-admin debug run, where spy events kept arriving the whole time. If it happens again, keep `tavod.log` and note the time.

Note: `setSensorDpi` (0x2201 function 3) **does** work in onboard mode (our tool: 800 → 1600). It's temporary and writes no flash.

## Notifications (sw_id 0, from the mouse)

| Index | Payload | Meaning |
|---|---|---|
| 0x0A MOUSE_BUTTON_SPY | `00 MM` = button bitmask, `00 00` = released | G HUB gets every button press in host mode. `01` = left button, `40` = probably the DPI-up button |
| 0x07 COLOR_LED_EFFECTS | `01 0f 9e`, `00 1f 3b`, alternating every ~8 s | Unknown |
| Short report, sub-id 0x41 (from the receiver, HID++ 1.0) | `PP FF ..`: PP protocol, FF bit 6 = link down | Device connection. Unverified on hardware (H5). tavod releases held keys on link down and sends host setup again on link up |
