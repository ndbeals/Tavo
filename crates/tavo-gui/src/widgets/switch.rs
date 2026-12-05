//! The switch.

use std::rc::Rc;

use gpui_kit::component::switch::Switch as KitSwitch;
use gpui_kit::component::{Disableable as _, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

type ChangeHandler = Rc<dyn Fn(&bool, &mut Window, &mut App)>;

/// A switch (kit `Switch`, small): 28x16, `accent` when on, `border` when off, and an optional
/// 13 `label` 10 to its right that clicks too. `on_change` gets the new value; the caller passes
/// it back in.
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
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let (on, disabled) = (self.on, self.disabled);
        let text_id = ElementId::NamedChild(self.id.clone().into(), "label".into());
        // The kit's own label is its 12.25 text.
        let text = self.label.clone().map(|label| {
            let handler = self.on_change.clone().filter(|_| !disabled);
            div()
                .id(text_id)
                .text_size(px(13.))
                .line_height(px(18.))
                .when(disabled, |text| text.opacity(0.5))
                .when_some(handler, |text, handler| {
                    text.on_click(move |_, window, cx| handler(&!on, window, cx))
                })
                .child(label)
        });
        let switch = KitSwitch::new(self.id)
            .checked(on)
            .small()
            .disabled(disabled)
            .when_some(self.name.or(self.label), |switch, name| {
                switch.accessibility_label(name)
            })
            .when_some(self.on_change, |switch, handler| {
                switch.on_change(move |on, window, cx| handler(on, window, cx))
            });
        div()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(switch)
            .children(text)
    }
}
