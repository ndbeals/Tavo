//! The text and search field.

use gpui_kit::assets::IconName;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::input::{Input as KitInput, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::Icon;
use crate::theme::ActivePalette as _;

/// A text field (kit `Input`): 28 high, radius 6, hairline, 13 text, `accent` focus ring. With a
/// `prefix_icon` (14, `muted_text`) it is the search field.
#[derive(IntoElement)]
pub struct TextInput {
    state: Entity<InputState>,
    prefix_icon: Option<IconName>,
    disabled: bool,
    sunken: bool,
}

impl TextInput {
    pub fn new(state: &Entity<InputState>) -> Self {
        Self {
            state: state.clone(),
            prefix_icon: None,
            disabled: false,
            sunken: false,
        }
    }

    /// Filled with `frame`, as screen 15's name field.
    pub fn sunken(mut self) -> Self {
        self.sunken = true;
        self
    }

    pub fn prefix_icon(mut self, icon: IconName) -> Self {
        self.prefix_icon = Some(icon);
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

impl RenderOnce for TextInput {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = cx.palette();
        let muted = p.muted_text;
        let fill = if self.sunken { p.frame } else { p.background };
        // The kit's Medium input is 2rem high: 28 at our font size of 14.
        KitInput::new(&self.state)
            // Midnight Ink; the kit tints its fields.
            .bg(fill)
            .text_size(px(13.))
            .disabled(self.disabled)
            .when_some(self.prefix_icon, |input, icon| {
                input.prefix(Icon::new(icon).size(px(14.)).color(muted))
            })
    }
}
