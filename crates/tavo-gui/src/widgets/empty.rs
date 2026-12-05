//! Empty and blocked states.

use gpui_kit::assets::IconName;
use gpui_kit::component::empty::Empty;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::{Button, Icon, Tone};
use crate::assets::MONO_FONT;
use crate::theme::ActivePalette as _;

/// An empty or blocked state (kit `Empty`), centred in its container: a 460 column, 8 apart, of
/// the 28 `icon` in the tone's colour, the 15/600 `title`, the `error` box (12 mono `red` on
/// `frame`, hairline, radius 6), the `line`s (13 `muted_text`) and the `actions` (8 apart).
#[derive(IntoElement)]
pub struct EmptyState {
    icon: IconName,
    tone: Tone,
    title: SharedString,
    lines: Vec<SharedString>,
    error: Option<SharedString>,
    actions: Vec<Button>,
}

impl EmptyState {
    pub fn new(icon: IconName, tone: Tone, title: impl Into<SharedString>) -> Self {
        Self {
            icon,
            tone,
            title: title.into(),
            lines: Vec::new(),
            error: None,
            actions: Vec::new(),
        }
    }

    /// Adds a line; call it again for the next one.
    pub fn line(mut self, text: impl Into<SharedString>) -> Self {
        self.lines.push(text.into());
        self
    }

    pub fn error(mut self, text: impl Into<SharedString>) -> Self {
        self.error = Some(text.into());
        self
    }

    pub fn actions(mut self, actions: Vec<Button>) -> Self {
        self.actions = actions;
        self
    }
}

impl RenderOnce for EmptyState {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = cx.palette();
        let column = div()
            .w(px(460.))
            .max_w_full()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(8.))
            .text_size(px(13.))
            .line_height(px(18.))
            .child(Icon::new(self.icon).size(px(28.)).color(self.tone.color(p)))
            .child(
                div()
                    .text_size(px(15.))
                    .line_height(px(20.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(self.title),
            )
            .when_some(self.error, |column, error| {
                column.child(
                    div()
                        .w_full()
                        .px(px(8.))
                        .py(px(6.))
                        .rounded(px(6.))
                        .bg(p.frame)
                        .border_1()
                        .border_color(p.border)
                        .font_family(MONO_FONT)
                        .text_size(px(12.))
                        .text_left()
                        .text_color(p.red)
                        .child(error),
                )
            })
            .children(
                self.lines
                    .into_iter()
                    .map(|line| div().text_center().text_color(p.muted_text).child(line)),
            )
            .when(!self.actions.is_empty(), |column| {
                column.child(div().flex().gap(px(8.)).mt(px(8.)).children(self.actions))
            });
        Empty::new().p_0().child(column)
    }
}
