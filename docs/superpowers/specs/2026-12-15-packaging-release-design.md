# Packaging and release: design

**Date:** 2026-12-15 · **Size:** small (copies work from PCPanel-rs and claude-vscode-worktree) · **Status:** draft, waiting for the user's approval. Updated: no Windows ARM64 **(user)**; "Launch Tavo" checkbox **(user)**.

**(user)** marks what the user asked for or picked. Everything else is my call.

## Intent

Tavo is going to other people **(user)**. Round 1 of 3 gives it a license, a Windows MSI, and GitHub
Actions that test it and publish a release with the MSI and a `.zip` of the built files **(user)**.
Round 2 is signing, round 3 is auto-update **(user: both wanted, later)**; each gets its own design.

## Goals

- `LICENSE` holds the AGPL-3.0 text **(user)**; `Cargo.toml`'s `license` becomes `AGPL-3.0-only` (it is `GPL-3.0-only` today).
- `mise run package:msi` builds an unsigned per-machine MSI into `dist/` from a clean checkout plus `mise install`.
- `mise run prepare-release -- <version>` and the Release workflow publish `v<version>` with the MSI, the `.zip`
  and the changelog section, after Test passes on that commit **(user: CI like claude-vscode-worktree)**.
- The workflows' build matrix has the same shape as claude-vscode-worktree's, with one Windows x64 row now, so a
  Linux or macOS row is a few added lines plus a `target` argument for `dist`, once the daemon builds there **(user: that will change soon)**.

## Non-goals

- Mac or Linux installers or archives **(user: not yet)**; Windows ARM64; signing; an updater; a bootstrapper `.exe`.
- Per-user installs, install options, a custom installer look: only the last page's "Launch Tavo" checkbox is new.

## Anti-goals

- An upgrade or uninstall that leaves a running `tavod` (the mouse stays in host mode) or a stale autostart task.
- The installer starting the app elevated, or as the installing admin instead of the signed-in user (wrong profile, admin children). The app starts only if the user ticks "Launch Tavo", and then as the normal desktop user.
- A release that can't be traced to a tested commit, or that overwrites an existing tag.
- Deleting the user's config or profiles on uninstall.

## Constraints

- Agents never install, upgrade or uninstall the MSI, and never run the release workflow; the user does
  (`CLAUDE.md`: nothing touches the real mouse or machine without OK). Agents may run `dist` and `package:msi`.
- The CLI, tray and window still never link `tavo-hidpp` or `tavo-config`; packaging changes no crate dependencies.
- Every tool is pinned in `mise.toml`; `cargo-packager` 0.11.8 downloads WiX 3.11 itself on its first run (same exception as PCPanel-rs).
- Actions in workflows are pinned by commit hash, as in claude-vscode-worktree.

## Approaches

**MSI.** (1) **cargo-packager plus our own `main.wxs`, as PCPanel-rs does. Picked.** One tool, already proven in two
of the user's repos, and its config can grow `deb`, `dmg` and `appimage` sections later. (2) Raw WiX: more control,
a new toolchain. (3) cargo-dist: built for CLI releases, doesn't fit a daemon plus window.

**Release.** (1) **claude-vscode-worktree's `release.yml`, adapted. Picked.** (2) A `tauri-action`-style all-in-one:
wrong ecosystem.

## Design

### Files

| file | what |
|---|---|
| `LICENSE` | AGPL-3.0 text, verbatim from gnu.org |
| `README.md` | short: what Tavo is, install from a release, build from source, license. Ships in the `.zip` |
| `packaging/windows/main.wxs` | PCPanel-rs's template, renamed for Tavo |
| `crates/tavo-gui/Cargo.toml` | `[package.metadata.packager]`: product `Tavo`, identifier `tavo`, binaries `tavo-gui` (main), `tavod`, `tavo-tray`, `tavo`, icon `windows/app-icon.ico` |
| `mise.toml` | `dist`, `package:msi`, `changelog`, `prepare-release`; pins `cargo-packager`, `git-cliff` |
| `mise.ci.toml` | `RUSTC_WRAPPER = ""`, as in claude-vscode-worktree |
| `mise-tasks/prepare-release`, `cliff.toml`, `CHANGELOG.md` | adapted from claude-vscode-worktree |
| `.github/workflows/test.yml`, `release.yml`, `.github/dependabot.yml` | adapted; see below |
| `CLAUDE.md` | new tasks, release steps, and the "agents never install or release" rule |

### MSI behavior

- Installs to `%ProgramFiles%\Tavo`, Start menu shortcut to `tavo-gui.exe`. The GUI starts the daemon itself if it is stopped.
- The last page has a "Launch Tavo" checkbox **(user)**, ticked by default (my call), shown on install and upgrade and never on uninstall. It runs `explorer.exe "[INSTALLDIR]tavo-gui.exe"`, so Explorer starts the window with the signed-in user's normal token, not `msiexec`'s admin one **(my call, to be checked by hand)**. Nothing else in the installer starts Tavo, and an upgrade or uninstall never does.
- Before files change (upgrade and uninstall): `tavo daemon stop` (puts the mouse back in onboard mode), then
  `taskkill /F /IM` for `tavo-tray`, `tavod`, `tavo-gui`, tray first so it can't restart the daemon. Failures are ignored.
- Uninstall only: `tavo daemon autostart off` removes the `tavo` scheduled task, so it doesn't point at a deleted exe.
- Same-version reinstall allowed, older MSI refused, a stable `UpgradeCode` (packager's own UUIDv5 of the main binary's name `tavo-gui`, so nothing to commit; renaming that binary breaks upgrades).
- Config, profiles and logs under the user's app-data folders are left alone.

### Workflows

- **test.yml:** push to `main` and pull requests; `windows-latest` only; the same toolchain cache, `mise run test` as claude-vscode-worktree. It does not run `#[ignore]` hardware tests.
- **release.yml:** `workflow_dispatch` on `main`. `check` (Test passed on this commit, tag is new, CHANGELOG has the version) → `build` matrix with one row, `x86_64-pc-windows-msvc` on `windows-2025` (`mise run dist`, `mise run package:msi`, `tavo.exe --version` matches, zip of the four exes plus `LICENSE` and `README.md`, build attestations for both files, upload) → `release` (`gh release create`, prerelease when the `prerelease` input is set).
- Archive name: `tavo-v<version>-x86_64-pc-windows-msvc.zip`; installer: `Tavo_<version>_x64.msi` (renamed from packager's `tavo-gui_<version>_x64_en-US.msi` by the `package:msi` task). Later rows add `.tar.gz` for non-Windows.
- Windows builds link the C runtime statically, as claude-vscode-worktree does.

### Checks

- Before any release: `mise run package:msi` builds, and a read-only `package:check` script (adapted from oldproject's `msi-info.ps1`) prints the MSI's version, `UpgradeCode` and file list.
- `scripts/test-install.ps1` (adapted from oldproject) for the user to read and run: install, check files, upgrade, uninstall, check that user data survived and `tavod` is gone. The "Launch" checkbox is checked by hand: tick it, then confirm in Task Manager that `tavo-gui.exe` is not elevated. Agents don't run it.
- Versions are `x.y.z` only: cargo-packager 0.11.8 rejects a pre-release suffix for MSI. The first release is `0.1.0`, marked prerelease by a `prerelease` input of the Release workflow, run by the user.

## Left to the builder

- How the `.wxs` deferred actions run under an elevated `msiexec` (impersonation for `autostart off`).
- Which WiX UI set gives a last page with the checkbox and nothing more (PCPanel-rs removed the wizard; this brings back only the exit page), and whether the "Launch" action works when the installing admin differs from the signed-in user.
- Exact `cliff.toml` groups, README wording, and whether `dist` needs a feature flag (the GUI already has `windows_subsystem`).
- Dependabot covers GitHub Actions only (decided): `gpui-kit` and `async-hid` are pinned on purpose.

## Risks

- WiX 3 is end-of-life but is what packager uses.
- Unsigned MSIs trigger SmartScreen warnings until round 2.
- PCPanel-rs's release build and install were never tested; the first Tavo install is the first real test.
