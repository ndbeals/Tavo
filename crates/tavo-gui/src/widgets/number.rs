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
/// caller parses and checks it. [`NumberField::right`] puts the value against the unit.
#[derive(IntoElement)]
pub struct NumberField {
    state: Entity<InputState>,
    unit: Option<SharedString>,
    right: bool,
    disabled: bool,
}

impl NumberField {
    pub fn new(state: &Entity<InputState>) -> Self {
        Self {
            state: state.clone(),
            unit: None,
            right: false,
            disabled: false,
        }
    }

    pub fn unit(mut self, unit: impl Into<SharedString>) -> Self {
        self.unit = Some(unit.into());
        self
    }

    pub fn right(mut self) -> Self {
        self.right = true;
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
        // Screen 14 stands a right-aligned value well off its unit.
        let apart = px(if self.right { 14. } else { 0. });
        let state = self.state.clone();
        let input = KitInput::new(&self.state)
            // Midnight Ink; the kit tints its fields.
            .bg(fill)
            .font_family(MONO_FONT)
            .text_size(px(12.))
            .disabled(self.disabled)
            .when(self.right, |input| input.text_right())
            .when_some(self.unit, |input, unit| {
                let unit = div()
                    .pl(apart)
                    .text_size(px(12.))
                    .text_color(muted)
                    .child(unit);
                input.suffix(unit)
            });
        // On the unit or the padding the kit focuses its frame, which takes no text. This
        // runs after it and hands focus to the value. A disabled field stops the press first.
        div()
            .w_full()
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                state.update(cx, |state, cx| state.focus(window, cx));
            })
            .child(input)
    }
}
