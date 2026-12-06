# Colour picker on the Lighting page

Date: 2026-12-06. Size: a small change.

## Why

The Colour row on each Lighting zone card offers a hex field and 8 presets. Choosing any other
colour means typing hex by hand. The user wants a proper colour picker: much easier to use.

## Scope

The window has one colour control: the Colour row on a Lighting zone card
(`crates/tavo-gui/src/pages/lighting.rs`), shown for the effects that take a colour (Fixed,
Breathing). Settings → Theme picks whole themes from read-only `themes/*.json`, and the CLI
(`led ZONE RRGGBB`) and the TOML files are text, so nothing changes there.

## Approaches

- A. Only the kit's picker: one `ColorSelect` field, with presets, palette, sliders and hex in its popover.
  The tidiest row, but presets take an extra click.
- B. Picker button plus the inline presets, without the inline hex field.
- **C. (picked by the user)** The picker added to the row as it is now: the preview square becomes the
  kit's `ColorPicker` button, and the hex field and 8 presets stay. It changes the screen the least and
  keeps every way of choosing a colour that exists today.

## Design

- **The row.** In an editable card, the 20 px preview square is replaced by
  `gpui_kit::component::color_picker::ColorPicker`, its compact swatch trigger. The hex field and the
  preset swatches stay as they are. The popover's featured colours are `PRESETS`.
- **State.** Each `Zone` holds an `Entity<ColorPickerState>`, next to `hex`.
- **Picker to profile.** `ColorPickerEvent::Change(Some(c))` → `c` converted to `[u8; 3]` with alpha
  dropped → the existing `pick_colour`, the same path a preset click takes.
- **Profile to picker.** Whenever the zone's colour is set from elsewhere (hex typed, a preset clicked,
  the profile switched, an update from the daemon), the picker's value is set to match. It is set in the
  same place the hex field is refreshed today, so the two never disagree.
- **Alpha.** The popover always shows an alpha slider and it can't be hidden. Alpha is ignored and the
  colour is always saved opaque.
- **Read-only and inherited cards.** The kit's picker has no disabled state, so a disabled profile
  keeps today's plain preview square. Inherited zones keep the dimmed preview and hex text.
- **Design record.** Screen 14 (Lighting) now differs from its approved design by the user's choice.
  Note this wherever the screen statuses are kept.

## Left to the builder

- Converting HSLA to RGB with rounding, so a preset round-trips exactly (a test: every `PRESETS` entry
  survives RGB → picker → RGB).
- If `Change` turns out to fire on every step of a slider drag, rather than when the drag ends,
  hold the write until the drag ends, as the brightness slider does.
- Updating the page tests and the fake gallery where they touch the preview.
