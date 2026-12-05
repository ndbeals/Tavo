//! The segmented control, also used for tabs.
//!
//! Not the kit's `TabBar::segmented`: its heights are fixed at 24 or 32 and its sliding pill always
//! paints the page background, so it can't be 28 high with an `accent` label on `selected`.

use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::component::Disableable as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::button::bare;
use super::dimmed::self_dim;
use crate::assets::MONO_FONT;
use crate::theme::ActivePalette as _;

type ChangeHandler = Rc<dyn Fn(usize, &mut Window, &mut App)>;

/// A segmented control: 28 high, track `frame` with a `panel` hairline (radius 6), 24 segments (radius 4, 13/500), the
/// active one `selected` with `accent` text, the others `muted_text`. Segment ids are
/// `(id, label)`, so labels must differ. `on_change` gets the clicked index, also the active one's.
/// [`Segmented::mono`] is for values: 12 mono, padding 12, a `panel` track. [`Segmented::muted`]
/// shows a value that isn't set here: the active label in `text`, and nothing clicks.
/// [`Segmented::fill`] spans its container in equal segments with no gap (screen 14).
/// [`Segmented::small`] has 11/600 labels (screen 15).
#[derive(IntoElement)]
pub struct Segmented {
    id: ElementId,
    labels: Vec<SharedString>,
    selected: usize,
    disabled: bool,
    mono: bool,
    muted: bool,
    fill: bool,
    small: bool,
    on_change: Option<ChangeHandler>,
}

impl Segmented {
    pub fn new(id: impl Into<ElementId>, labels: &[SharedString], selected: usize) -> Self {
        Self {
            id: id.into(),
            labels: labels.to_vec(),
            selected,
            disabled: false,
            mono: false,
            muted: false,
            fill: false,
            small: false,
            on_change: None,
        }
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn mono(mut self) -> Self {
        self.mono = true;
        self
    }

    pub fn muted(mut self, muted: bool) -> Self {
        self.muted = muted;
        self
    }

    pub fn fill(mut self) -> Self {
        self.fill = true;
        self
    }

    pub fn small(mut self) -> Self {
        self.small = true;
        self
    }

    pub fn on_change(mut self, handler: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for Segmented {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = cx.palette().clone();
        let parent = Arc::new(self.id.clone());
        let (mono, muted, fill) = (self.mono, self.muted, self.fill);
        let small = self.small;
        let segments = self.labels.into_iter().enumerate().map(|(ix, label)| {
            let active = ix == self.selected;
            let colors = if muted {
                let (bg, fg) = match active {
                    true => (p.selected, p.text),
                    false => (transparent_black(), p.muted_text),
                };
                [bg, fg, bg, bg]
            } else if active {
                [p.selected, p.accent, p.selected, p.selected]
            } else {
                [transparent_black(), p.muted_text, p.panel_hover, p.selected]
            };
            let id = ElementId::NamedChild(parent.clone(), label.clone());
            let handler = self.on_change.clone();
            bare(id, colors, transparent_black(), cx)
                .h(px(24.))
                .when(fill, |segment| segment.flex_1())
                .px(px(if mono { 12. } else { 8. }))
                .rounded(px(4.))
                .toggled(active)
                .disabled(self.disabled || muted)
                .accessibility_label(label.clone())
                .when_some(handler.filter(|_| !muted), |segment, handler| {
                    segment.on_click(move |_, window, cx| handler(ix, window, cx))
                })
                .child(
                    div()
                        .text_size(px(13.))
                        .line_height(px(18.))
                        .map(|text| match mono {
                            true => text.font_family(MONO_FONT).text_size(px(12.)),
                            false => text.font_weight(FontWeight::MEDIUM),
                        })
                        .when(small, |text| {
                            text.text_size(px(11.)).font_weight(FontWeight::SEMIBOLD)
                        })
                        .child(label),
                )
        });
        div()
            .id(self.id)
            .flex()
            .flex_none()
            .items_center()
            .h(px(28.))
            // With the hairline, 2 around the 24 segments.
            .p(px(1.))
            .border_1()
            .border_color(p.panel)
            .gap(px(2.))
            // Values: 2 at the sides and none between, as screen 13 has them.
            .when(mono, |track| track.px(px(2.)).gap_0())
            .when(fill, |track| track.w_full().px(px(2.)).gap_0())
            .rounded(px(6.))
            .bg(if mono { p.panel.opacity(0.6) } else { p.frame })
            .when(self_dim(self.disabled), |track| track.opacity(0.5))
            .children(segments)
    }
}
