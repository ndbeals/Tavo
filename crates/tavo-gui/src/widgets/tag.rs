//! Pill tags.

use gpui_kit::assets::IconName;
use gpui_kit::component::tag::Tag as KitTag;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::Icon;
use crate::assets::MONO_FONT;
use crate::theme::ActivePalette as _;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TagKind {
    /// `muted_text` on `panel` ("native").
    Neutral,
    /// `accent` on `accent_tint`.
    Accent,
    /// `green` on `success_tint`.
    Success,
    /// `yellow` on `warning_tint` ("out of date", "software").
    Warning,
    /// `red` on `danger_tint` (problems).
    Danger,
    /// `accent` on `selected`, 18 high, 11/600 ("Set in Shooter").
    SetHere,
}

/// A pill (kit `Tag::custom`): 20 high, 12/500, padding 8, a 12 icon. `mono` makes the button tag:
/// 16 high, 11 mono, padding 4. It sizes to its text in a row; in a column, give it a row.
#[derive(IntoElement)]
pub struct Tag {
    kind: TagKind,
    text: SharedString,
    mono: bool,
    icon: Option<IconName>,
}

impl Tag {
    pub fn new(kind: TagKind, text: impl Into<SharedString>) -> Self {
        Self {
            kind,
            text: text.into(),
            mono: false,
            icon: None,
        }
    }

    pub fn mono(mut self) -> Self {
        self.mono = true;
        self
    }

    pub fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }
}

impl RenderOnce for Tag {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = cx.palette();
        let (bg, fg) = match self.kind {
            TagKind::Neutral => (p.panel, p.muted_text),
            TagKind::Accent => (p.accent_tint, p.accent),
            TagKind::Success => (p.success_tint, p.green),
            TagKind::Warning => (p.warning_tint, p.yellow),
            TagKind::Danger => (p.danger_tint, p.red),
            TagKind::SetHere => (p.selected, p.accent),
        };
        let set_here = self.kind == TagKind::SetHere;
        KitTag::custom(bg, fg, transparent_black())
            .rounded_full()
            .flex_none()
            .gap(px(4.))
            .py_0()
            .map(|tag| match self.mono {
                true => tag
                    .h(px(16.))
                    .px(px(4.))
                    .text_size(px(11.))
                    .font_family(MONO_FONT),
                false => tag
                    .h(px(20.))
                    .px(px(8.))
                    .text_size(px(12.))
                    .font_weight(FontWeight::MEDIUM),
            })
            .when(set_here, |tag| {
                tag.h(px(18.))
                    .text_size(px(11.))
                    .font_weight(FontWeight::SEMIBOLD)
            })
            .when_some(self.icon, |tag, icon| {
                tag.child(Icon::new(icon).size(px(12.)))
            })
            .child(self.text)
    }
}
