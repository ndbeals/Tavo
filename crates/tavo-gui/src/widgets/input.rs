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
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        pass_on_if_disabled(&self.state, self.disabled, window, cx);
        let p = cx.palette();
        let muted = p.muted_text;
        let fill = if self.sunken { p.frame } else { p.background };
        // The kit's Medium input is 2rem high: 28 at our font size of 14.
        let input = KitInput::new(&self.state)
            // Midnight Ink; the kit tints its fields.
            .bg(fill)
            .text_size(px(13.))
            .disabled(self.disabled)
            .when_some(self.prefix_icon, |input, icon| {
                input.prefix(Icon::new(icon).size(px(14.)).color(muted))
            });
        focus_on_press(&self.state, input)
    }
}

/// The kit leaves a disabled input in the Tab order (its value tracks focus whatever it is), so
/// focus that lands there passes on, the way it was going.
pub(super) fn pass_on_if_disabled(
    state: &Entity<InputState>,
    disabled: bool,
    window: &mut Window,
    cx: &mut App,
) {
    let handle = state.focus_handle(cx);
    if !disabled || !handle.is_focused(window) {
        return;
    }
    window.defer(cx, move |window, cx| {
        // Once, however many frames saw it there.
        if handle.is_focused(window) {
            match window.modifiers().shift {
                true => window.focus_prev(cx),
                false => window.focus_next(cx),
            }
        }
    });
}

/// Wraps a kit input so that a press anywhere on it types. On the padding or an affix the kit
/// focuses its frame, which takes no text; this runs after it and hands focus to the value. A
/// disabled field stops the press first.
pub(super) fn focus_on_press(state: &Entity<InputState>, input: impl IntoElement) -> Div {
    let state = state.clone();
    div()
        .w_full()
        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
            state.update(cx, |state, cx| state.focus(window, cx));
        })
        .child(input)
}
