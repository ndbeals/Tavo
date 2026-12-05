//! Cards.
//!
//! A bordered `div`, not the kit's `GroupBox`: that puts its title outside the bordered surface,
//! and screen 14 has the title, a tag and a link inside it.

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::theme::ActivePalette as _;

/// A card: 1 `border` hairline, radius 6, no fill, no shadow, padding 16, children 16 apart. The
/// header holds the `title` (15/600) and the `header_suffix`, which takes the rest of the line (a
/// tag; push a link to the right with `ml_auto`). It is `Styled`.
#[derive(IntoElement)]
pub struct Card {
    base: Div,
    title: Option<SharedString>,
    suffix: Option<AnyElement>,
    children: Vec<AnyElement>,
}

impl Card {
    pub fn new() -> Self {
        Self {
            base: div()
                .flex()
                .flex_col()
                .gap(px(16.))
                .p(px(16.))
                .border_1()
                .rounded(px(6.)),
            title: None,
            suffix: None,
            children: Vec::new(),
        }
    }

    pub fn title(mut self, title: impl Into<SharedString>) -> Self {
        self.title = Some(title.into());
        self
    }

    pub fn header_suffix(mut self, suffix: impl IntoElement) -> Self {
        self.suffix = Some(suffix.into_any_element());
        self
    }
}

impl ParentElement for Card {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl Styled for Card {
    fn style(&mut self) -> &mut StyleRefinement {
        self.base.style()
    }
}

impl RenderOnce for Card {
    fn render(mut self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let border = cx.palette().border;
        self.base.style().border_color.get_or_insert(border);
        let header = (self.title.is_some() || self.suffix.is_some()).then(|| {
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .when_some(self.title, |header, title| {
                    header.child(
                        div()
                            .text_size(px(15.))
                            .line_height(px(20.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title),
                    )
                })
                .when_some(self.suffix, |header, suffix| {
                    header.child(
                        div()
                            .flex()
                            .flex_1()
                            .min_w_0()
                            .items_center()
                            .gap(px(8.))
                            .child(suffix),
                    )
                })
        });
        self.base.children(header).children(self.children)
    }
}
