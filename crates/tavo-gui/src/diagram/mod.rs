//! The mouse diagram: both drawings, a callout per button with its leader line, and the lighting.
//! Positions are screen 17's frame, scaled to the box given; the callouts' text scales with it.
//! [`Diagram::top_only`] is screen 14's: the top view alone, with no captions.

mod layout;
mod paths;

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use tavo_core::config::Route;

use crate::assets::MONO_FONT;
use crate::theme::{ActivePalette as _, Palette};
use crate::widgets::{MenuEntry, with_context_menu};
use layout::{DRAWING, Fit, Shape, View};
use paths::{Part, Point as FramePoint, Segment};

/// The smallest the text scales to: 13 text stays 10 px in a small frame, where the callouts
/// spread into the margins the drawing leaves.
const MIN_TEXT: f32 = 10. / 13.;

type OnSelect = Rc<dyn Fn(u8, &mut Window, &mut App)>;

/// What a right click offers: the rows for the G-key under it, or for none when it fell between.
pub type OnMenu = Rc<dyn Fn(Option<u8>, &mut App) -> Vec<MenuEntry>>;

/// What a button is bound to, beside the drawing.
#[derive(Clone, Debug)]
pub struct Callout {
    /// The G-key, 1 to 11.
    pub button: u8,
    pub label: SharedString,
    pub tag: Option<Route>,
    /// Set in the shown profile, not inherited.
    pub set_here: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Diagram {
    pub callouts: Vec<Callout>,
    pub selected: Option<u8>,
    pub pressed: Vec<u8>,
    /// Zone key to colour; a zone not listed draws unlit.
    pub lighting: Vec<(String, [u8; 3])>,
    /// Draws the top view alone, filling the box.
    pub top_only: bool,
    /// Only shows: nothing in it takes a click or the keyboard.
    pub disabled: bool,
}

impl Diagram {
    /// Fills its parent. A click on a callout or on a button's part, or Enter or Space on a
    /// focused callout, calls `on_select` with the G-key.
    pub fn element(
        self,
        on_select: impl Fn(u8, &mut Window, &mut App) + 'static,
    ) -> impl IntoElement {
        self.element_with_menu(on_select, None)
    }

    /// As [`Self::element`], and a right click selects the button under it and opens `on_menu`'s rows.
    pub fn element_with_menu(
        self,
        on_select: impl Fn(u8, &mut Window, &mut App) + 'static,
        on_menu: Option<OnMenu>,
    ) -> impl IntoElement {
        let on_select: OnSelect = Rc::new(on_select);
        // The callouts are laid out in here: where they go depends on the box's size.
        canvas(
            move |bounds, window, cx| {
                let size = (bounds.size.width.into(), bounds.size.height.into());
                let fit = match self.top_only {
                    true => Fit::top(size),
                    false => Fit::new(size),
                };
                let mut overlay = self.overlay(fit, bounds, on_select, on_menu, cx);
                let space = bounds.size.map(AvailableSpace::Definite);
                overlay.prepaint_as_root(bounds.origin, space, window, cx);
                (self, fit, overlay)
            },
            |bounds, (diagram, fit, mut overlay), window, cx| {
                diagram.paint(fit, bounds.origin, window, cx);
                overlay.paint(window, cx);
            },
        )
        .size_full()
    }

    fn is_selected(&self, button: Option<u8>) -> bool {
        button.is_some() && button == self.selected
    }

    fn is_pressed(&self, button: Option<u8>) -> bool {
        button.is_some_and(|button| self.pressed.contains(&button))
    }

    fn light(&self, part: &str) -> Option<Hsla> {
        let (_, [r, g, b]) = self
            .lighting
            .iter()
            .find(|(zone, _)| layout::zone_part(zone) == Some(part))?;
        let channel = |value: &u8| f32::from(*value) / 255.;
        let (r, g, b) = (channel(r), channel(g), channel(b));
        Some(Rgba { r, g, b, a: 1. }.into())
    }

    /// The drawings and the leader lines.
    fn paint(&self, fit: Fit, origin: Point<Pixels>, window: &mut Window, cx: &mut App) {
        let p = cx.palette().clone();
        let at = |point_in_frame: FramePoint| {
            let (x, y) = fit.to_box(point_in_frame);
            origin + point(px(x), px(y))
        };
        let shown = |shape: &&Shape| !self.top_only || shape.view == View::Top;
        for shape in DRAWING.iter().filter(shown) {
            self.paint_shape(shape, fit, &at, &p, window);
        }
        for callout in &self.callouts {
            let Some(line) = layout::leader(callout.button) else {
                continue;
            };
            let button = Some(callout.button);
            let lit = self.is_selected(button) || self.is_pressed(button);
            let (width, color) = match () {
                _ if lit => (1.4, p.accent),
                _ if callout.set_here => (1., p.text),
                _ => (1., p.diagram_line),
            };
            paint_leader(line, width, color, fit, &at, window);
        }
    }

    /// A part's lines, over its fill if it is lit, selected or pressed. Line widths don't scale.
    fn paint_shape(
        &self,
        shape: &Shape,
        fit: Fit,
        at: &impl Fn(FramePoint) -> Point<Pixels>,
        p: &Palette,
        window: &mut Window,
    ) {
        let Part { id, segments } = &shape.part;
        let (view, scale) = (shape.view, shape.view.scale() * fit.scale);
        let trace = |mut builder: PathBuilder, window: &mut Window, color: Hsla| {
            let at = |q| at(view.place(q));
            for &segment in segments {
                match segment {
                    Segment::Move(to) => builder.move_to(at(to)),
                    Segment::Line(to) => builder.line_to(at(to)),
                    Segment::Quad { ctrl, to } => builder.curve_to(at(to), at(ctrl)),
                    Segment::Arc {
                        radii,
                        rotation,
                        large,
                        sweep,
                        to,
                    } => {
                        let radii = point(px(radii.0 * scale), px(radii.1 * scale));
                        builder.arc_to(radii, px(rotation), large, sweep, at(to));
                    }
                    Segment::Close => builder.close(),
                }
            }
            // A path too small to tessellate is not drawn.
            if let Ok(path) = builder.build() {
                window.paint_path(path, color);
            }
        };
        // The DPI lights are short thick dashes.
        let dashes = id == "dpi-leds";
        let stroke = |width: f32| {
            let cap = if dashes {
                LineCap::Round
            } else {
                LineCap::Butt
            };
            PathBuilder::stroke(px(width)).with_style(PathStyle::Stroke(StrokeOptions {
                line_width: width,
                line_cap: cap,
                line_join: LineJoin::Round,
                ..StrokeOptions::default()
            }))
        };
        // Only a closed part has an inside: the side logo is an open arc.
        let closed = segments.contains(&Segment::Close);

        if let Some(light) = self.light(id) {
            let width = if dashes { 4. } else { 1.2 };
            // The glow: wider, fainter strokes under the line, in steps small enough to read as
            // soft. Screen 14 blurs the logo further than the DPI lights.
            let glow: &[(f32, f32)] = match dashes {
                true => &[(5., 0.08), (2.5, 0.2)],
                false => &[(16., 0.03), (12., 0.04), (9., 0.06), (6., 0.09), (3., 0.16)],
            };
            for &(extra, alpha) in glow {
                trace(stroke(width + extra), window, Hsla { a: alpha, ..light });
            }
            if closed {
                trace(PathBuilder::fill(), window, light);
            }
            trace(stroke(width), window, light);
            return;
        }
        let pressed = self.is_pressed(shape.button);
        let marked = pressed || self.is_selected(shape.button);
        if marked && closed {
            let fill = match pressed {
                true => p.pressed_fill,
                false => Hsla {
                    a: 0.18,
                    ..p.accent
                },
            };
            trace(PathBuilder::fill(), window, fill);
        }
        let (width, color) = match () {
            _ if marked => (1.6, p.accent),
            _ if dashes => (2.5, p.diagram_line),
            _ => (1.2, p.diagram_line),
        };
        trace(stroke(width), window, color);
    }

    /// Everything that is text: the captions and the callouts. A click between callouts goes to
    /// the part under it.
    fn overlay(
        &self,
        fit: Fit,
        bounds: Bounds<Pixels>,
        on_select: OnSelect,
        on_menu: Option<OnMenu>,
        cx: &App,
    ) -> AnyElement {
        let p = cx.palette();
        let k = fit.scale.max(MIN_TEXT);
        // A box `size` big whose point `size / 2` down sits on the frame point.
        let place = |x: f32, y: f32, height: f32| {
            let (x, y) = fit.to_box((x, y));
            div().absolute().left(px(x)).top(px(y - height * k / 2.))
        };
        let captions = layout::CAPTIONS.iter().filter(|_| !self.top_only);
        let captions = captions.map(|&(text, x, baseline)| {
            place(x, baseline - 4., 14.)
                .ml(px(-60. * k))
                .w(px(120. * k))
                .text_center()
                .text_size(px(11. * k))
                .line_height(px(14. * k))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.muted_text)
                .child(text)
        });
        let callouts = self.callouts.iter().filter_map(|callout| {
            let &(x, y) = layout::leader(callout.button)?.first()?;
            let left = x < layout::WIDTH / 2.;
            // From the box's edge to where the leader starts, so a short frame leaves the
            // text its side margins.
            let (from, to) = match left {
                true => (0., fit.to_box((layout::LEFT_CALLOUTS_END, y)).0),
                false => (
                    fit.to_box((layout::RIGHT_CALLOUTS_START, y)).0,
                    f32::from(bounds.size.width),
                ),
            };
            let row = place(layout::LEFT, y, layout::CALLOUT_HEIGHT)
                .left(px(from))
                .w(px(to - from))
                .flex()
                .when(left, |row| row.justify_end());
            Some(row.child(self.callout(callout, left, k, (on_select.clone(), on_menu.clone()), p)))
        });
        let origin = bounds.origin;
        let disabled = self.disabled;
        // Which part the pointer went down on: the menu opens after, and reads it.
        let pressed = Rc::new(Cell::new(None));
        let diagram = div()
            .id("diagram")
            .test_support()
            .relative()
            .w(bounds.size.width)
            .h(bounds.size.height)
            .children(captions)
            .children(callouts)
            .when(!disabled, |diagram| {
                let (on_right, pressed) = (on_select.clone(), pressed.clone());
                diagram
                    .on_click(move |event, window, cx| {
                        let at = event.position() - origin;
                        if let Some(button) = layout::hit(fit.to_frame((at.x.into(), at.y.into())))
                        {
                            on_select(button, window, cx);
                        }
                    })
                    .on_mouse_down(MouseButton::Right, move |event, window, cx| {
                        let at = event.position - origin;
                        let hit = layout::hit(fit.to_frame((at.x.into(), at.y.into())));
                        pressed.set(hit);
                        if let Some(button) = hit {
                            on_right(button, window, cx);
                        }
                    })
            });
        match on_menu {
            Some(menu) if !disabled => {
                with_context_menu(diagram, move |cx| menu(pressed.get(), cx)).into_any_element()
            }
            _ => diagram.into_any_element(),
        }
    }

    /// One callout, a focusable button: label, dot (set here), G-key and tag, mirrored on the
    /// right. `k` is the text's scale.
    fn callout(
        &self,
        callout: &Callout,
        left: bool,
        k: f32,
        (on_select, on_menu): (OnSelect, Option<OnMenu>),
        p: &Palette,
    ) -> AnyElement {
        let size = move |points: f32| px(points * k);
        let number = callout.button;
        let selected = self.is_selected(Some(number));
        let color = match () {
            _ if selected || self.is_pressed(Some(number)) => p.accent,
            _ if callout.set_here => p.text,
            _ => p.muted_text,
        };
        let key: SharedString = format!("G{number}").into();
        let (tag_text, tag_colors) = match callout.tag {
            Some(Route::Native) => ("native", Some((p.panel, p.muted_text))),
            Some(Route::Software) => ("software", Some((p.warning_tint, p.yellow))),
            Some(Route::NotOnboard) => ("host only", Some((p.warning_tint, p.yellow))),
            None => ("", None),
        };
        let mut name = format!("{key}, {}", callout.label);
        if callout.tag.is_some() {
            name = format!("{name}, {tag_text}");
        }
        let label = div().min_w_0().truncate().child(callout.label.clone());
        let dot = callout
            .set_here
            .then(|| div().flex_none().size(size(5.)).rounded_full().bg(p.accent));
        let key = div()
            .flex_none()
            .font_family(MONO_FONT)
            .text_size(size(12.))
            .child(key);
        // The widgets' mono tag, at the frame's scale.
        let tag = tag_colors.map(|(background, text)| {
            div()
                .flex_none()
                .h(size(16.))
                .px(size(2.5))
                .rounded(size(3.))
                .flex()
                .items_center()
                .font_family(MONO_FONT)
                .text_size(size(11.))
                .bg(background)
                .text_color(text)
                .child(tag_text)
        });
        let accent = p.accent;
        let (selected_bg, hover_bg) = (p.selected, p.panel);
        let disabled = self.disabled;
        let on_right = on_select.clone();
        let button = div()
            .id(("callout", usize::from(number)))
            .test_support()
            .role(Role::Button)
            .aria_label(name)
            .h(size(layout::CALLOUT_HEIGHT))
            .min_w_0()
            .flex()
            .items_center()
            .rounded(size(4.))
            // Always there, so focus doesn't move the text.
            .border_1()
            .border_color(transparent_black())
            .focus_visible(move |style| style.border_color(accent))
            .whitespace_nowrap()
            .text_size(size(13.))
            .line_height(size(18.))
            .text_color(color)
            .when(selected, |button| button.bg(selected_bg))
            .when(!disabled, |button| {
                button
                    .tab_index(0)
                    .cursor_pointer()
                    .when(!selected, |button| {
                        button.hover(move |style| style.bg(hover_bg))
                    })
                    .on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        on_select(number, window, cx);
                    })
            });
        let button = if left {
            // The G-keys line up in a 28 column, the dot at its start.
            let gap = if dot.is_some() { 4. } else { 8. };
            let column = div()
                .flex_none()
                .w(size(28.))
                .flex()
                .items_center()
                .justify_end()
                .children(dot.map(|dot| dot.mr_auto()))
                .child(key);
            button
                .pl(size(6.))
                .pr(size(2.))
                .child(label.mr(size(gap)))
                .child(column)
                .children(tag.map(|tag| tag.ml(size(6.))))
        } else {
            button
                .px(size(6.))
                .child(key)
                .children(tag.map(|tag| tag.ml(size(7.))))
                .children(dot.map(|dot| dot.ml(size(6.))))
                .child(label.ml(size(6.)))
        };
        match on_menu {
            // The menu opens after this runs, so it is about the right-clicked button.
            Some(menu) if !disabled => {
                let button = button.on_mouse_down(MouseButton::Right, move |_, window, cx| {
                    on_right(number, window, cx);
                });
                with_context_menu(button, move |cx| menu(Some(number), cx)).into_any_element()
            }
            _ => button.into_any_element(),
        }
    }
}

/// A leader line and the arrowhead at its end, in frame points, so both scale.
fn paint_leader(
    line: &[FramePoint],
    width: f32,
    color: Hsla,
    fit: Fit,
    at: &impl Fn(FramePoint) -> Point<Pixels>,
    window: &mut Window,
) {
    let [.., from, end] = *line else { return };
    let mut stroke = PathBuilder::stroke(px(width * fit.scale));
    stroke.move_to(at(line[0]));
    for &next in &line[1..] {
        stroke.line_to(at(next));
    }
    if let Ok(path) = stroke.build() {
        window.paint_path(path, color);
    }
    // The screen's marker: 7 line widths long and wide, its tip one eighth past the end.
    let (dx, dy) = (end.0 - from.0, end.1 - from.1);
    let length = dx.hypot(dy);
    let (dx, dy) = (dx / length, dy / length);
    let unit = width * 7. / 8.;
    let corner = |along: f32, across: f32| {
        at((
            end.0 + (dx * along - dy * across) * unit,
            end.1 + (dy * along + dx * across) * unit,
        ))
    };
    let mut head = PathBuilder::fill();
    head.move_to(corner(-7., -3.5));
    head.line_to(corner(1., 0.));
    head.line_to(corner(-7., 3.5));
    head.close();
    if let Ok(path) = head.build() {
        window.paint_path(path, color);
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        AnyWindowHandle, AppContext as _, Context, IntoElement, ParentElement as _, Render,
        Styled as _, TestAppContext, Window, div, point, px,
    };

    // Not `super::*`: it carries gpui's `test` macro with it.
    use super::{Callout, Diagram, Route, layout};

    type Log = Rc<RefCell<Vec<u8>>>;

    struct Probe(Log);

    impl Render for Probe {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let log = self.0.clone();
            let callout = |button, label: &'static str, tag, set_here| Callout {
                button,
                label: label.into(),
                tag,
                set_here,
            };
            let diagram = Diagram {
                callouts: vec![
                    callout(6, "DPI shift (400)", Some(Route::Native), true),
                    callout(9, "Macro", Some(Route::Software), false),
                    callout(4, "A name far too long for the left column", None, false),
                ],
                selected: Some(6),
                pressed: vec![4],
                lighting: vec![
                    ("logo".into(), [255, 0, 0]),
                    ("primary".into(), [0, 255, 0]),
                ],
                ..Default::default()
            };
            // Half the frame's size, so positions are scaled.
            div()
                .w(px(440.))
                .h(px(330.))
                .child(diagram.element(move |button, _, _| log.borrow_mut().push(button)))
        }
    }

    fn open(cx: &mut TestAppContext) -> (AnyWindowHandle, Log) {
        let log = Log::default();
        let handle = cx.update(|cx| {
            gpui_kit::init(cx);
            crate::assets::load_fonts(cx);
            crate::theme::init(cx);
            let log = log.clone();
            gpui_kit::open_window(Default::default(), cx, move |_, cx| cx.new(|_| Probe(log)))
        });
        let handle = cx
            .foreground_executor()
            .block_test(handle)
            .expect("open window")
            .0;
        cx.run_until_parked();
        (handle, log)
    }

    #[gpui_kit::test]
    fn callouts_and_parts_select_their_button(cx: &mut TestAppContext) {
        let (window, log) = open(cx);
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            let g6 = window.find(("callout", 6usize)).bounds();
            // Its text stops shrinking at 10 px, so it is more than half of 24 high.
            assert_eq!(g6.size.height, px(18.5));
            // Its leader starts at frame (164, 400): the callout ends at x 160.
            let origin = window.find("diagram").bounds().origin;
            assert_eq!(g6.right() - origin.x, px(96.));
            // To the pixel the layout snaps to.
            assert!((g6.center().y - origin.y - px(200.)).abs() < px(0.5));
            let long = window.find(("callout", 4usize)).bounds();
            assert!(
                long.left() >= origin.x,
                "a long label is cut, not pushed out"
            );

            window.click(("callout", 9usize), cx);
            // The part itself: G5's hotspot.
            let fit = layout::Fit::new((440., 330.));
            let (x, y) = fit.to_box(layout::View::Side.place((500., 1400.)));
            window.click_at("diagram", point(px(x), px(y)), cx);
        })
        .unwrap();
        cx.run_until_parked();
        assert_eq!(*log.borrow(), [9, 5]);
    }

    #[gpui_kit::test]
    fn callouts_are_reached_and_pressed_by_keyboard(cx: &mut TestAppContext) {
        let (window, log) = open(cx);
        for key in ["tab", "enter", "tab", "space"] {
            cx.update_window(window, |_, window, cx| {
                window.render_frame(cx);
                window.press(key, cx);
            })
            .unwrap();
            cx.run_until_parked();
        }
        // In the caller's order.
        assert_eq!(*log.borrow(), [6, 9]);
    }
}
