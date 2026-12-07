# Session notes, 2026-12-07: G502 top-view diagram (G7/G8)

Fixes to `crates/tavo-gui/assets/mouse/g502-top.svg` (and its identical copy `.stitch/assets/g502-top.svg`).
Both are committed in `fd0d845`, whose message does not mention them. This file holds what only lived in the conversation.

## What changed

- **G8** now includes the small triangle under its old notch. The two notch lines are still drawn, but as part of
  `side-panel`, so they show as plain lines inside the highlight. They paint under it and show through only because
  the fill is translucent: 18% when selected, 55% when pressed (`paint_shape` in `diagram/mod.rs`, `pressed_fill`).
- **G7** kept its outline. The `side-panel` diagonal that crossed it now stops at G7's left edge (212.9, 1187.6) and
  resumes at (304, 1341.7).
- `side-panel` moved before the button paths in the file, so it paints under the highlights.

## Open

1. **Not seen in the real window.** Only ImageMagick renders with stand-in colours, and the `diagram` tests (12 passed).
   Check: `mise run run:gui:fake`, select G7, then G8.
2. **G8 and the G7/G8 divider are a guess, not confirmed.** The user's words: "on the divider between G7/G8: it's a
   straight line and G8 should have that internal triangle line returned to its previous size, its just that 2 lines are
   inside the G8 highlighted area". The divider drawn today is G7's top edge, which bends at (209.6, 909.9). If it
   should be straight, change that edge in both `button-g7` and `button-g8`. If G8 should not include the triangle, its
   old path was `M 301.9,501.1 L 340.7,484.3 L 321.8,893.1 L 204.4,847 L 144.7,935 Z` (then drop the notch lines from
   `side-panel`).
3. **The model variants still have the old shapes:** `.stitch/assets/mice/g502_{core,hero,spectrum,wireless}-top.svg`.
   Nothing in the app loads them. Re-apply the fixes before using one.
4. **No test hits G7 or G8** (`hit_finds_the_button_under_a_frame_point` in `diagram/layout.rs`).
   `.stitch/assets/g502-hotspots.json` has a point for each: G7 (295, 989), G8 (300, 760).

## Editing the drawing

- Parts paint in file order. A line in a non-button path that comes after a button paints over its highlight;
  `seams` still comes after the buttons.
- A button's path is both its highlight and its click area. To draw a line inside a button without splitting it, put
  the line in a non-button path. Before the button it shows through the fill; after it, it paints on top.
- Keep the two copies of `g502-top.svg` identical.
