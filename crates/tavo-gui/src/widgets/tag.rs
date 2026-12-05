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
    /// Where a group of settings comes from, set here: a 22 high bordered box on `frame`, 12 mono
    /// with a 6 `accent` dot.
    SetIn,
    /// The same, inherited: no dot, `muted_text`.
    InheritedFrom,
    /// "Active now": a 20 high box, 12 mono `green` on `success_tint`.
    ActiveNow,
    /// A macro's mode in its list: 18 high, 11/600 `muted_text` on faded `panel`, radius 2.
    ListKind,
    /// The same on the selected row: `accent` on its own faint tint.
    ListKindSelected,
    /// "Runs on the mouse": a 20 high bordered box, 11/600 `green`.
    OnMouse,
    /// The same for what needs tavo: `yellow`.
    InSoftware,
    /// "G9 in Shooter": a 22 high bordered box on `frame`, 12 mono `accent`.
    UsedBy,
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
        // The boxed ones: square-cornered and mono, which the kit's tag isn't.
        let boxed = |bg, fg| {
            div()
                .flex_none()
                .flex()
                .items_center()
                .gap(px(6.))
                .h(px(22.))
                .px(px(8.))
                .rounded(px(4.))
                .bg(bg)
                .text_color(fg)
                .font_family(MONO_FONT)
                .text_size(px(12.))
                .line_height(px(16.))
        };
        // Square-cornered with an 11/600 label.
        let labelled = |bg, fg| {
            div()
                .flex_none()
                .flex()
                .items_center()
                .rounded(px(2.))
                .bg(bg)
                .text_color(fg)
                .text_size(px(11.))
                .line_height(px(14.))
                .font_weight(FontWeight::SEMIBOLD)
        };
        match self.kind {
            TagKind::SetIn | TagKind::InheritedFrom => {
                let here = self.kind == TagKind::SetIn;
                let dot = || div().size(px(6.)).rounded_full().bg(p.accent);
                return boxed(p.frame, if here { p.text } else { p.muted_text })
                    .border_1()
                    .border_color(p.panel)
                    .when(here, |tag| tag.child(dot()))
                    .child(self.text)
                    .into_any_element();
            }
            TagKind::ActiveNow => {
                return boxed(p.success_tint, p.green)
                    .h(px(20.))
                    .px(px(6.))
                    .child(self.text)
                    .into_any_element();
            }
            TagKind::ListKind | TagKind::ListKindSelected => {
                let (bg, fg) = match self.kind == TagKind::ListKind {
                    true => (p.panel.opacity(0.6), p.muted_text),
                    false => (p.accent.opacity(0.15), p.accent),
                };
                return labelled(bg, fg)
                    .px(px(6.))
                    .h(px(18.))
                    .child(self.text)
                    .into_any_element();
            }
            TagKind::OnMouse | TagKind::InSoftware => {
                let (bg, fg) = match self.kind == TagKind::OnMouse {
                    true => (p.success_tint, p.green),
                    false => (p.warning_tint, p.yellow),
                };
                return labelled(bg, fg)
                    .h(px(20.))
                    .px(px(8.))
                    .border_1()
                    .border_color(fg.opacity(0.3))
                    .child(self.text)
                    .into_any_element();
            }
            TagKind::UsedBy => {
                return boxed(p.frame, p.accent)
                    .rounded(px(2.))
                    .border_1()
                    .border_color(p.panel)
                    .child(self.text)
                    .into_any_element();
            }
            _ => {}
        }
        let (bg, fg) = match self.kind {
            TagKind::Neutral => (p.panel, p.muted_text),
            TagKind::Accent => (p.accent_tint, p.accent),
            TagKind::Success => (p.success_tint, p.green),
            TagKind::Warning => (p.warning_tint, p.yellow),
            TagKind::Danger => (p.danger_tint, p.red),
            TagKind::SetHere => (p.selected, p.accent),
            _ => unreachable!("boxed"),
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
            .into_any_element()
    }
}
