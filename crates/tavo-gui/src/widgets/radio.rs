//! The radio button.

use gpui_kit::component::Disableable as _;
use gpui_kit::component::radio::Radio as KitRadio;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

type ChangeHandler = Box<dyn Fn(&bool, &mut Window, &mut App)>;

/// A radio button (kit `Radio`): a 14 circle, `accent` with the kit's check mark when on,
/// `border` when off, and an optional 13 `label` 8 to its right that clicks too. `on_change` gets
/// the value asked for; the caller passes it back in.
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
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        KitRadio::new(self.id)
            .checked(self.checked)
            .disabled(self.disabled)
            .when_some(self.label, |radio, label| {
                radio
                    .accessibility_label(label.clone())
                    .child(div().text_size(px(13.)).line_height(px(18.)).child(label))
            })
            .when_some(self.on_change, |radio, handler| radio.on_change(handler))
    }
}
