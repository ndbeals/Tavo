//! The title bar.
//!
//! Our own row, not the kit's `TitleBar`: its window controls are fixed at 34 wide. The window
//! still opens with the kit's `TitleBar::window_options`.

use tavo_core::PRODUCT_NAME;
use gpui_kit::assets::IconName;
use gpui_kit::*;

use super::Icon;
use crate::theme::ActivePalette as _;

/// The title bar: 34 high, flat `frame`, bottom hairline, "tavo" 15/600 at 16. The `actions` (8
/// apart, 16 before the controls) get their own clicks; the rest of the bar drags the window.
/// Window controls: 26x24, radius 4, 4 apart, 16 from the edge, `selected` on hover.
#[derive(IntoElement, Default)]
pub struct TitleBar {
    actions: Vec<AnyElement>,
}

impl TitleBar {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds one action, left of the window controls (undo, redo).
    pub fn actions(mut self, action: impl IntoElement) -> Self {
        self.actions.push(action.into_any_element());
        self
    }
}

impl RenderOnce for TitleBar {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = cx.palette();
        let (text, hover) = (p.text, p.selected);
        let control = move |id: &'static str, icon, area| {
            div()
                .id(id)
                .test_support()
                .w(px(26.))
                .h(px(24.))
                .rounded(px(4.))
                .flex()
                .items_center()
                .justify_center()
                .hover(move |s| s.bg(hover))
                .window_control_area(area)
                .child(Icon::new(icon).color(text))
        };
        let maximize = if window.is_maximized() {
            IconName::WindowRestore
        } else {
            IconName::WindowMaximize
        };
        div()
            .id("title-bar")
            .test_support()
            .h(px(34.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .bg(p.frame)
            .border_b_1()
            .border_color(p.border)
            .child(
                div()
                    .id("title-drag")
                    .h_full()
                    .flex_1()
                    .flex()
                    .items_center()
                    .pl(px(16.))
                    .text_size(px(15.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.text)
                    .window_control_area(WindowControlArea::Drag)
                    .child(PRODUCT_NAME),
            )
            .child(
                // `occlude`, or a drag area under a button eats its click.
                div()
                    .occlude()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .mr(px(16.))
                    .children(self.actions),
            )
            .child(
                div()
                    .flex()
                    .gap(px(4.))
                    .pr(px(16.))
                    .child(control(
                        "window-minimize",
                        IconName::WindowMinimize,
                        WindowControlArea::Min,
                    ))
                    .child(control("window-maximize", maximize, WindowControlArea::Max))
                    .child(control(
                        "window-close",
                        IconName::WindowClose,
                        WindowControlArea::Close,
                    )),
            )
    }
}
