# CLAUDE.md

Guidance for Claude Code (and humans) working in this repo. Update it when conventions change.

## What this is

A Rust replacement for Logitech G HUB, for the G502 LIGHTSPEED mouse first. Design:
`docs/superpowers/specs/2026-12-03-architecture-design.md`; plan: `docs/superpowers/plans/2026-12-03-foundation.md`;
protocol notes: `docs/protocol.md`, `docs/g502-features.md`, `docs/re-workflow.md`.

## Architecture

A headless **daemon** owns the mouse; the **CLI**, the window (**GUI**) and the tray talk to it over IPC.

| crate | kind | role | depends on |
|---|---|---|---|
| `tavo-core` | lib | shared domain types (devices, onboard profiles, settings) | - |
| `tavo-hidpp` | lib | HID++ 2.0 protocol, transport, safety gates, flash writer; `examples/probe` | core |
| `tavo-config` | lib | config files: read, check, patch TOML 1.1 (settings, profiles) | core |
| `tavo-ipc` | lib | daemon<->client contract (JSON-RPC over a per-user named pipe, schema in `schema/`) | core |
| `tavo-daemon` | bin `tavod` | device manager, G HUB guard, profile engine, button engine, RPC server | core, hidpp, config, ipc |
| `tavo-cli` | bin `tavo` | CLI client | core, ipc |
| `tavo-tray` | bin `tavo-tray` | tray icon: open the window, quit the daemon; started by the daemon | ipc |
| `tavo-gui` | bin `tavo-gui` | the window (gpui-kit); feature `fake` swaps the daemon for a made-up one | core, ipc |

Rules:

- Only `tavo-daemon` links `tavo-hidpp` and `tavo-config`. The CLI, the tray and the window link only `tavo-core` and `tavo-ipc`.
- `tavo-gui` reads `themes/*.json` itself, read-only (it only creates the folder); it still never links
  `tavo-config`.
- HID is `async-hid` (pinned `=0.5.3`) on tokio. `hidapi` is only the probe example's dev-dependency.
- CLI flags use `usage-rs` 7 (`#[derive(Cli)]`), not clap.
- Instance `dev` (`TAVO_INSTANCE=dev`) never opens real devices and keeps its pipe and data separate.
- `schema/` is generated: `mise run schema` after changing IPC types.
- Tests never open a real HID device or write flash. Hardware tests are `#[ignore]`.
- `unsafe` is denied. A module that needs it adds `#![allow(unsafe_code)]`, with a `// SAFETY:` comment on every block.
- Checked-in fixtures are hex strings; `captures/` stays out of git.

## Tasks

| `mise run ...` | does |
|---|---|
| `build` / `check` | build / type-check the workspace |
| `test` | nextest (passes with zero tests; skips `#[ignore]` tests) |
| `fmt` / `lint` | rustfmt / clippy |
| `schema` | regenerate `schema/*.json` from the IPC types |
| `run:daemon` / `run:cli` / `run:tray` / `run:gui` | run a binary; args after `--` go to it |
| `run:gui:fake` | the window on the fake daemon (instance dev): no daemon, nothing real |
| `gui:screens` | capture one dev screen of the window beside its design: `-- <id>` |
| `dist` | build the release exes the installer packs (static C runtime) |
| `package:msi` | build the unsigned MSI into `dist/` (runs `dist`; the first run downloads WiX 3.11) |
| `package:check` | list an MSI's version, upgrade code, files, custom actions and dialogs (read-only): `-- <msi>` |
| `changelog` | rebuild `CHANGELOG.md` from git history with git-cliff |
| `prepare-release` | `-- <x.y.z> [--prerelease]`: bump, changelog, commit, **push**, start Release. Humans only |

Probe: `mise exec -- cargo run -p tavo-hidpp --example probe` (opens the real mouse; see below).

## Running it safely

The default instance opens the real mouse. `run:daemon` starts it, and so can CLI commands such as
`devices`, `daemon start` or `daemon restart`. A default-instance window starts the real daemon too. Agents ask
first, or set `TAVO_INSTANCE=dev` for daemon, CLI and window. The window's "Start with Windows" always changes
the default instance's task, whichever instance it runs on.

- G HUB's `lghub_agent.exe` must not be running: the daemon refuses to open the mouse while it is.
- The daemon keeps the mouse in host mode and may run as admin through the `tavo` scheduled task.
- The default-instance daemon also starts the tray (`tavo-tray.exe` next to it, or `TAVO_TRAY_PATH`); the
  tray closes when the daemon stops, and `daemon stop` waits up to 3 s for it. Other instances get a tray only
  with `--tray`: `TAVO_INSTANCE=dev mise run run:daemon -- --tray`.
- `tavo daemon stop` (and any daemon shutdown) still puts the mouse back in onboard mode.
  `tavo daemon restart` stops it and starts it again. An open window never restarts a stopped daemon by itself.
- Never run `#[ignore]` hardware tests, the probe, or the default-instance daemon without the user's OK.
- Agents never install, upgrade or uninstall the MSI, never run `scripts/test-install.ps1` (it needs elevation,
  writes to Program Files, stops every Tavo process and registers the `tavo` task), never run `prepare-release`
  (it commits and pushes) and never start the Release workflow. Building the MSI (`package:msi`) is fine.
- `cargo-packager` is pinned in `mise.toml` and downloads WiX 3.11 itself on first use.
- Hardware tests run one at a time (`mouse-hardware` group in `.config/nextest.toml`), only with
  G HUB closed: `mise exec -- cargo nextest run -p tavo-hidpp --run-ignored only`.
- `run:cli` and `run:daemon` build only their own crate, so run `mise run build` first. Stop the daemon
  before rebuilding (`mise run run:cli -- daemon stop`): Windows locks a running `.exe`.

## Releases

Humans only (see the rule above). `mise run prepare-release -- <x.y.z>` on a clean, up-to-date `main` bumps the
version, rebuilds `CHANGELOG.md`, commits, pushes and starts the Release workflow. Release waits for Test to pass
on that commit, builds the MSI and a `.zip` of the four exes with `LICENSE` and `README.md`, then `gh release
create`s `v<x.y.z>`. The first release is `0.1.0`, started with `--prerelease`.

- Never edit `CHANGELOG.md` by hand; write conventional commit messages instead.
- MSI versions are `x.y.z` only; a prerelease is the workflow's `prerelease` input, not a version suffix.
- The license is AGPL-3.0-only (`LICENSE`).
- The exe icon is `crates/tavo-gui/windows/app-icon.ico`, shared by all four exes and rebuilt from `assets/icon.svg` with
  `scripts/build-icon.ps1` (needs ImageMagick). The installer's `dialog.bmp` and `banner.bmp` come from
  `scripts/installer-art.ps1`; run both after changing the icon or its colours and commit the results.
- `scripts/test-install.ps1` is the user's end-to-end installer test; its header lists two manual "Launch Tavo" checks.

## Testing

Run only the tests you need: `mise exec -- cargo nextest run -p <crate> <filter>`, one cargo command at
a time. Save `mise run lint`, `test` and `build` for one check at the end.

## Git

Never push unless asked. Commit locally only.

## graphify

This project has a knowledge graph at graphify-out/ with god nodes, community structure, and cross-file relationships.

Rules:
- When graphify-out/graph.json exists, run `graphify query "<question>"` before your first grep, search or source-file read for a codebase question, and put this rule in every subagent prompt that explores code. Read raw files only for lines the graph or an earlier read already located. Use `graphify path "<A>" "<B>"` for relationships and `graphify explain "<concept>"` for focused concepts. When the answer is under a Markdown heading, `graphify section "<heading>"` prints that section's text, so the .md need not be opened. These return a scoped subgraph, usually much smaller than GRAPH_REPORT.md or raw grep output.
- If graphify-out/wiki/index.md exists, use it for broad navigation instead of raw source browsing.
- Read graphify-out/GRAPH_REPORT.md only for broad architecture review or when query/path/explain do not surface enough context.
- After modifying code, run `graphify update .` to keep the graph current (AST-only, no API cost).
- A committed graphify-out/graph.json is rewritten whole on every build, so a large diff to it in a pull request is expected. Do not flag it as churn or suggest skipping the graph rebuild or its hooks.

## Mouse safety rules (G502 LIGHTSPEED)

These apply to every command, script and test that talks to the mouse or its receiver.

- **Never send anything to the firmware-update features** (DFU, HID++ feature IDs `0x00C2` and `0x00D0`). They can brick the mouse.
- **Onboard-profile writes (feature `0x8100`) go to flash**, which wears out after a limited number of writes. Prefer host-mode commands while testing, and never run flash writes in a loop.
- **Only one program talks to the mouse at a time.** Quit G HUB fully (tray icon and `lghub_agent.exe`) before running our code, or it will overwrite our changes.

## Designing UI with Stitch

The app's window is designed in Google Stitch through the `stitch` MCP server (user-level). Read
the `stitch-project` skill before any Stitch call: it covers where designs live (`.stitch/`), how
the MCP behaves and the privacy rules (prompts and uploads go to Google, so use made-up sample data
only). The other Stitch skills in `.claude/skills/` come from `google-labs-code/stitch-skills`
(versions in `skills-lock.json`). Stitch's HTML is a reference only: the window is built by hand.
