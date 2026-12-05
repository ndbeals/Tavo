//! The states with no pages to draw. Task 18 gives them the empty-state look.

use gpui_kit::*;

use crate::theme::ActivePalette as _;
use crate::widgets::TitleBar;

/// All an elevated window shows.
pub(super) struct Elevated;

impl Render for Elevated {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(p.background)
            .text_color(p.text)
            .child(TitleBar::new())
            .child(
                div()
                    .id("elevated")
                    .test_support()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(8.))
                    .text_size(px(13.))
                    .child("tavo's window doesn't run as administrator.")
                    .child(
                        div()
                            .text_color(p.muted_text)
                            .child("Close it and open tavo normally."),
                    ),
            )
    }
}
