//! The switch.

use std::rc::Rc;

use gpui_kit::base::{Switch as BaseSwitch, SwitchThumb, SwitchTrack, spring};
use gpui_kit::component::{ActiveTheme as _, ThemeStyled as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::dimmed::self_dim;
use crate::theme::ActivePalette as _;

type ChangeHandler = Rc<dyn Fn(&bool, &mut Window, &mut App)>;

/// A switch (28x16): `accent` with a `background` knob when on, `border` with a `text` knob when
/// off, and an optional 13 `label` 10 to its right that clicks too. `on_change` gets the new value;
/// the caller passes it back in. Built on the base switch, not the kit's: the kit has one knob
/// colour for both states, and an off knob that dark can hardly be seen.
#[derive(IntoElement)]
pub struct Switch {
    id: ElementId,
    on: bool,
    label: Option<SharedString>,
    name: Option<SharedString>,
    disabled: bool,
    on_change: Option<ChangeHandler>,
}

impl Switch {
    pub fn new(id: impl Into<ElementId>, on: bool) -> Self {
        Self {
            id: id.into(),
            on,
            label: None,
            name: None,
            disabled: false,
            on_change: None,
        }
    }

    /// Also its accessible name; give one unless something else names it.
    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// Its accessible name, where text beside it already says what it is.
    pub fn name(mut self, name: impl Into<SharedString>) -> Self {
        self.name = Some(name.into());
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn on_change(mut self, handler: impl Fn(&bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for Switch {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (on, disabled) = (self.on, self.disabled);
        let text_id = ElementId::NamedChild(self.id.clone().into(), "label".into());
        let text = self.label.clone().map(|label| {
            let handler = self.on_change.clone().filter(|_| !disabled);
            div()
                .id(text_id)
                .text_size(px(13.))
                .line_height(px(18.))
                .when(self_dim(disabled), |text| text.opacity(0.5))
                .when_some(handler, |text, handler| {
                    text.on_click(move |_, window, cx| handler(&!on, window, cx))
                })
                .child(label)
        });
        let focus = window
            .use_keyed_state(self.id.clone(), cx, |_, cx| cx.focus_handle())
            .read(cx)
            .clone();
        // The knob rests 2 inside the 28 track and slides to 2 inside its other end.
        let travel = if on { px(12.) } else { px(0.) };
        let slide = spring(
            (self.id.clone(), "knob"),
            travel,
            cx.theme().motion_tokens().spring_move,
            window,
            cx,
        );
        let p = cx.palette();
        let track = if on { p.accent } else { p.border };
        let knob = match (on, disabled) {
            (true, _) => p.background,
            // A light knob at full strength would look as if it worked.
            (false, _) if self_dim(disabled) => p.text.opacity(0.5),
            (false, _) => p.text,
        };
        // Only the track fades when disabled: element opacity would show it through the knob.
        let track = match self_dim(disabled) {
            true => track.opacity(0.5),
            false => track,
        };
        let focused = focus.is_focused(window);
        let switch = BaseSwitch::new(self.id.clone())
            .checked(on)
            .disabled(disabled)
            .track_focus(&focus)
            .when_some(self.name.or(self.label), |switch, name| {
                switch.accessibility_label(name)
            })
            .when_some(self.on_change, |switch, handler| {
                switch.on_change(move |on, _, window, cx| handler(&on, window, cx))
            })
            .child(
                SwitchTrack::new((self.id.clone(), "track"))
                    .w(px(28.))
                    .h(px(16.))
                    .flex_shrink_0()
                    .rounded_full_style(cx)
                    .flex()
                    .items_center()
                    // A 1px border and 1px padding: the focus ring tints the border.
                    .border_1()
                    .border_color(transparent_black())
                    .p(px(1.))
                    .bg(track)
                    .when(focused, |track| track.focus_ring_style(window, cx))
                    .child(
                        SwitchThumb::new(on)
                            .size(px(12.))
                            .relative()
                            .left(slide)
                            .rounded_full_style(cx)
                            .bg(knob),
                    ),
            );
        div()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(switch)
            .children(text)
    }
}
