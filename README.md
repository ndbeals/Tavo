# Tavo

A replacement for Logitech G HUB, written in Rust. It supports the G502 LIGHTSPEED mouse first, and runs on Windows only today.

A background daemon (`tavod`) owns the mouse. The command line (`tavo`), the window (`tavo-gui`) and the tray icon talk to it.

## Features

Everything below is in the window (`tavo-gui`). The screenshots use made-up sample data from the fake daemon.

### Buttons

Remap every button of the G502, with a separate G-Shift layer. Each binding is tagged **native** (stored on the mouse, works without Tavo) or **software** (done by the daemon). "Test buttons" shows what the mouse reports.

![Buttons](docs/screenshots/buttons.png)

### DPI and report rate

Up to five DPI stages with a default stage, plus a DPI-shift button. Report rate is 125, 250, 500 or 1000 Hz.

![DPI and report rate](docs/screenshots/dpi.png)

### Lighting

Colour, effect, period and brightness for the logo and the DPI indicator, with a live preview on the mouse drawing. Optionally turns the lights off when the PC is locked or asleep.

![Lighting](docs/screenshots/lighting.png)

### Macros

Key, delay and click steps, with repeat-while-held, toggle, sequence and text modes. A macro that fits on the mouse runs there; the window says so.

![Macros](docs/screenshots/macros.png)

### Profiles

Profiles switch by themselves when a chosen app is in focus or running, and can pin one by hand. A profile inherits from a parent and only stores what it changes, so the window shows each setting's source and lets you reset it to the inherited value.

![Profiles](docs/screenshots/profiles.png)

### Also

- **Command line:** `tavo devices`, `dpi`, `rate`, `mode`, `led`, `battery`, `profile`, `config` (check, undo, redo) and `daemon`. Run `tavo --help` for the rest.
- **Config files:** TOML, checked on load and backed up on a timer. Settings has the restore list.
- **Tray icon:** open the window or quit the daemon.
- **G HUB guard:** the daemon won't open the mouse while G HUB is running, and can quit it for you.
- **Themes:** pick one in Settings, or add your own `.json` file through "Open themes folder".

## Install

1. Download the `.msi` (installer) or the `.zip` (the four programs, no installer) from the Releases page.
2. Quit G HUB fully first, including its tray icon. Only one program can talk to the mouse at a time.
3. Run the `.msi`. The installs are unsigned, so Windows SmartScreen warns: choose "More info", then "Run anyway".

## Build

You need Windows, the Visual Studio C++ build tools and [mise](https://mise.jdx.dev).

```
mise install
mise run build
```

## License

AGPL-3.0-only. See `LICENSE`.
