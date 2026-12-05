//! Popovers, and the surface they share with tooltips.

use std::rc::Rc;

use gpui_kit::component::Selectable;
use gpui_kit::component::popover::{Popover as KitPopover, PopoverState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::theme::ActivePalette as _;

type Content = Rc<dyn Fn(&Entity<PopoverState>, &mut Window, &mut App) -> AnyElement>;
type OpenHandler = Box<dyn Fn(&bool, &mut Window, &mut App)>;

/// The soft shadow of popovers, tooltips and dialogs: 0 8 24, `shadow`.
pub(super) fn shadow(cx: &App) -> Vec<BoxShadow> {
    vec![BoxShadow {
        color: cx.palette().shadow,
        offset: point(px(0.), px(8.)),
        blur_radius: px(24.),
        spread_radius: px(0.),
        inset: false,
    }]
}

/// A popover (kit `Popover`): `background`, `strong_border`, radius 8, soft shadow. No padding: the
/// content sets its own. The trigger is a [`super::Button`] or another `Selectable` element; with
/// `open` set, `on_open_change` has to pass the new value back.
#[derive(IntoElement)]
pub struct Popover {
    id: ElementId,
    open: Option<bool>,
    trigger: Option<Box<dyn FnOnce(KitPopover) -> KitPopover>>,
    content: Option<Content>,
    on_open_change: Option<OpenHandler>,
    /// Moves the surface right of the trigger's left edge.
    pub(super) indent: Pixels,
    /// The gap under the trigger; negative overlaps it. `None` is the kit's.
    pub(super) offset: Option<Pixels>,
}

impl Popover {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            open: None,
            trigger: None,
            content: None,
            on_open_change: None,
            indent: px(0.),
            offset: None,
        }
    }

    pub fn open(mut self, open: bool) -> Self {
        self.open = Some(open);
        self
    }

    pub fn trigger(mut self, trigger: impl Selectable + IntoElement + 'static) -> Self {
        self.trigger = Some(Box::new(move |popover| popover.trigger(trigger)));
        self
    }

    pub fn content<E: IntoElement>(
        self,
        content: impl Fn(&mut Window, &mut App) -> E + 'static,
    ) -> Self {
        self.content_with_state(move |_, window, cx| content(window, cx))
    }

    /// [`Popover::content`] for content that closes the popover itself.
    pub(super) fn content_with_state<E: IntoElement>(
        mut self,
        content: impl Fn(&Entity<PopoverState>, &mut Window, &mut App) -> E + 'static,
    ) -> Self {
        self.content = Some(Rc::new(move |state, window, cx| {
            content(state, window, cx).into_any_element()
        }));
        self
    }

    pub fn on_open_change(
        mut self,
        handler: impl Fn(&bool, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_open_change = Some(Box::new(handler));
        self
    }
}

impl RenderOnce for Popover {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let indent = self.indent;
        let popover = KitPopover::new(self.id)
            // The kit's own surface has another border and shadow.
            .appearance(false)
            .when_some(self.offset, |popover, offset| popover.offset(offset))
            .when_some(self.open, |popover, open| popover.open(open))
            .when_some(self.on_open_change, |popover, handler| {
                popover.on_open_change(handler)
            })
            .when_some(self.content, |popover, content| {
                popover.content(move |_, window, cx| {
                    let state = cx.entity();
                    let p = cx.palette();
                    div()
                        .ml(indent)
                        .bg(p.background)
                        .text_color(p.text)
                        .border_1()
                        .border_color(p.strong_border)
                        .rounded(px(8.))
                        .shadow(shadow(cx))
                        .child(content(&state, window, cx))
                })
            });
        match self.trigger {
            Some(trigger) => trigger(popover),
            None => popover,
        }
    }
}
