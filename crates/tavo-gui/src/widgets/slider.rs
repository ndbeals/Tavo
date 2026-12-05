//! The slider.

use gpui_kit::component::Disableable as _;
use gpui_kit::component::slider::{Slider as KitSlider, SliderState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::dimmed::self_dim;
use crate::assets::MONO_FONT;
use crate::theme::ActivePalette as _;

/// A slider (kit `Slider`): the rail is the kit's 6 (accepted deviation A4), filled part and thumb
/// `accent`. `value_text` is shown 12 beside it in 12 mono, right-aligned in at least 40. It fills its
/// container's width. Disabled, it is at half strength and has no thumb (the kit's).
#[derive(IntoElement)]
pub struct Slider {
    state: Entity<SliderState>,
    value_text: Option<SharedString>,
    disabled: bool,
}

impl Slider {
    pub fn new(state: &Entity<SliderState>) -> Self {
        Self {
            state: state.clone(),
            value_text: None,
            disabled: false,
        }
    }

    pub fn value_text(mut self, text: impl Into<SharedString>) -> Self {
        self.value_text = Some(text.into());
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

impl RenderOnce for Slider {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let color = cx.palette().text;
        div()
            .when(self_dim(self.disabled), |row| row.opacity(0.5))
            .w_full()
            .flex()
            .items_center()
            .gap(px(12.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(KitSlider::new(&self.state).disabled(self.disabled)),
            )
            .children(self.value_text.map(|text| {
                div()
                    .flex()
                    .flex_none()
                    .justify_end()
                    .min_w(px(40.))
                    .font_family(MONO_FONT)
                    .text_size(px(12.))
                    .text_color(color)
                    .child(text)
            }))
    }
}
