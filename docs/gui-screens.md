# GUI screens and sign-off

`--screen <id>` (fake builds) loads that screen's data and opens it. **A screen is done only when the user
ticks its box**; nobody else ticks one.

On 2026-12-05 the user said to finish without further reviews. Rows marked "checked by Claude, review waived" were
compared against the design by Claude only; the user has not seen them.

| id | Approved PNG | State | Task | Signed off |
|---|---|---|---|---|
| `12-buttons` | 12-buttons | one device, no rail | 11 | [x] |
| `buttons-hostonly` | no PNG (R9): approved from the capture | G8 tagged "host only" | 11 | [x] |
| `buttons-small` | no PNG: the window at its smallest, 960x640 | binding panel under the drawing | 11 | [x] |
| `13-dpi` | 13-dpi | stage 3 active | 12 | [x] |
| `14-lighting` | 14-lighting | logo breathing, DPI lights inherited | 13 | [x] |
| `15-macros` | 15-macros | "Reload burst" | 14 | [x] |
| `16-profiles` | 16-profiles | Shooter selected; its "What changes" list is superseded by `29-inherit-*` | 15 | [x] |
| `29-inherit-grouped` | 29-inherit-grouped | Shooter's inheritance as the grouped list, Games' card clicked | inheritance view | [ ] not seen by the user |
| `29-inherit-matrix` | 29-inherit-matrix | the same as the matrix | inheritance view | [ ] not seen by the user |
| `17-rail` | 17-buttons-rail | three devices | 6 (sidebar), 11 | [x] |
| `18-settings` | 18-settings, 18b-settings-full (window 1280x1500) | | 16 | [x] |
| `19-tester` | 19-button-tester | G4 and G6 held | 17 | [ ] checked by Claude, review waived |
| `sidebar-pinned` | no PNG (R8): approved from the capture | profile pinned | 6 | [x] |
| `widgets` | no PNG: every widget, compared with DESIGN.md | every wrapper in each state | 8 | [x] |
| `elevated` | no PNG (R9) | run as administrator | 7, 18 | [ ] checked by Claude, review waived |
| `connecting`, `stopped`, `incompatible` | no PNG (R9) | | 18 | [ ] checked by Claude, review waived |
| `20-ghub` | 20-ghub-running | | 18 | [ ] checked by Claude, review waived |
| `21-problems` | 21-problems | popover open | 19 | [ ] checked by Claude, review waived |
| `22-scan` | 22-scan-games | five games | 21 | [ ] checked by Claude, review waived |
| `23a-dropdown`, `23c-tooltip`, `23d-problems-tag` | 23-sidebar-states | one device with two more in the list | 6 | [ ] 23a and 23c approved 2026-12-04; 23d checked by Claude, review waived |
| `23b-asleep` | 23-sidebar-states | | 19 | [ ] checked by Claude, review waived |
| `24-daemon`, `24-nodevice`, `24-nopages`, `24-quitfail`, `24-restarted` | 24-empty-states | | 18 | [ ] checked by Claude, review waived |
| `25a-outofdate`, `25b-notonmouse` | 25-profiles-states | | 15 | [x] |
| `25c-readonly` | 25-profiles-states | | 19 | [ ] checked by Claude, review waived |
| `25d-notice` | 25-profiles-states | | 22 | [ ] checked by Claude, review waived |
| `25e-diff` | no PNG: no design yet | Shooter's slot behind in the report rate, a DPI stage and G6; the list under "On the mouse" | on-board diff 6 | [ ] not seen by the user |
| `26-new`, `26-addapp`, `26-delete`, `26-save`, `26-restore`, `26-quitghub` | 26-dialogs | each dialog over its page; 26 is one sheet of all of them | 20 | [ ] checked by Claude, review waived |
| `27-switched`, `27-kinds` | 27-notices | | 22 | [ ] checked by Claude, review waived |
| `27-scanning`, `27-nogames` | 27-notices | | 21 | [ ] checked by Claude, review waived |

Where screens disagree, each screen's setup follows its own PNG (G9 runs on the mouse on 15 and in software on 17).

## Compare

Every screen task ends with it:

1. `mise run gui:screens -- <id>` writes `target/gui-screens/<id>.png` and `<id>.html`: the approved PNGs
   (`.stitch/designs/`) beside the capture, both shown 1280 wide. Single-window PNGs are 2x with a margin
   around the window (30 px on 12–16, 16 on 17–22 and 18b), which the page crops. Composite sheets (23–27) are
   shown whole. The script reads which PNGs belong to an id from the table above.
2. Open the HTML; fix every difference that isn't in the list below.
3. Ask the user to look. Tick the box only after their yes.

The capture is the window's client area from `PrintWindow`, so other windows can cover it. **Watch for the mouse
pointer:** if it rests over the window, the row or button under it is captured highlighted (seen on a sidebar
row). Capture again with the pointer elsewhere; the script never moves it.

**Accepted deviations** (approved by the user, 2026-12-04):

- A1 Withdrawn: icons are Material Symbols, as in the PNGs.
- A2 "On-board: slot N" (N from 2–5; `default` shows 1), never "Onboard slot 1" for other profiles.
- A3 No letter-spacing on section labels (gpui has none; it can be faked later if the user asks).
- A4 Slider rail 6, from the kit.
- A5 Page-list highlight 28 high (screens 30).
- A6 Square window corners on Windows 10.
- A7 Screens 12–16 predate the gear, undo/redo, Test buttons and the native/software tags; the build has them.
- A8 Profile tree children sort by name.
- A9 Session-note minors fixed: amber battery only below the warning level; 23b's header keeps Base / G-Shift; no stray "P" beside the tooltip; the tree selection and dialog title always agree.
- A10 "N of M settings": M is what the profile resolves, not the mock's 41.
- A11 Record and Delays are dimmed (R4).
- A12 The chip "Lighting lock · off" reads "Lighting · on" or "Lighting · off".
- A13 Additions no screen shows: the pin button, "In profile" on Macros, two lighting switches on Profiles, the "Lighting lock" row in Settings, the lock banner on Lighting, the "Breathing isn't available on the mouse yet." line on a breathing zone's card, the "Icons" row in Settings.
- A14 The page header is 55 high on every page; 13, 14, 15 and 16 draw it taller (approved 2026-12-05).
- A15 Lighting's effect control is 28 high (14 draws 32) and the slider thumb is the kit's, larger than drawn (approved 2026-12-05).
- A16 The select chevron is smaller than drawn; the kit fixes its size (approved 2026-12-05).
- A17 Lighting's colour preview is the kit's colour picker: a swatch that opens a popover with the
  presets, a palette, HSLA sliders and a hex field. The user's choice (2026-12-06); 14 has a plain
  preview.
