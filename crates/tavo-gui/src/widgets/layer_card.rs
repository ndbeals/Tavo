//! A profile of an inheritance chain, as a card to click. Custom: the kit has no card button.

use gpui_kit::component::{Disableable as _, Selectable as _};
use gpui_kit::*;

use super::button::bare;
use crate::theme::ActivePalette as _;

type ClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// 32 high, radius 6: a dot and a hairline in the profile's colour, the label in it too.
/// Selected: a tint of the colour behind.
#[derive(IntoElement)]
pub struct LayerCard {
    id: ElementId,
    label: SharedString,
    colour: Hsla,
    selected: bool,
    disabled: bool,
    on_click: Option<ClickHandler>,
}

impl LayerCard {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>, colour: Hsla) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            colour,
            selected: false,
            disabled: false,
            on_click: None,
        }
    }

    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Box::new(handler));
        self
    }
}

impl RenderOnce for LayerCard {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = cx.palette();
        let colour = self.colour;
        let rest = match self.selected {
            true => colour.opacity(0.18),
            false => p.frame,
        };
        let colors = [rest, colour, colour.opacity(0.1), colour.opacity(0.18)];
        let mut card = bare(self.id, colors, colour, cx)
            .h(px(32.))
            .px(px(10.))
            .border_1()
            .rounded(px(6.))
            .toggled(self.selected)
            .disabled(self.disabled)
            .accessibility_label(self.label.clone())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .text_size(px(13.))
                    .line_height(px(18.))
                    .whitespace_nowrap()
                    .child(div().size(px(8.)).flex_none().rounded_full().bg(colour))
                    .child(self.label),
            );
        if let Some(handler) = self.on_click {
            card = card.on_click(handler);
        }
        card
    }
}
