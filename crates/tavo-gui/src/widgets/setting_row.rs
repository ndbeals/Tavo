//! Settings' form rows. Custom: the kit's `setting` forces a resizable 250 list with search and
//! can't fix the label column.

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::theme::ActivePalette as _;

/// A form row: padding 4 above and below, a 260 label column (13 `label`, 12 `muted_text` `hint`
/// under it, 16 on its right), then the controls in a line, 8 apart, 28 high. The 680 maximum width
/// of the form is the page's.
#[derive(IntoElement)]
pub struct SettingRow {
    label: SharedString,
    hint: Option<SharedString>,
    controls: Vec<AnyElement>,
}

impl SettingRow {
    pub fn new(label: impl Into<SharedString>) -> Self {
        Self {
            label: label.into(),
            hint: None,
            controls: Vec::new(),
        }
    }

    pub fn hint(mut self, text: impl Into<SharedString>) -> Self {
        self.hint = Some(text.into());
        self
    }

    /// Adds a control; call it again for the next one.
    pub fn control(mut self, control: impl IntoElement) -> Self {
        self.controls.push(control.into_any_element());
        self
    }
}

impl RenderOnce for SettingRow {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let muted = cx.palette().muted_text;
        let label = div()
            .w(px(260.))
            .flex_none()
            .pt(px(5.))
            .pr(px(16.))
            .child(
                div()
                    .text_size(px(13.))
                    .line_height(px(18.))
                    .child(self.label),
            )
            .when_some(self.hint, |label, hint| {
                label.child(
                    div()
                        .mt(px(1.))
                        .text_size(px(12.))
                        .line_height(px(16.))
                        .text_color(muted)
                        .child(hint),
                )
            });
        div().flex().items_start().py(px(4.)).child(label).child(
            div()
                .flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .gap(px(8.))
                .min_h(px(28.))
                .children(self.controls),
        )
    }
}
