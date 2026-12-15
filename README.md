# Tavo

A replacement for Logitech G HUB, written in Rust. It supports the G502 LIGHTSPEED mouse first, and runs on Windows only today.

A background daemon (`tavod`) owns the mouse. The command line (`tavo`), the window (`tavo-gui`) and the tray icon talk to it.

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
