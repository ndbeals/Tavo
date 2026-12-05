//! Where everything goes, in the points of screen 17's 880x660 frame.

use std::sync::LazyLock;

use super::paths::{Part, Point, Segment, contains, parse_svg};

pub const TOP_SVG: &str = include_str!("../../assets/mouse/g502-top.svg");
pub const SIDE_SVG: &str = include_str!("../../assets/mouse/g502-side.svg");

pub const WIDTH: f32 = 880.;
pub const HEIGHT: f32 = 660.;
/// The frame's left edge: the screen's viewBox is `-32 0 880 660`.
pub const LEFT: f32 = -32.;
/// A callout's height, centred on its leader's first point.
pub const CALLOUT_HEIGHT: f32 = 24.;
/// Where the left callouts end (their leaders start 4 further).
pub const LEFT_CALLOUTS_END: f32 = 160.;
/// Where the right callouts start, 6 of padding before their text.
pub const RIGHT_CALLOUTS_START: f32 = 596.;
/// The two captions: the text, its centre and its baseline.
pub const CAPTIONS: [(&str, f32, f32); 2] = [("TOP", 452., 533.4), ("LEFT SIDE", 231., 641.8)];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    Top,
    Side,
}

impl View {
    fn placement(self) -> (Point, f32) {
        match self {
            View::Top => ((320., 40.), 0.19),
            View::Side => ((170., 300.), 0.13),
        }
    }

    /// Frame points per drawing point.
    pub fn scale(self) -> f32 {
        self.placement().1
    }

    /// A point of the drawing in the frame. Both drawings start at y 240.
    pub fn place(self, (x, y): Point) -> Point {
        let ((left, top), scale) = self.placement();
        (left + scale * x, top + scale * (y - 240.))
    }

    pub fn unplace(self, (x, y): Point) -> Point {
        let ((left, top), scale) = self.placement();
        ((x - left) / scale, (y - top) / scale + 240.)
    }
}

/// A part to draw, with the G-key it is, if it is one.
#[derive(Debug)]
pub struct Shape {
    pub view: View,
    pub button: Option<u8>,
    pub part: Part,
}

fn button(view: View, id: &str) -> Option<u8> {
    match (view, id) {
        (View::Top, "button-left") => Some(1),
        (View::Top, "button-right") => Some(2),
        (View::Top, "wheel") => Some(3),
        _ => id.strip_prefix("button-g")?.parse().ok(),
    }
}

/// The drawing's parts as shapes. `tilt-arrows` is two buttons in one path, split at its `M`s.
pub fn shapes(view: View, parts: Vec<Part>) -> Vec<Shape> {
    let mut shapes = Vec::new();
    for part in parts {
        if part.id != "tilt-arrows" {
            let button = button(view, &part.id);
            shapes.push(Shape { view, button, part });
            continue;
        }
        let starts = |segment: &Segment| matches!(segment, Segment::Move(_));
        for arrow in part.segments.chunk_by(|_, next| !starts(next)) {
            // The left arrow tilts left (G11), the other right (G10); the wheel is near x 790.
            let button = match arrow.first() {
                Some(&Segment::Move((x, _))) if x < 790. => 11,
                _ => 10,
            };
            shapes.push(Shape {
                view,
                button: Some(button),
                part: Part {
                    id: part.id.clone(),
                    segments: arrow.to_vec(),
                },
            });
        }
    }
    shapes
}

/// Both drawings, in paint order.
pub static DRAWING: LazyLock<Vec<Shape>> = LazyLock::new(|| {
    // Embedded files, which the tests parse.
    let parse = |view, svg| shapes(view, parse_svg(svg).expect("an embedded drawing parses"));
    let mut drawing = parse(View::Top, TOP_SVG);
    drawing.extend(parse(View::Side, SIDE_SVG));
    drawing
});

/// The button drawn at a frame point. The part drawn last wins: the tilt arrows lie on G1.
pub fn hit(point: Point) -> Option<u8> {
    DRAWING.iter().rev().find_map(|shape| {
        shape
            .button
            .filter(|_| contains(&shape.part, shape.view.unplace(point)))
    })
}

/// A button's leader line, from its callout to the button. The first point gives the callout's
/// side and row.
pub fn leader(button: u8) -> Option<&'static [Point]> {
    Some(match button {
        1 => &[(164., 85.), (422.2, 111.1)],
        2 => &[(594., 85.), (530.9, 111.1)],
        3 => &[(594., 195.), (472., 159.5)],
        4 => &[(164., 490.), (245.4, 502.8)],
        5 => &[(164., 445.), (235., 450.8)],
        6 => &[(164., 400.), (205.1, 431.3)],
        7 => &[(164., 220.), (376.1, 182.3)],
        8 => &[(164., 175.), (377., 138.8)],
        9 => &[(594., 265.), (474.9, 262.5)],
        10 => &[(594., 140.), (511.5, 160.1)],
        11 => &[(164., 130.), (395., 130.), (429.4, 160.1)],
        _ => return None,
    })
}

/// The drawing's part for a lighting zone, by the daemon's zone key or the part's own id.
pub fn zone_part(key: &str) -> Option<&'static str> {
    match key {
        "logo" => Some("logo"),
        "primary" | "dpi-leds" => Some("dpi-leds"),
        _ => None,
    }
}

/// The frame, or a part of it, scaled to fit a box and centred in it, as an SVG's `meet`.
#[derive(Clone, Copy, Debug)]
pub struct Fit {
    pub scale: f32,
    offset: Point,
    /// The frame point at the shown part's top left.
    origin: Point,
}

impl Fit {
    /// The whole frame.
    pub fn new(size: (f32, f32)) -> Self {
        Self::of((LEFT, 0.), (WIDTH, HEIGHT), size)
    }

    /// The top view alone, as screen 14 frames it: its viewBox is `0 230 1391 2470` of the
    /// drawing.
    pub fn top(size: (f32, f32)) -> Self {
        let scale = View::Top.scale();
        let part = (1391. * scale, 2470. * scale);
        Self::of(View::Top.place((0., 230.)), part, size)
    }

    fn of(origin: Point, part: (f32, f32), (width, height): (f32, f32)) -> Self {
        let scale = (width / part.0).min(height / part.1);
        let offset = (
            (width - part.0 * scale) / 2.,
            (height - part.1 * scale) / 2.,
        );
        Self {
            scale,
            offset,
            origin,
        }
    }

    /// A frame point, from the box's top left.
    pub fn to_box(self, (x, y): Point) -> Point {
        (
            self.offset.0 + (x - self.origin.0) * self.scale,
            self.offset.1 + (y - self.origin.1) * self.scale,
        )
    }

    pub fn to_frame(self, (x, y): Point) -> Point {
        (
            (x - self.offset.0) / self.scale + self.origin.0,
            (y - self.offset.1) / self.scale + self.origin.1,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tilt_arrows_split_into_g11_and_g10() {
        let mut arrows: Vec<_> = DRAWING
            .iter()
            .filter(|shape| shape.part.id == "tilt-arrows")
            .map(|shape| {
                let xs: Vec<f32> = (shape.part.segments.iter())
                    .filter_map(|segment| match *segment {
                        Segment::Move((x, _)) | Segment::Line((x, _)) => Some(x),
                        _ => None,
                    })
                    .collect();
                let min = xs.iter().copied().fold(f32::MAX, f32::min);
                let max = xs.iter().copied().fold(f32::MIN, f32::max);
                (shape.button, min.round(), max.round())
            })
            .collect();
        arrows.sort_by_key(|&(button, ..)| button);
        assert_eq!(arrows, [(Some(10), 973., 1008.), (Some(11), 577., 613.)]);
    }

    #[test]
    fn hit_finds_the_button_under_a_frame_point() {
        // g502-hotspots.json's points, and inside each tilt arrow.
        for (view, point, button) in [
            (View::Top, (538., 614.), 1),
            (View::Top, (1110., 614.), 2),
            (View::Top, (800., 869.), 3),
            (View::Top, (815., 1411.), 9),
            (View::Top, (600., 869.), 11),
            (View::Top, (985., 872.), 10),
            (View::Side, (580., 1800.), 4),
            (View::Side, (500., 1400.), 5),
            (View::Side, (270., 1250.), 6),
        ] {
            assert_eq!(hit(view.place(point)), Some(button), "G{button}");
        }
        assert_eq!(hit((100., 300.)), None);
    }

    #[test]
    fn zone_keys_name_the_lit_parts() {
        assert_eq!(zone_part("logo"), Some("logo"));
        assert_eq!(zone_part("primary"), Some("dpi-leds"));
        assert_eq!(zone_part("side"), None);
    }

    #[test]
    fn the_top_view_alone_fills_its_box() {
        // Screen 14: 520 high for 2470 drawing points, so 292.9 wide; centred in 400.
        let fit = Fit::top((400., 520.));
        let (x, y) = fit.to_box(View::Top.place((0., 230.)));
        assert!((x - 53.55).abs() < 0.1 && y.abs() < 0.01, "{x} {y}");
        let (_, bottom) = fit.to_box(View::Top.place((0., 2700.)));
        assert!((bottom - 520.).abs() < 0.01, "{bottom}");
    }

    #[test]
    fn the_frame_fits_and_centres() {
        let fit = Fit::new((704., 700.));
        assert_eq!(fit.scale, 0.8);
        // (700 - 660 * 0.8) / 2 = 86; x -32 is the frame's left edge.
        assert_eq!(fit.to_box((LEFT, 0.)), (0., 86.));
        let (x, y) = fit.to_frame(fit.to_box((164., 85.)));
        assert!((x - 164.).abs() < 0.01 && (y - 85.).abs() < 0.01);
    }
}
