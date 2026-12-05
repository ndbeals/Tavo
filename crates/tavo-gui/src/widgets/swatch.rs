//! Colour swatches. Custom: they show data colours, and the kit's `ColorPicker` is a popover the
//! design doesn't have.

use gpui_kit::component::Selectable as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::button::bare;
use crate::theme::ActivePalette as _;

type ClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// A swatch: a 20 square, radius 4, `strong_border` hairline, filled with exactly the colour given
/// (data, never themed). Selected: a 2 edge in `text`. Its accessible name is the `#RRGGBB`.
/// [`Swatch::small`] is screen 14's preset: 16, radius 3, a `border` hairline.
#[derive(IntoElement)]
pub struct Swatch {
    id: ElementId,
    rgb: [u8; 3],
    selected: bool,
    small: bool,
    on_click: Option<ClickHandler>,
}

impl Swatch {
    pub fn new(id: impl Into<ElementId>, rgb: [u8; 3]) -> Self {
        Self {
            id: id.into(),
            rgb,
            selected: false,
            small: false,
            on_click: None,
        }
    }

    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    pub fn small(mut self) -> Self {
        self.small = true;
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

impl RenderOnce for Swatch {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = cx.palette();
        let [r, g, b] = self.rgb;
        let channel = |value: u8| f32::from(value) / 255.;
        let color: Hsla = Rgba {
            r: channel(r),
            g: channel(g),
            b: channel(b),
            a: 1.,
        }
        .into();
        // Not the accent: it is one of the colours a swatch can show.
        let edge = match () {
            _ if self.selected => p.text,
            _ if self.small => p.border,
            _ => p.strong_border,
        };
        let (size, radius) = if self.small { (16., 3.) } else { (20., 4.) };
        bare(self.id, [color; 4], edge, cx)
            .size(px(size))
            .flex_none()
            .p_0()
            .rounded(px(radius))
            .map(|swatch| match self.selected {
                true => swatch.border_2(),
                false => swatch.border_1(),
            })
            .toggled(self.selected)
            .accessibility_label(format!("#{r:02X}{g:02X}{b:02X}"))
            // One that does nothing is not a place for Tab.
            .tab_stop(self.on_click.is_some())
            .when_some(self.on_click, |swatch, handler| swatch.on_click(handler))
    }
}
