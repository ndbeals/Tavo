//! The select.

use gpui_kit::component::Disableable as _;
use gpui_kit::component::searchable_list::{SearchableListDelegate, SearchableListItem};
use gpui_kit::component::select::{Select as KitSelect, SelectState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::dimmed::{self_dim, undim};
use crate::assets::MONO_FONT;
use crate::theme::ActivePalette as _;

/// A select row that may be shown but not picked.
#[derive(Clone)]
pub struct Choice {
    label: SharedString,
    off: bool,
}

impl Choice {
    pub fn new(label: impl Into<SharedString>, off: bool) -> Self {
        Choice {
            label: label.into(),
            off,
        }
    }
}

impl SearchableListItem for Choice {
    type Value = SharedString;

    fn title(&self) -> SharedString {
        self.label.clone()
    }

    fn value(&self) -> &SharedString {
        &self.label
    }

    fn disabled(&self) -> bool {
        self.off
    }
}

/// A select (kit `Select`): 28 high, radius 6, 13 text. `dot` draws a 6 status dot before the
/// value (the profile picker's green one). It fills its container's width.
///
/// The open list's rows are the kit's 12.25 text; it has no hook for them.
#[derive(IntoElement)]
pub struct Select<D>
where
    D: SearchableListDelegate + 'static,
    <D::Item as SearchableListItem>::Value: PartialEq + Clone,
{
    state: Entity<SelectState<D>>,
    dot: Option<Hsla>,
    placeholder: Option<SharedString>,
    disabled: bool,
    mini: bool,
    sunken: bool,
}

impl<D> Select<D>
where
    D: SearchableListDelegate + 'static,
    <D::Item as SearchableListItem>::Value: PartialEq + Clone,
{
    pub fn new(state: &Entity<SelectState<D>>) -> Self {
        Self {
            state: state.clone(),
            dot: None,
            placeholder: None,
            disabled: false,
            mini: false,
            sunken: false,
        }
    }

    pub fn dot(mut self, dot: Option<Hsla>) -> Self {
        self.dot = dot;
        self
    }

    /// What shows while nothing is selected.
    pub fn placeholder(mut self, text: impl Into<SharedString>) -> Self {
        self.placeholder = Some(text.into());
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// 22 high with 12 mono text: a choice within a list row ("in focus").
    pub fn mini(mut self) -> Self {
        self.mini = true;
        self
    }

    /// Filled with `frame`, as screen 16's "Inherits from".
    pub fn sunken(mut self) -> Self {
        self.sunken = true;
        self
    }
}

impl<D> RenderOnce for Select<D>
where
    D: SearchableListDelegate + 'static,
    <D::Item as SearchableListItem>::Value: PartialEq + Clone,
{
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = cx.palette();
        let fill = if self.sunken { p.frame } else { p.background };
        let height = px(if self.mini { 22. } else { 28. });
        let select = KitSelect::new(&self.state)
            // Midnight Ink; the kit tints its fields.
            .bg(fill)
            .text_size(px(13.))
            .when(self.mini, |select| {
                select
                    .h(height)
                    // The kit's padding leaves no room for "while running" at screen 16's width.
                    .pl(px(8.))
                    .pr(px(6.))
                    .font_family(MONO_FONT)
                    .text_size(px(12.))
            })
            .disabled(self.disabled)
            // Its value stays muted: the kit gives no hold on that.
            .when(undim(self.disabled), |select| select.opacity(1.))
            .when(self.dot.is_some(), |select| select.pl(px(20.)))
            .when_some(self.placeholder, |select, text| select.placeholder(text));
        // The kit has no slot before the value, so the dot is drawn over the padding.
        div()
            .relative()
            .w_full()
            .h(height)
            .child(select)
            .when_some(self.dot, |this, color| {
                this.child(
                    div()
                        .absolute()
                        .left(px(9.))
                        .top(px(11.))
                        .size(px(6.))
                        .rounded_full()
                        .bg(color)
                        .when(self_dim(self.disabled), |dot| dot.opacity(0.5)),
                )
            })
    }
}
