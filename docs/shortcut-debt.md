# Shortcut debt

The `shortcut:` comments in the code, as of 2026-12-06. `/ponytail-debt` lists the current ones at any time;
this file records what the 2026-12-06 pass did and why the rest stays.

## Done on 2026-12-06

Scope (user's choice): the gaps that are wrong today plus the software-only upgrades. Nothing needing the
mouse, and not multi-mouse support.

| Was | Now |
|---|---|
| Games scan looked at every drive letter (`games.rs`) | Only fixed and removable disks (`GetDriveTypeW`); a dead network drive no longer delays it |
| A process whose path can't be read matched nothing (`focus_win.rs`) | Its file name from the ToolHelp snapshot stands in, so name links still match (folder links can't) |
| The battery log had no critical flag (`battery_log.rs`) | A 4th column, `1`/`0`; a critical reading ends a discharge above 3.5 V. Old 3-field lines read as `0` |
| "Saved ago" came from the newest sector backup (`onboard/mod.rs`) | A save that worked leaves `saved-sector<N>-<unix>` in the backup folder; failed saves and `debug.bind` no longer count. A sector with no record falls back to its backups |
| One DPI task per mouse ever seen (`profiles/engine.rs`, `DeviceDpi`) | A mouse the device manager no longer has loses its sender, which ends its task |
| Problems were located in a fresh read of the file (`profiles/problems.rs`) | `ConfigStore::located` gives the status, config and the text the core holds, from one moment |
| Polled process list (`profiles/engine.rs`) | Kept, now as a decision: process start events need admin (`Win32_ProcessStartTrace`, ETW), and WMI's unprivileged `__InstanceCreationEvent` polls underneath at more cost |
| Settings: the section list marked the last click only | After a hand scroll it marks the section at the top (the last one at the end) |
| Settings: a backup made while the page was open showed next time | A change to the profiles or the files' status re-asks while the page is open. Every settings edit therefore asks for the list again |
| Theme file errors and skipped keys were shown nowhere | The Settings Theme row's hint lists them (`theme::problems`) |
| `DialogHandle::close` assumed dialogs weren't stacked | Closing one closes those opened on top of it first, each answering `false` |
| No battery shown without a percentage (`shell/switcher.rs`) | The voltage shows ("3.92 V") |
| G HUB's battery curve | Kept: no Logitech curve is shipped (user, 2026-12-06). Order: G HUB's copy, else the learned curve, else the voltage |
| SVG path parser: no glued commands or implicit repeats; arcs hit-tested as chords (`diagram/paths.rs`) | Parses anything SVG writes for `M L Q A Z` (glued numbers, repeats, packed arc flags); arcs are flattened |

## Left

### Need a decision or a bigger change

- **Undo leaves `apps = []`** (`config/tavo_tests.rs`). The patcher keeps a line whose value goes back to its
  default, by design. Undo restores values, not text, so undoing the only link leaves `apps = []`. A fix means
  history steps that keep each file's text before and after, and undo writing the old text back when the file
  still holds the step's. That touches the config core's history and save path.
- **Deleting a DPI stage a parent also has** (`pages/dpi_vm.rs`). Stages merge by number, so the parent's stage
  shows through. Needs a "removed" stage value in the profile file format.

### Need the real mouse (user's OK, G HUB closed)

- **Slot 1's LED bytes aren't decoded** (`profiles/apply.rs`, `profiles/engine.rs` `darken`): a zone no profile
  sets stays off after a disable, and one the daemon never sent anything stays lit.
- **A mouse that wakes later** (`devices.rs` `probe`): a receiver with nothing awake is closed again; listen for
  its device-arrival reports.
- **Suspend grace** (`session_win.rs`): a fixed 500 ms, not a wait for the light writes.
- **Probe timeout on a sleeping mouse** (`examples/probe.rs`): the receiver's short 0x10 error comes on a HID
  collection the probe doesn't open.

### Multi-mouse (one project, "D5")

- `devices.rs`: one receiver, its mouse taken to be the G502.
- `onboard/save.rs` and `profiles/engine.rs`: the first connected mouse with on-board profiles.
- `fake/daemon.rs`: fake lighting keyed by zone only.
