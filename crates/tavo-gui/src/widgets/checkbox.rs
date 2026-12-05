//! The checkbox.

use gpui_kit::component::Disableable as _;
use gpui_kit::component::checkbox::Checkbox as KitCheckbox;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::dimmed::undim;
use crate::theme::ActivePalette as _;

type ChangeHandler = Box<dyn Fn(&bool, &mut Window, &mut App)>;

/// A checkbox (kit `Checkbox`): a 14 box, radius 4, `accent` when checked, `border` when not, and
/// an optional 13 `label` 8 to its right that clicks too. `on_change` gets the new value; the
/// caller passes it back in.
#[derive(IntoElement)]
pub struct Checkbox {
    id: ElementId,
    checked: bool,
    label: Option<SharedString>,
    disabled: bool,
    on_change: Option<ChangeHandler>,
}

impl Checkbox {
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

impl RenderOnce for Checkbox {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        // The kit mutes a disabled label.
        let full = undim(self.disabled).then(|| cx.palette().text);
        KitCheckbox::new(self.id)
            .checked(self.checked)
            .disabled(self.disabled)
            .when_some(self.label, |checkbox, label| {
                checkbox.accessibility_label(label.clone()).child(
                    div()
                        .text_size(px(13.))
                        .line_height(px(18.))
                        .when_some(full, |label, colour| label.text_color(colour))
                        .child(label),
                )
            })
            .when_some(self.on_change, |checkbox, handler| {
                checkbox.on_change(handler)
            })
    }
}
