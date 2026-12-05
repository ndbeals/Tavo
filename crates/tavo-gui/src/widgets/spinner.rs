//! The spinner.

use gpui_kit::component::Sizable as _;
use gpui_kit::component::spinner::Spinner as KitSpinner;
use gpui_kit::*;

use crate::theme::ActivePalette as _;

/// A spinner (kit `Spinner`): 16, `accent`.
#[derive(IntoElement)]
pub struct Spinner;

impl Spinner {
    pub fn new() -> Self {
        Spinner
    }
}

impl RenderOnce for Spinner {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        KitSpinner::new()
            .with_size(px(16.))
            .color(cx.palette().accent)
    }
}
