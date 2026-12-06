//! The colour picker.

use gpui_kit::component::Sizable as _;
use gpui_kit::component::color_picker::{ColorPicker as KitColorPicker, ColorPickerState};
use gpui_kit::*;

/// A colour picker (kit `ColorPicker`): a small swatch that opens the kit's popover, with
/// `presets` as its top row, the kit's palette, HSLA sliders and a hex field. The value lives in
/// the state. The popover always has an alpha slider, so a caller without alpha drops it.
#[derive(IntoElement)]
pub struct ColourPicker {
    state: Entity<ColorPickerState>,
    presets: Vec<Hsla>,
}

impl ColourPicker {
    pub fn new(state: &Entity<ColorPickerState>, presets: Vec<Hsla>) -> Self {
        Self {
            state: state.clone(),
            presets,
        }
    }
}

impl RenderOnce for ColourPicker {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        KitColorPicker::new(&self.state)
            .featured_colors(self.presets)
            .small()
            .accessibility_label("Colour")
    }
}
