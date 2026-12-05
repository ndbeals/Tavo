//! Notices: the kit's notification (stacking, the slide-in, 5 s autohide) with our content.

use gpui_kit::assets::IconName;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::notification::Notification;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::Icon;
use crate::assets::MONO_FONT;
use crate::theme::ActivePalette as _;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoticeKind {
    /// An `accent` icon, and the detail in mono: it names a program or a file.
    Info,
    /// A `yellow` icon.
    Warning,
    /// A `red` icon.
    Error,
}

/// Shows a notice at the window's bottom right, which is the page area's: 16 from the edges, 380
/// wide (the theme controller places it), `background` with a `strong_border` hairline, radius 8,
/// padding 12 and 10, a 16 `icon` in the kind's colour, the 13 `title`, the 12 `muted_text`
/// `detail` and a close x. It leaves by itself after the kit's 5 s. The shadow is the kit's.
pub fn notice(
    window: &mut Window,
    cx: &mut App,
    kind: NoticeKind,
    icon: IconName,
    title: impl Into<SharedString>,
    detail: Option<SharedString>,
) {
    let title = title.into();
    let p = cx.palette();
    let color = match kind {
        NoticeKind::Info => p.accent,
        NoticeKind::Warning => p.yellow,
        NoticeKind::Error => p.red,
    };
    let note = Notification::new()
        .p_0()
        .bg(p.background)
        .border_color(p.strong_border)
        .rounded(px(8.))
        .content(move |_, _, cx| {
            let p = cx.palette();
            let text = div()
                .flex_1()
                .min_w_0()
                // Clear of the close button.
                .pr(px(16.))
                .child(
                    div()
                        .text_size(px(13.))
                        .line_height(px(18.))
                        .child(title.clone()),
                )
                .when_some(detail.clone(), |text, detail| {
                    text.child(
                        div()
                            .text_size(px(12.))
                            .line_height(px(16.))
                            .text_color(p.muted_text)
                            .when(kind == NoticeKind::Info, |line| line.font_family(MONO_FONT))
                            .child(detail),
                    )
                });
            // The kit's close button shows only on hover, so this x sits under it for the rest of
            // the time. Its place and size are that button's.
            let close = div()
                .id("notice-close")
                .test_support()
                .absolute()
                .top(rems(0.25))
                .right(rems(0.25))
                .size(rems(1.25))
                .flex()
                .items_center()
                .justify_center()
                .child(Icon::new(IconName::Close).size(px(14.)).color(p.muted_text));
            div()
                .id("notice")
                .test_support()
                .relative()
                .w_full()
                .flex()
                .items_start()
                .gap(px(8.))
                .px(px(12.))
                .py(px(10.))
                .text_color(p.text)
                .child(div().pt(px(1.)).child(Icon::new(icon).color(color)))
                .child(text)
                .child(close)
                .into_any_element()
        });
    window.push_notification(note, cx);
}
