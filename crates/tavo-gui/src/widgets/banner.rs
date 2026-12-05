//! Banners. Custom: the kit's `Alert` takes text only, no action button and no second mono line.

use gpui_kit::assets::IconName;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::{Button, Icon};
use crate::assets::MONO_FONT;
use crate::theme::ActivePalette as _;

/// A full-width banner: `banner_background` with a `banner_border` hairline, radius 6, padding 8, a
/// 16 `red` alert icon, the 13 message over the `location` (12 mono `muted_text`), and the action at
/// the right. Dimming and disabling what is under it is the page's.
#[derive(IntoElement)]
pub struct Banner {
    message: SharedString,
    location: Option<SharedString>,
    action: Option<Button>,
}

impl Banner {
    pub fn new(message: impl Into<SharedString>) -> Self {
        Self {
            message: message.into(),
            location: None,
            action: None,
        }
    }

    pub fn location(mut self, mono_text: impl Into<SharedString>) -> Self {
        self.location = Some(mono_text.into());
        self
    }

    pub fn action(mut self, action: Button) -> Self {
        self.action = Some(action);
        self
    }
}

impl RenderOnce for Banner {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = cx.palette();
        let text = div()
            .flex_1()
            .min_w_0()
            .child(
                div()
                    .text_size(px(13.))
                    .line_height(px(18.))
                    .child(self.message),
            )
            .when_some(self.location, |text, location| {
                text.child(
                    div()
                        .font_family(MONO_FONT)
                        .text_size(px(12.))
                        .line_height(px(16.))
                        .text_color(p.muted_text)
                        .child(location),
                )
            });
        div()
            .w_full()
            .flex()
            .items_center()
            .gap(px(8.))
            .p(px(8.))
            .rounded(px(6.))
            .border_1()
            .border_color(p.banner_border)
            .bg(p.banner_background)
            .child(Icon::new(IconName::CircleAlert).color(p.red))
            .child(text)
            .children(self.action)
    }
}
