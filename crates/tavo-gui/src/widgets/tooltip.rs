//! Tooltips.

use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::*;

use super::popover::shadow;
use crate::assets::MONO_FONT;
use crate::theme::ActivePalette as _;

/// The tooltip (kit `Tooltip::element`): one line of 12 mono, padding 10 and 6, on the popover
/// surface (`strong_border`, radius 8, soft shadow). Used as `.tooltip(mono_tooltip(text))`.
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
                .line_height(px(16.))
                .whitespace_nowrap()
                .child(text.clone())
        })
        .px(px(10.))
        .py(px(6.))
        .border_color(cx.palette().strong_border)
        .rounded(px(8.))
        .shadow(shadow(cx))
        .build(window, cx)
    }
}

/// The same tooltip drawn open, for dev screens, where nothing hovers. It goes in a `relative`
/// box; `at` is the surface's top left corner from the box's.
pub(super) fn open_tooltip(
    text: SharedString,
    at: Point<Pixels>,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    // The kit's tooltip view carries a 0.75rem margin around the surface.
    let margin = window.rem_size() * 0.75;
    deferred(
        div()
            .absolute()
            .left(at.x - margin)
            .top(at.y - margin)
            // Wide enough that the line isn't cut to the box it hangs from.
            .w(px(400.))
            .flex()
            .items_start()
            .child(mono_tooltip(text)(window, cx)),
    )
}
