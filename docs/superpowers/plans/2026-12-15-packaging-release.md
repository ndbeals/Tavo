# Packaging and Release Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** An AGPL-3.0 license, an unsigned Windows MSI built by `mise run package:msi`, and GitHub Actions that test Tavo and publish a release with the MSI and a `.zip` of the built files.

**Architecture:** `cargo-packager` 0.11.8 builds the MSI from `[package.metadata.packager]` in `crates/tavo-gui/Cargo.toml` and our own WiX template `packaging/windows/main.wxs` (a copy of PCPanel-rs's, adapted). `.github/workflows/test.yml` and `release.yml` are claude-vscode-worktree's, cut to one Windows x64 row. `prepare-release` and `git-cliff` bump the version and write `CHANGELOG.md`.

**Tech Stack:** mise, cargo-packager 0.11.8 (WiX 3.11, downloaded by packager), git-cliff 2.14.2, GitHub Actions, PowerShell 5.1 for the check scripts.

**Spec:** `docs/superpowers/specs/2026-12-15-packaging-release-design.md`

## Global Constraints

- License `AGPL-3.0-only`; `LICENSE` is the text from https://www.gnu.org/licenses/agpl-3.0.txt, unchanged.
- MSI: unsigned, per-machine, `%ProgramFiles%\Tavo`, product `Tavo`, identifier `tavo`, publisher `Tavo`, x64 only, no ARM64.
- Packed files: `tavo-gui.exe` (main), `tavod.exe`, `tavo-tray.exe`, `tavo.exe`. Icon: `crates/tavo-gui/windows/app-icon.ico`.
- Release names: `tavo-v<version>-x86_64-pc-windows-msvc.zip` and `tavo-v<version>-x86_64.msi`.
- The installer starts Tavo only through the "Launch Tavo" checkbox on its last page, with `explorer.exe "[INSTALLDIR]tavo-gui.exe"`. Silent installs (`/qn`) never start it.
- Upgrade and uninstall: `tavo.exe daemon stop`, then `taskkill /F /IM tavo-tray.exe /IM tavod.exe /IM tavo-gui.exe` (tray first in the list); failures are ignored. Uninstall only: `tavo.exe daemon autostart off`. User data in app-data folders is never deleted.
- Windows builds link the C runtime statically (`-C target-feature=+crt-static`).
- Versions are `x.y.z` only. cargo-packager 0.11.8 rejects a pre-release such as `0.1.0-rc.1` for MSI (its `convert_version` accepts only a numeric one). A prerelease is chosen by a `prerelease` input of the Release workflow, not by the version.
- Every tool is pinned in `mise.toml`; actions in workflows are pinned by commit hash (copy the hashes from claude-vscode-worktree's workflows).
- **Agents never run:** `scripts/test-install.ps1`, `msiexec` on our MSI, `prepare-release`, the Release workflow, any `git push`. Agents may run `dist`, `package:msi`, `package:check`, `changelog`.
- No crate dependency changes; no `unsafe`.
- Run cargo commands one at a time. Commit locally only; never push.

## Review Focus

1. **Silent install** (`msiexec /qn`): the exit page never shows, so Tavo must not start. Check: `test-install.ps1` asserts no `tavo*` process after its silent install.
2. **Uninstall with no autostart task** (the user never turned it on): `tavo.exe daemon autostart off` must not fail the uninstall. Check: the action has `Return="ignore"`, asserted by `package:check`'s CustomAction listing; `test-install.ps1` uninstalls without a task.
3. **Upgrade while `tavod` runs**: files must be replaced and the old process gone. Check: `test-install.ps1` starts `tavod.exe` on instance `dev` (never opens the mouse) before upgrading.
4. **Same files, same identity**: rebuilding gives the same `UpgradeCode`, or upgrades break. Check: Task 2 builds twice and compares.
5. **A release can't ship the wrong thing**: archive missing an exe, a stale `dist/` MSI, or a version that isn't `x.y.z`. Check: Task 5's workflow steps assert the zip's file list and a single MSI; `prepare-release` rejects other versions.

---

### Task 1: License, README, spec corrections

**Files:**
- Create: `LICENSE`, `README.md`
- Modify: `Cargo.toml:9` (`license`), `docs/superpowers/specs/2026-12-15-packaging-release-design.md`, `docs/superpowers/specs/2026-12-03-architecture-design.md:56`

**Interfaces:**
- Produces: `LICENSE` and `README.md` at the repo root; both go in the release zip (Task 5).

- [ ] **Step 1: Download the license.** `curl -fsSL https://www.gnu.org/licenses/agpl-3.0.txt -o LICENSE`. Check: the file starts with `                    GNU AFFERO GENERAL PUBLIC LICENSE` and `Version 3, 19 November 2007`, and is about 661 lines.
- [ ] **Step 2: Set the workspace license.** In `Cargo.toml`, `license = "AGPL-3.0-only"`. Update line 56 of the architecture spec to say AGPL-3.0-only (user, 2026-12-15) instead of GPL.
- [ ] **Step 3: Verify.** Run `mise exec -- cargo metadata --no-deps --format-version 1` and check every package's `license` is `AGPL-3.0-only`. Expected: no `GPL-3.0-only` left (`grep -rn "GPL-3.0-only" Cargo.toml crates` finds nothing).
- [ ] **Step 4: Write `README.md`**, under 60 lines, with these sections: what Tavo is (replacement for Logitech G HUB, G502 LIGHTSPEED first, Windows only today); **Install** (download the `.msi` or the `.zip` from the Releases page; unsigned, so SmartScreen warns; quit G HUB first); **Build** (`mise install`, `mise run build`; Visual Studio C++ build tools); **License** (AGPL-3.0-only, see `LICENSE`). No personal details.
- [ ] **Step 5: Correct the spec.** In `2026-12-15-packaging-release-design.md`: (a) the matrix line says adding a row needs a few lines plus a `target` argument for `dist`, not one line; (b) versions are `x.y.z` only, and the first release is `0.1.0` marked prerelease by a Release workflow input (replace the "`0.1.0-rc.1`" line, and the "prerelease when the version has `-`" text); (c) the `UpgradeCode` is packager's own stable UUIDv5 of the identifier, not a committed GUID; (d) the Launch checkbox shows on install and upgrade, never on uninstall, and only a ticked box starts the app; (e) Dependabot covers GitHub Actions only, because `gpui-kit` and `async-hid` are pinned on purpose.
- [ ] **Step 6: Commit** `LICENSE README.md Cargo.toml Cargo.lock docs/superpowers` as `chore: AGPL-3.0 license and a README` (also adds the spec and this plan).

---

### Task 2: Release build and the MSI

**Files:**
- Create: `packaging/windows/main.wxs`
- Modify: `mise.toml`, `crates/tavo-gui/Cargo.toml`, `.gitignore`

**Interfaces:**
- Consumes: `LICENSE` (not packed into the MSI).
- Produces: mise tasks `dist` (no args; writes `target/release/{tavo-gui,tavod,tavo-tray,tavo}.exe`) and `package:msi` (runs `dist` through packager's `before-packaging-command`, writes one `dist/*.msi`). Task 3's scripts and Task 5's workflow call both.

- [ ] **Step 1: Pin the tools.** In `mise.toml` add `"cargo:cargo-packager" = "0.11.8"` with the PCPanel-rs comment (built from source, downloads WiX 3.11 itself on first MSI build, so WiX isn't pinned here). Add `/dist/` to `.gitignore` with a one-line comment.
- [ ] **Step 2: Add `dist` and `package:msi`** to `mise.toml` after `run:gui:fake`. `dist`: `cargo build --release --locked -p tavo-gui -p tavo-daemon -p tavo-tray -p tavo-cli`, with `env = { CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS = "-C target-feature=+crt-static" }` and a comment saying users then don't need the Visual C++ runtime. `package:msi`: `cargo packager --release --formats wix`. Descriptions as in PCPanel-rs.
- [ ] **Step 3: Packager metadata.** In `crates/tavo-gui/Cargo.toml` add `[package.metadata.packager]` copied from `../PCPanel-rs/crates/pcpanel-gui/Cargo.toml:15-33` with: `product-name = "Tavo"`, `identifier = "tavo"`, `publisher = "Tavo"`, `formats = ["wix"]`, `out-dir = "../../dist"`, `icons = ["windows/app-icon.ico"]`, `before-packaging-command = "mise run dist"`, `binaries-dir = "../../target/release"`, binaries `tavo-gui` (main), `tavod`, `tavo-tray`, `tavo`; and `[package.metadata.packager.wix] template = "../../packaging/windows/main.wxs"`.
- [ ] **Step 4: Write `packaging/windows/main.wxs`.** Start from `../PCPanel-rs/packaging/windows/main.wxs`; the stock template is `~/.cargo/registry/src/*/cargo-packager-0.11.8/src/package/wix/main.wxs`. Changes from PCPanel-rs, in this order:
  1. Header comment names Tavo and what differs from packager's stock template.
  2. Custom actions (all `Return="ignore"`): `StopDaemon` runs `"[INSTALLDIR]tavo.exe" daemon stop`; `KillApp` runs `taskkill.exe /F /IM tavo-tray.exe /IM tavod.exe /IM tavo-gui.exe`; `RemoveAutostart` (deferred, impersonated) runs `"[INSTALLDIR]tavo.exe" daemon autostart off`. Sequencing as in PCPanel-rs.
  3. A minimal UI: no welcome, license or directory page; only progress and the exit page. The exit page has the checkbox text `Launch Tavo`, `WIXUI_EXITDIALOGOPTIONALCHECKBOX` = 1, shown on install and upgrade and not on uninstall (`NOT REMOVE`). Its `Publish ... Event="DoAction" Value="LaunchApp"` fires when the box is ticked and `NOT Installed`. Choose the WiX UI pieces that give exactly this (`WixUI_Common` plus a hand-written `<UI>` with `ExitDialog`/`ProgressDlg`, or a stock set you trim). Packager passes `WixUIExtension` already.
  4. `LaunchApp`: `Directory="TARGETDIR" ExeCommand="explorer.exe &quot;[INSTALLDIR]tavo-gui.exe&quot;" Return="asyncNoWait" Impersonate="yes"`. Explorer starts the window with the signed-in user's normal token, not msiexec's admin one.
  5. Keep PCPanel-rs's stable-GUID extra-binary components, the Start menu shortcut to `[!Path]`, `MajorUpgrade` with downgrade refused and same-version allowed, and `ARPINSTALLLOCATION`.
- [ ] **Step 5: Build.** Run `mise install` then `mise run package:msi`. Expected: exit 0 and exactly one new `dist/*.msi` (the first run downloads WiX 3.11 and takes minutes). If the release build fails on `crt-static` (GPUI or a build script needs the dynamic runtime), stop and report; don't drop the flag silently.
- [ ] **Step 6: Build twice.** Run `mise run package:msi` again and check the MSI's `UpgradeCode` is identical (use Task 3's `package:check` when it exists, or `scripts/msi-info.ps1` copied from oldproject; if this task runs first, do this step after Task 3).
- [ ] **Step 7: Commit** `mise.toml crates/tavo-gui/Cargo.toml packaging .gitignore` as `feat: build a Windows MSI with cargo-packager`.

---

### Task 3: MSI inspection and install test scripts

**Files:**
- Create: `scripts/msi-info.ps1`, `scripts/test-install.ps1`
- Modify: `mise.toml` (`package:check`)

**Interfaces:**
- Consumes: `dist/*.msi` from Task 2.
- Produces: `mise run package:check [-- <msi>]` (read-only) and the user-run `scripts/test-install.ps1 -Msi <path> -NewerMsi <path>`.

- [ ] **Step 1: `scripts/msi-info.ps1`.** Copy `../oldproject/scripts/msi-info.ps1` and add three listings: `SELECT Action, Type FROM CustomAction`, `SELECT Dialog FROM Dialog` and `SELECT Property, Value FROM Property WHERE Property='WIXUI_EXITDIALOGOPTIONALCHECKBOX'`. Add task `package:check` to `mise.toml`: `powershell -NoProfile -ExecutionPolicy Bypass -File scripts/msi-info.ps1`.
- [ ] **Step 2: Run it** on the MSI from Task 2. Expected: ProductName `Tavo`; ProductVersion `0.1.0`; four `.exe` files; custom actions `StopDaemon`, `KillApp`, `RemoveAutostart`, `LaunchApp`; a `Dialog` list with `ExitDialog` and no `WelcomeDlg`/`InstallDirDlg`/`LicenseAgreementDlg`. If the list differs, fix `main.wxs` (Task 2 step 4) and rebuild.
- [ ] **Step 3: `scripts/test-install.ps1`.** Copy `../oldproject/scripts/test-install.ps1` (elevated-only, own transcript log, marker files in the user-data folders, cleanup in `finally`, the refused-downgrade control) and change:
  - Product `Tavo`, install dir `%ProgramFiles%\Tavo`, parameters `-Msi`, `-NewerMsi`, `-Version`, `-NewerVersion`; the older and newer MSIs are the same build at two versions (the script's header says how to build the newer: bump `[workspace.package] version` temporarily, run `mise run package:msi`, copy the file, revert the version).
  - Data folders: the parents of `%APPDATA%\tavo` and `%LOCALAPPDATA%\tavo`, used only for the markers.
  - Refuse to run if a `tavo` scheduled task, a `tavod`/`tavo-tray`/`tavo-gui` process, or an installed Tavo already exists.
  - After the silent install (`/qn`): the four exes exist, the version matches, and **no `tavo*` process runs** (Review Focus 1).
  - Before the upgrade: start `tavod.exe` with `TAVO_INSTANCE=dev` (it never opens the mouse), then upgrade; the old process is gone and the files are the new version (Review Focus 3).
  - Before the final uninstall: run `tavo.exe daemon autostart on`, check task `tavo` exists, uninstall, check the task and the folder are gone. Run a second install and uninstall with no task to check Review Focus 2. Remove task `tavo` in the cleanup if it is still there.
  - Drop oldproject's two-task, `--autostart` and "app runs after install" checks.
  - The script never starts `tavod` on the default instance.
- [ ] **Step 4: Parse-check both scripts without running them:** `powershell -NoProfile -Command "[void][System.Management.Automation.Language.Parser]::ParseFile('scripts/test-install.ps1',[ref]$null,[ref]$e); if($e){$e; exit 1}"` (same for `msi-info.ps1`). Expected: no output, exit 0.
- [ ] **Step 5: Manual checks.** Put these two as comments at the top of `test-install.ps1`: (a) run the MSI without `/qn`, tick **Launch Tavo**, then in Task Manager's Details tab confirm `tavo-gui.exe` is not elevated; (b) repeat as a standard user over a UAC prompt with another admin's credentials, and confirm the window starts as the signed-in user.
- [ ] **Step 6: Commit** `scripts mise.toml` as `feat: MSI inspection and install test scripts`.

---

### Task 4: Changelog and prepare-release

**Files:**
- Create: `cliff.toml`, `mise-tasks/prepare-release`, `mise.ci.toml`, `CHANGELOG.md` (generated)
- Modify: `mise.toml`

**Interfaces:**
- Produces: `mise run changelog`, `mise run prepare-release -- <x.y.z>`; `CHANGELOG.md` sections headed `## v<version> - ` (Task 5's `release.yml` finds them by that heading).

- [ ] **Step 1: Pin git-cliff.** Add `"aqua:orhun/git-cliff" = "2.14.2"` to `mise.toml` with a one-line comment. Copy `../claude-vscode-worktree/cliff.toml` unchanged except nothing: it is project-neutral.
- [ ] **Step 2: `changelog` task** in `mise.toml`, as in claude-vscode-worktree but with `cargo pkgid -p tavo-core` (the root is a virtual workspace, so plain `cargo pkgid` fails): `git-cliff --tag v{{ exec(command='cargo pkgid -p tavo-core') | split(pat='#') | last | split(pat='@') | last }} -o CHANGELOG.md`.
- [ ] **Step 3: Run it.** `mise run changelog`. Expected: `CHANGELOG.md` starts with `# Changelog` and has a `## v0.1.0 - <date>` section listing this repo's commits by group. Check the heading with `grep -n "^## v0.1.0 - " CHANGELOG.md`.
- [ ] **Step 4: `mise-tasks/prepare-release`.** Copy `../claude-vscode-worktree/mise-tasks/prepare-release` with these changes: the version regex accepts only `^[0-9]+\.[0-9]+\.[0-9]+$` (error text: "isn't a version like 0.1.0; MSI versions can't carry a pre-release suffix"); the version bump edits the first `version = ` line of the root `Cargo.toml` (that is `[workspace.package]`'s here too, check with `grep -n '^version = ' Cargo.toml`); the final `gh workflow run release.yml --ref main` passes `-f prerelease=true` when the new optional usage flag `--prerelease` is given (add `#USAGE flag "--prerelease" help="Mark the GitHub release as a prerelease"`). It keeps every check (on `main`, clean tree, up to date, tag new) and the push. Make the file executable (`git update-index --chmod=+x`).
- [ ] **Step 5: Dry-check without running it.** Run `bash -n mise-tasks/prepare-release` (syntax only) and `mise tasks ls`. Expected: both exit 0; `prepare-release` and `changelog` listed. **Do not run `prepare-release`: it commits and pushes.**
- [ ] **Step 6: `mise.ci.toml`** with `[env] RUSTC_WRAPPER = ""` and the claude-vscode-worktree comment.
- [ ] **Step 7: Commit** `cliff.toml mise-tasks mise.ci.toml mise.toml CHANGELOG.md` as `feat: changelog and prepare-release`.

---

### Task 5: GitHub Actions

**Files:**
- Create: `.github/workflows/test.yml`, `.github/workflows/release.yml`, `.github/dependabot.yml`, `mise.lock`

**Interfaces:**
- Consumes: `mise run dist`, `mise run package:msi` (Task 2); `## v<version> - ` headings in `CHANGELOG.md` (Task 4); `LICENSE`, `README.md` (Task 1).
- Produces: a published release `v<version>` with `tavo-v<version>-x86_64-pc-windows-msvc.zip` and `tavo-v<version>-x86_64.msi`, both with build attestations.

- [ ] **Step 1: `tavo --version`.** Run `mise exec -- cargo run -q -p tavo-cli -- --version` (harmless: it never contacts the daemon). If it prints the workspace version, go on. If usage-rs rejects it, add the flag in `crates/tavo-cli` (usage-rs's version support, taking the version from `CARGO_PKG_VERSION`) with a parse test in `crates/tavo-cli/src/cli.rs`'s tests (`version_flag_prints_package_version`), run `mise exec -- cargo nextest run -p tavo-cli version`, and commit it separately as `feat(cli): --version`. The release workflow checks the built `tavo.exe` against the version.
- [ ] **Step 2: `mise.lock`.** Run `mise lock` and commit the result, so the workflow's cache key (`hashFiles('mise.lock')`) works as in claude-vscode-worktree. If `mise lock` can't lock a backend (`cargo:`, `pipx:`), keep the rest and say so in the commit message.
- [ ] **Step 3: `test.yml`.** Copy `../claude-vscode-worktree/.github/workflows/test.yml`, matrix `os: [windows-latest]` only (with the comment that Linux and macOS are added when the daemon builds there), and add `install_args: "cargo-nextest cmake"` to the `mise-action` step so CI doesn't install the dev-only tools (`sccache`, `uv`, `graphifyy`, `cargo-packager`, `git-cliff`). Keep the pinned action hashes, the toolchain cache, `rust-cache`, and `mise run test -- --max-fail 10`.
- [ ] **Step 4: `release.yml`.** Copy `../claude-vscode-worktree/.github/workflows/release.yml` and change:
  - `workflow_dispatch` gets `inputs: prerelease: { type: boolean, default: false }`.
  - `check` job: unchanged (version from the first `version = ` line, Test passed on this commit, tag new, CHANGELOG has the section). Add a check that the version matches `^[0-9]+\.[0-9]+\.[0-9]+$`.
  - `build` matrix: one row, `{ target: x86_64-pc-windows-msvc, os: windows-2025, run: true }`; `install_args: "cmake cargo:cargo-packager"` on `mise-action` (with `mise_env: ci`). Drop `rustup target add` (no `--target`).
  - Steps: `mise run package:msi` (it runs `dist` itself); assert exactly one `dist/*.msi`; `target/release/tavo.exe --version | grep -F "$VERSION"`; rename the MSI to `dist/tavo-v$VERSION-x86_64.msi`; stage `tavo.exe tavod.exe tavo-gui.exe tavo-tray.exe LICENSE README.md` into `stage/` and `7z a -tzip ../tavo-v$VERSION-$TARGET.zip .`; assert `7z l` lists all six files; attest both files (`subject-path` with both paths on separate lines); upload both as one artifact named `$TARGET`.
  - `release` job: unchanged except `flags+=(--prerelease)` when `github.event.inputs.prerelease == 'true'` (pass it through `env`, not by interpolating into the script).
- [ ] **Step 5: `dependabot.yml`** with only the `github-actions` ecosystem (weekly) and a comment: Cargo isn't covered because `gpui-kit` and `async-hid` are pinned on purpose.
- [ ] **Step 6: Lint the workflows.** Run `mise exec -- actionlint` if installed, otherwise `gh workflow list` is unavailable offline; fall back to parsing both files as YAML (`python -c "import yaml,sys; [yaml.safe_load(open(f)) for f in sys.argv[1:]]" .github/workflows/*.yml`). Expected: no errors. Say in the report that the workflows have not run: only a push can run them.
- [ ] **Step 7: Commit** `.github mise.lock` as `feat: GitHub Actions test and release workflows`.

---

### Task 6: Project docs

**Files:**
- Modify: `CLAUDE.md`

**Interfaces:** Consumes the task names and rules from Tasks 2 to 5.

- [ ] **Step 1: Tasks table.** Add rows to the `mise run ...` table: `dist` / `package:msi` / `package:check` (build the release exes / the unsigned MSI into `dist/` / list an MSI's version, upgrade code, files, custom actions), `changelog`, `prepare-release -- <x.y.z>`.
- [ ] **Step 2: Rules.** Under *Running it safely* add: agents never install, upgrade or uninstall the MSI, never run `scripts/test-install.ps1` (it needs elevation, writes to Program Files, stops every Tavo process and registers the `tavo` task), never run `prepare-release` (it commits and pushes) or the Release workflow. Building the MSI is fine. Under tools: `cargo-packager` is pinned and downloads WiX 3.11 itself on first use.
- [ ] **Step 3: Releases section.** Add a short "Releases" section: the flow (`mise run prepare-release -- <x.y.z>` on a clean up-to-date `main` bumps the version, rebuilds `CHANGELOG.md`, commits, pushes and starts Release; Release waits for Test, builds the MSI and the zip, then `gh release create`; the first release is `0.1.0` with `--prerelease`); never edit `CHANGELOG.md` by hand; MSI versions are `x.y.z` only; license is AGPL-3.0-only.
- [ ] **Step 4: Check.** Re-read the changed sections once for names that match the real task names (`mise tasks ls`).
- [ ] **Step 5: Commit** `CLAUDE.md` as `docs: packaging and release in CLAUDE.md`.

---

## Self-review

- **Spec coverage:** license (T1); MSI, launch checkbox, stop/kill/autostart-off actions, no ARM64 (T2); check scripts and install test (T3); changelog, prepare-release, `mise.ci.toml` (T4); test and release workflows, zip, attestations, dependabot (T5); CLAUDE.md (T6). The spec's "committed UpgradeCode" and "`0.1.0-rc.1`" are corrected in T1 step 5.
- **Names:** `dist`, `package:msi`, `package:check`, `changelog`, `prepare-release`, `LaunchApp`, `StopDaemon`, `KillApp`, `RemoveAutostart`, and both release file names are the same everywhere.
- **Not verifiable here:** the workflows only run on GitHub, and the installer only on an elevated PC; the user does both. Order of work: T1, T2, T3 (T2 step 6 finishes after T3), T4, T5, T6.
