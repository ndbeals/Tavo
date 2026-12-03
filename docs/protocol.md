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
| 2 setReportRate | `02` | Report interval in ms: `02` = 500 Hz. Sent before some DPI changes | Confirmed: G HUB is set to 500 Hz |

## Notifications (sw_id 0, from the mouse)

| Index | Payload | Meaning |
|---|---|---|
| 0x0A MOUSE_BUTTON_SPY | `00 MM` = button bitmask, `00 00` = released | G HUB gets every button press in host mode. `01` = left button, `40` = probably the DPI-up button |
| 0x07 COLOR_LED_EFFECTS | `01 0f 9e`, `00 1f 3b`, alternating every ~8 s | Unknown |
