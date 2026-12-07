//! The DPI scale of the DPI page.
//!
//! Custom: five dots on a log scale, which the kit's slider has no way to draw. Each dot has its DPI
//! over it and can be dragged.

use std::rc::Rc;

use gpui_kit::base::ElementExt as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::button::bare;
use crate::assets::MONO_FONT;
use crate::theme::ActivePalette as _;

/// The ticks, at quarters of the scale.
const TICKS: [&str; 5] = ["100", "400", "1,600", "6,400", "25,600"];

/// A 12 mono character's width, and the room kept between labels.
// shortcut: a fixed width per character, not measured text; measure it if the font changes.
const CHAR_W: f32 = 7.2;
const LABEL_GAP: f32 = 6.;
const LABEL_H: f32 = 16.;

type ClickHandler = Rc<dyn Fn(u8, &mut Window, &mut App)>;
type DragHandler = Rc<dyn Fn(u8, f32, &mut Window, &mut App)>;

/// One stage on the scale.
pub struct ScaleDot {
    pub stage: u8,
    pub dpi: u16,
    /// From 0, the left end, to 1.
    pub position: f32,
    /// Filled.
    pub default: bool,
    /// The mouse is at this DPI: its label is underlined.
    pub active: bool,
}

/// What the scale knows between frames: how wide it is, and the dot being dragged.
#[derive(Default)]
pub struct ScaleState {
    width: f32,
    /// The stage dragged and where the pointer is, from 0 to 1.
    pub drag: Option<(u8, f32)>,
}

/// The drag of one dot, which has no picture of its own.
#[derive(Clone)]
struct DotDrag(u8);

impl Render for DotDrag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Empty
    }
}

/// The line each label is on, 0 being next to the dots, so that no two labels overlap and no raised
/// label's arrow runs through another label. `centers` and `widths` are in pixels, by dot.
/// Where dots are too close for an arrow to clear the labels, the arrow is let cross one.
pub fn label_lanes(centers: &[f32], widths: &[f32]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..centers.len()).collect();
    order.sort_by(|&a, &b| centers[a].total_cmp(&centers[b]));
    let overlap = |i: usize, j: usize| {
        (centers[i] - centers[j]).abs() < (widths[i] + widths[j]) / 2. + LABEL_GAP
    };
    let covers = |i: usize, x: f32| (centers[i] - x).abs() < widths[i] / 2. + LABEL_GAP;
    let mut lane = vec![0; centers.len()];
    let mut placed: Vec<usize> = Vec::new();
    for &j in &order {
        let clear = |k: usize| {
            placed.iter().all(|&i| match lane[i].cmp(&k) {
                std::cmp::Ordering::Equal => !overlap(i, j),
                std::cmp::Ordering::Less => !covers(i, centers[j]),
                std::cmp::Ordering::Greater => !covers(j, centers[i]),
            })
        };
        let free = |k: usize| placed.iter().all(|&i| lane[i] != k || !overlap(i, j));
        let fits = (0..=placed.len()).find(|&k| clear(k));
        let k = fits.or_else(|| (0..).find(|&k| free(k)));
        lane[j] = k.unwrap_or(0);
        placed.push(j);
    }
    lane
}

/// A 3 high `panel` line with a 10 dot per stage, `accent` ringed and filled for the default, its
/// DPI over it (underlined when active, raised with an arrow when it would overlap another), and the
/// ticks under it in 12 mono. A dot is a button with the id `("dpi-dot", stage)`. A click on a dot
/// is `on_click`; a drag sends the stage and where it was let go (0 to 1) to `on_drag`, once. Without
/// `on_click` the dots aren't Tab stops.
#[derive(IntoElement)]
pub struct DpiScale {
    dots: Vec<ScaleDot>,
    state: Entity<ScaleState>,
    on_click: Option<ClickHandler>,
    on_drag: Option<DragHandler>,
}

impl DpiScale {
    pub fn new(dots: Vec<ScaleDot>, state: &Entity<ScaleState>) -> Self {
        Self {
            dots,
            state: state.clone(),
            on_click: None,
            on_drag: None,
        }
    }

    pub fn on_click(mut self, handler: impl Fn(u8, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }

    pub fn on_drag(mut self, handler: impl Fn(u8, f32, &mut Window, &mut App) + 'static) -> Self {
        self.on_drag = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for DpiScale {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = cx.palette().clone();
        let none = transparent_black();
        let width = self.state.read(cx).width;
        let centers: Vec<f32> = self.dots.iter().map(|d| d.position * width).collect();
        let widths: Vec<f32> = (self.dots.iter())
            .map(|d| d.dpi.to_string().len() as f32 * CHAR_W)
            .collect();
        // Before the first frame has measured the scale, nothing is known to overlap.
        let lanes = if width > 0. {
            label_lanes(&centers, &widths)
        } else {
            vec![0; self.dots.len()]
        };
        let top = lanes.iter().max().map_or(0, |&k| k) as f32 * LABEL_H;
        let draggable = self.on_drag.is_some();

        let dots = self.dots.iter().zip(&lanes).map(|(dot, &lane)| {
            let id = ("dpi-dot", usize::from(dot.stage));
            let handler = self.on_click.clone();
            let stage = dot.stage;
            let ring = div()
                .size(px(10.))
                .rounded_full()
                .border(px(1.5))
                .border_color(p.accent)
                .bg(if dot.default { p.accent } else { p.background });
            let button = bare(id, [none, p.accent, none, none], none, cx)
                .w(px(16.))
                .h(px(16.))
                .p_0()
                .accessibility_label(format!("{} DPI, stage {}", dot.dpi, dot.stage))
                // A dot that does nothing is not a place for Tab.
                .tab_stop(handler.is_some())
                .when_some(handler, |button, handler| {
                    button.on_click(move |_, window, cx| handler(stage, window, cx))
                })
                .child(ring);
            let dot_x = relative(dot.position);
            let draggable_dot = div()
                .id(("dpi-grab", usize::from(dot.stage)))
                .when(draggable, |d| {
                    d.on_drag(DotDrag(stage), |drag, _, _, cx| {
                        cx.stop_propagation();
                        cx.new(|_| drag.clone())
                    })
                })
                .child(button);
            let label = div()
                .font_family(MONO_FONT)
                .text_size(px(12.))
                .line_height(px(LABEL_H))
                .when(dot.active, |label| label.underline())
                .child(dot.dpi.to_string());
            // The arrow of a raised label: a stem down to the dot, ending in a point.
            let arrow = (lane > 0).then(|| {
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .child(
                        div()
                            .w(px(1.))
                            .h(px(LABEL_H * lane as f32 - 3.))
                            .bg(p.muted_text),
                    )
                    .child(
                        div()
                            .text_size(px(8.))
                            .line_height(px(6.))
                            .text_color(p.muted_text)
                            .child("▾"),
                    )
            });
            // Its ring sits just above the line, as the design draws it; its label above that, or
            // a raised one with its arrow ending at the ring.
            let above = div()
                .absolute()
                .bottom(px(if lane == 0 { 20. } else { 17. }))
                .left(dot_x)
                .ml(px(-30.))
                .w(px(60.))
                .flex()
                .flex_col()
                .items_center()
                .child(label)
                .children(arrow);
            let grab = div()
                .absolute()
                .top(px(4.))
                .left(dot_x)
                .ml(px(-8.))
                .child(draggable_dot);
            (above, grab)
        });
        let (labels, grabs): (Vec<_>, Vec<_>) = dots.unzip();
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
        let release = {
            let state = self.state.clone();
            let on_drag = self.on_drag.clone();
            move |_: &MouseUpEvent, window: &mut Window, cx: &mut App| {
                let drag = state.update(cx, |state, cx| {
                    cx.notify();
                    state.drag.take()
                });
                if let (Some((stage, position)), Some(on_drag)) = (drag, &on_drag) {
                    on_drag(stage, position, window, cx);
                }
            }
        };
        let track = div()
            .id("dpi-scale")
            .relative()
            .h(px(24.))
            .child(line)
            .children(labels)
            .children(grabs)
            .on_prepaint({
                let state = self.state.clone();
                // Only when it changed: an update while the window draws renders every view that
                // reads the state again.
                move |bounds, _, cx| {
                    let width = f32::from(bounds.size.width);
                    if state.read(cx).width != width {
                        state.update(cx, |state, cx| {
                            state.width = width;
                            cx.notify();
                        });
                    }
                }
            })
            .when(draggable, |track| {
                track
                    .on_drag_move(window.listener_for(
                        &self.state,
                        |state, event: &DragMoveEvent<DotDrag>, _, cx| {
                            let DotDrag(stage) = *event.drag(cx);
                            let bounds = event.bounds;
                            let x = event.event.position.x - bounds.left();
                            let position = (x / bounds.size.width).clamp(0., 1.);
                            state.drag = Some((stage, position));
                            cx.notify();
                        },
                    ))
                    .on_mouse_up(MouseButton::Left, release.clone())
                    .on_mouse_up_out(MouseButton::Left, release)
            });
        div()
            .pt(px(LABEL_H + top))
            .pb(px(4.))
            .child(track)
            .child(ticks)
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: it brings in gpui's `test` attribute.
    use super::{CHAR_W, label_lanes};

    const W: f32 = 4. * CHAR_W;

    #[test]
    fn labels_that_fit_stay_on_one_line() {
        assert_eq!(label_lanes(&[0., 100., 200.], &[W; 3]), [0, 0, 0]);
    }

    #[test]
    fn a_label_that_would_overlap_goes_up_and_the_dots_far_apart_stay() {
        // 26 apart: the labels (29 wide) would overlap, and the arrow of the second clears the first.
        assert_eq!(label_lanes(&[100., 126., 400.], &[W; 3]), [0, 1, 0]);
        // The order the dots are given in doesn't matter.
        assert_eq!(label_lanes(&[400., 126., 100.], &[W; 3]), [0, 1, 0]);
    }

    #[test]
    fn dots_on_top_of_each_other_still_get_separate_lines() {
        let lanes = label_lanes(&[100., 100., 100.], &[W; 3]);
        assert_eq!(lanes, [0, 1, 2]);
    }
}
