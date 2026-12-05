//! Tooltips.

use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::*;

use super::popover::shadow;
use crate::assets::MONO_FONT;
use crate::theme::ActivePalette as _;

/// The tooltip (kit `Tooltip::element`): one line of 12 mono on the popover surface
/// (`strong_border`, radius 8, soft shadow). Used as `.tooltip(mono_tooltip(text))`.
pub fn mono_tooltip(
    text: impl Into<SharedString>,
) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    let text = text.into();
    move |window, cx| {
        let text = text.clone();
        Tooltip::element(move |_, _| {
            div()
                .id("tooltip")
                .test_support()
                .font_family(MONO_FONT)
                .text_size(px(12.))
                .whitespace_nowrap()
                .child(text.clone())
        })
        .border_color(cx.palette().strong_border)
        .rounded(px(8.))
        .shadow(shadow(cx))
        .build(window, cx)
    }
}
