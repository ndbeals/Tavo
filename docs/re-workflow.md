# Reverse-engineering workflow: G HUB ↔ G502

## What this machine has (checked 2026-12-02)

| Thing | Value |
|---|---|
| Mouse link | LIGHTSPEED receiver, USB `046D:C539` (G502 LIGHTSPEED, paired as device index 1, probably) |
| HID++ interface | `MI_02`, vendor-defined collections COL01/COL02/COL03 (most likely short `0x10`, long `0x11`, DJ `0x20`) |
| G HUB | release 2026.8.1032158 (build 894862; read it from `C:\ProgramData\LGHUB\current.json`). `lghub_agent.exe` talks to the hardware and listens on `127.0.0.1:9010` (WebSocket to the UI) |
| Wireshark | 5 + USBPcap, capturing works without admin |
| Capture setup | Interface `USBPcap1`; receiver is USB device `12` (changes if replugged; it's the composite device with 3 interfaces). HID++ from the mouse arrives on endpoint `0x83`. Wireshark 5 field: `usbhid.data`. Filter: `usb.device_address == 12 && usbhid.data` |
| Device data | `C:\ProgramData\LGHUB\depots\<id>\g502_wireless\`: button slot IDs and default configs (names only, no protocol) |

## What we're reverse engineering

G HUB talks to the mouse over **HID++ 2.0**, Logitech's feature-based protocol. Most of it is already public:

- Solaar: `lib/logitech_receiver/hidpp20.py`, `hidpp20_constants.py` (feature IDs, receiver handling)
- libratbag: `src/hidpp20.c` (onboard profiles 0x8100, DPI 0x2201, report rate 0x8060, RGB 0x8070/0x8071)
- Linux kernel: `drivers/hid/hid-logitech-hidpp.c`

So the work is mostly **confirming and filling gaps** on this one mouse, not decoding from scratch.

Frame layout: `[report_id 0x10|0x11] [device_index] [feature_index] [function<<4 | sw_id] [params...]`.
`feature_index` is different on each device, so you first need the mouse's own index→feature table (step 1).
A reply with `feature_index 0xFF` (or `0x8F` in HID++ 1.0) is an error.

## The loop

1. **Ask the mouse what it supports (ground truth).** Run `mise exec -- cargo run -p tavo-hidpp --example probe` (Rust + the `hidapi` crate, G HUB quit): it opens usage page `0xFF00` on `046D:C539`,
   call IRoot (0x0000) getProtocolVersion, then IFeatureSet (0x0001) to list every feature index → feature ID.
   Save the table to `docs/g502-features.md`. No sniffing needed.
2. **Watch G HUB do one thing.** USBPcap + Wireshark on the receiver's USB device. Change **one** setting in G HUB
   (e.g. DPI 800→1600), stop the capture, save it as `captures/NNN-dpi-800-to-1600.pcapng`.
3. **Decode it.** Export with `tshark`, look up each `feature_index` in the step 1 table, and name the function.
   Diff two captures that differ in only one value to find which byte holds it.
4. **Replay it from Rust.** Quit G HUB first (it overwrites your changes), send the same frames, confirm the mouse changes.
   Use a different `sw_id` from G HUB's so our frames are easy to pick out in captures.
5. **Write it down.** One entry per feature/function in `docs/protocol.md`: bytes, meaning, which capture proves it.

Repeat 2–5 for each feature: DPI, report rate, button remap, RGB, onboard profiles, battery.

## Fallbacks

- **Frida on `lghub_agent.exe`** (hook `WriteFile`/`ReadFile`/`HidD_SetOutputReport`): if USBPcap misses something,
  or to see which code path sent a frame.
- **The WebSocket on :9010**: shows what the UI asks the agent for, in G HUB's own names. Good for naming captures.
  Not needed to talk to the mouse.

## Safety rules

- Never send anything to the firmware-update features (DFU, 0x00C2 / 0x00D0). They can brick the mouse.
- Onboard-profile writes (0x8100) go to flash, which wears out after a limited number of writes. Prefer host-mode
  commands while testing, and don't run flash writes in a loop.
- Only one program should talk to the mouse at a time: quit G HUB (including the tray icon/agent) before running our code.
