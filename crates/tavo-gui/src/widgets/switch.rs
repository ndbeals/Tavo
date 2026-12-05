//! The switch.

use gpui_kit::component::switch::Switch as KitSwitch;
use gpui_kit::component::{Disableable as _, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

type ChangeHandler = Box<dyn Fn(&bool, &mut Window, &mut App)>;

/// A switch (kit `Switch`, small): 28x16, `accent` when on, `border` when off. `on_change` gets
/// the new value; the caller passes it back in.
#[derive(IntoElement)]
pub struct Switch {
    id: ElementId,
    on: bool,
    disabled: bool,
    on_change: Option<ChangeHandler>,
}

impl Switch {
    pub fn new(id: impl Into<ElementId>, on: bool) -> Self {
        Self {
            id: id.into(),
            on,
            disabled: false,
            on_change: None,
        }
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

impl RenderOnce for Switch {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        KitSwitch::new(self.id)
            .checked(self.on)
            .small()
            .disabled(self.disabled)
            .when_some(self.on_change, |switch, handler| switch.on_change(handler))
    }
}
