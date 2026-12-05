//! The radio button.
//!
//! Not the kit's `Radio`: that marks the chosen one with a check mark, screen 13 with a dot, and
//! nothing changes it.

use gpui_kit::component::Disableable as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::button::bare;
use super::dimmed::self_dim;
use crate::theme::ActivePalette as _;

type ChangeHandler = Box<dyn Fn(&bool, &mut Window, &mut App)>;

/// A radio button: a 14 circle, `accent` with a 6 dot in `text` when on, a `border` ring when
/// off, and an optional 13 `label` 6 to its right that clicks too. `on_change` gets the value
/// asked for; the caller passes it back in.
#[derive(IntoElement)]
pub struct Radio {
    id: ElementId,
    checked: bool,
    label: Option<SharedString>,
    disabled: bool,
    on_change: Option<ChangeHandler>,
}

impl Radio {
    pub fn new(id: impl Into<ElementId>, checked: bool) -> Self {
        Self {
            id: id.into(),
            checked,
            label: None,
            disabled: false,
            on_change: None,
        }
    }

    /// Also its accessible name; give one unless something else names it.
    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn on_change(mut self, handler: impl Fn(&bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Box::new(handler));
        self
    }
}

impl RenderOnce for Radio {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = cx.palette();
        let none = transparent_black();
        let checked = self.checked;
        let circle = div()
            .flex_none()
            .size(px(14.))
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .map(|circle| match checked {
                true => circle
                    .bg(p.accent)
                    .child(div().size(px(6.)).rounded_full().bg(p.text)),
                false => circle.border_1().border_color(p.border),
            });
        let label = self
            .label
            .clone()
            .map(|label| div().text_size(px(13.)).line_height(px(18.)).child(label));
        bare(self.id, [none, p.text, none, none], none, cx)
            .h(px(18.))
            .p_0()
            .flex_none()
            .toggled(checked)
            .disabled(self.disabled)
            .when(self_dim(self.disabled), |radio| radio.opacity(0.5))
            .when_some(self.label, |radio, label| radio.accessibility_label(label))
            .when_some(self.on_change, |radio, handler| {
                radio.on_click(move |_, window, cx| handler(&true, window, cx))
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(circle)
                    .children(label),
            )
    }
}
