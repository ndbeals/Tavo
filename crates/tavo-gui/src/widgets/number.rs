//! The number field.
//!
//! The kit's `Input`, not its `NumberInput`: that one centres the value, which the screens draw
//! left-aligned with the unit after it, and no setting changes it.

use gpui_kit::component::Disableable as _;
use gpui_kit::component::input::{Input as KitInput, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::assets::MONO_FONT;
use crate::theme::ActivePalette as _;

/// A number field: 28 high, radius 6, hairline, the value in 12 mono, the `unit` in `muted_text`
/// at the right, `accent` focus ring. It fills its container's width. It only edits text: the
/// caller parses and checks it.
#[derive(IntoElement)]
pub struct NumberField {
    state: Entity<InputState>,
    unit: Option<SharedString>,
    disabled: bool,
}

impl NumberField {
    pub fn new(state: &Entity<InputState>) -> Self {
        Self {
            state: state.clone(),
            unit: None,
            disabled: false,
        }
    }

    pub fn unit(mut self, unit: impl Into<SharedString>) -> Self {
        self.unit = Some(unit.into());
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

impl RenderOnce for NumberField {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let (muted, fill) = (cx.palette().muted_text, cx.palette().background);
        KitInput::new(&self.state)
            // Midnight Ink; the kit tints its fields.
            .bg(fill)
            .font_family(MONO_FONT)
            .text_size(px(12.))
            .disabled(self.disabled)
            .when_some(self.unit, |input, unit| {
                input.suffix(div().text_size(px(12.)).text_color(muted).child(unit))
            })
    }
}
