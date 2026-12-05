//! The DPI scale of the DPI page.
//!
//! Custom: five labelled dots on a log scale, which the kit's slider has no way to draw.

use std::rc::Rc;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::button::bare;
use crate::assets::MONO_FONT;
use crate::theme::ActivePalette as _;

/// The ticks, at quarters of the scale.
const TICKS: [&str; 5] = ["100", "400", "1,600", "6,400", "25,600"];

type ClickHandler = Rc<dyn Fn(u8, &mut Window, &mut App)>;

/// One stage on the scale.
pub struct ScaleDot {
    pub stage: u8,
    /// From 0, the left end, to 1.
    pub position: f32,
    /// Filled.
    pub default: bool,
}

/// A 3 high `panel` line with a 10 dot per stage, `accent` ringed and filled for the default,
/// its number above it, and the ticks under it in 12 mono. 68 high. A dot is a button with the id
/// `("dpi-dot", stage)`; the scale only shows values, it doesn't set them. Without `on_click`
/// the dots aren't Tab stops.
#[derive(IntoElement)]
pub struct DpiScale {
    dots: Vec<ScaleDot>,
    on_click: Option<ClickHandler>,
}

impl DpiScale {
    pub fn new(dots: Vec<ScaleDot>) -> Self {
        Self {
            dots,
            on_click: None,
        }
    }

    pub fn on_click(mut self, handler: impl Fn(u8, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for DpiScale {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = cx.palette().clone();
        let none = transparent_black();
        let dots = self.dots.into_iter().map(|dot| {
            let id = ("dpi-dot", usize::from(dot.stage));
            let handler = self.on_click.clone();
            let ring = div()
                .size(px(10.))
                .rounded_full()
                .border(px(1.5))
                .border_color(p.accent)
                .bg(if dot.default { p.accent } else { p.background });
            let button = bare(id, [none, p.accent, none, none], none, cx)
                .w(px(16.))
                .h(px(30.))
                .p_0()
                .accessibility_label(format!("Stage {}", dot.stage))
                // A dot that does nothing is not a place for Tab.
                .tab_stop(handler.is_some())
                .when_some(handler, |button, handler| {
                    button.on_click(move |_, window, cx| handler(dot.stage, window, cx))
                })
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(px(4.))
                        .child(
                            div()
                                .font_family(MONO_FONT)
                                .text_size(px(12.))
                                .line_height(px(16.))
                                .child(dot.stage.to_string()),
                        )
                        .child(ring),
                );
            // Its ring sits just above the line, as the design draws it.
            div()
                .absolute()
                .top(px(-16.))
                .left(relative(dot.position))
                .ml(px(-8.))
                .child(button)
        });
        let line = div()
            .absolute()
            .top(px(11.))
            .left_0()
            .right_0()
            .h(px(3.))
            .rounded_full()
            .bg(p.panel);
        let ticks = div()
            .flex()
            .justify_between()
            .mt(px(4.))
            .font_family(MONO_FONT)
            .text_size(px(12.))
            .line_height(px(16.))
            .text_color(p.muted_text)
            .children(TICKS);
        div()
            .pt(px(16.))
            .pb(px(4.))
            .child(div().relative().h(px(24.)).child(line).children(dots))
            .child(ticks)
    }
}
