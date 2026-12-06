//! The mouse drawings: `<path id d>` elements with absolute `M L Q A Z` commands, written any way
//! SVG allows (commands glued to numbers, implicit repeats, packed arc flags).

use std::fmt;

pub type Point = (f32, f32);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Segment {
    Move(Point),
    Line(Point),
    Quad {
        ctrl: Point,
        to: Point,
    },
    /// As SVG's `A`: `rotation` is in degrees.
    Arc {
        radii: Point,
        rotation: f32,
        large: bool,
        sweep: bool,
        to: Point,
    },
    Close,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub id: String,
    pub segments: Vec<Segment>,
}

#[derive(Debug, PartialEq)]
pub struct PathError(String);

impl fmt::Display for PathError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "mouse drawing: {}", self.0)
    }
}

impl std::error::Error for PathError {}

/// Every `<path>` of one of our drawings, in document order.
pub fn parse_svg(text: &str) -> Result<Vec<Part>, PathError> {
    text.split("<path ")
        .skip(1)
        .map(|rest| {
            let tag = rest.split('>').next().unwrap_or_default();
            // The tag's name is split off, so the first attribute has no space before it.
            let tag = format!(" {tag}");
            let attr = |name: &str| {
                let (_, value) = tag.split_once(&format!(" {name}=\""))?;
                Some(value.split_once('"')?.0)
            };
            let (Some(id), Some(d)) = (attr("id"), attr("d")) else {
                return Err(PathError("a path without an id or a d".into()));
            };
            Ok(Part {
                id: id.into(),
                segments: parse_path(d)?,
            })
        })
        .collect()
}

fn parse_path(d: &str) -> Result<Vec<Segment>, PathError> {
    let mut d = Cursor(d.as_bytes());
    let mut segments = Vec::new();
    let mut last: Option<u8> = None;
    while !d.done() {
        let command = match (d.command(), last) {
            (Some(command), _) => command,
            // More numbers repeat the command before; after a move they're lines.
            (None, Some(b'M')) => b'L',
            (None, Some(previous)) if previous != b'Z' => previous,
            _ => return Err(PathError("a number with no command".into())),
        };
        let name = command as char;
        let mut number = || {
            d.number()
                .ok_or_else(|| PathError(format!("{name}: expected a number")))
        };
        let segment = match command {
            b'M' => Segment::Move((number()?, number()?)),
            b'L' => Segment::Line((number()?, number()?)),
            b'Q' => Segment::Quad {
                ctrl: (number()?, number()?),
                to: (number()?, number()?),
            },
            b'A' => {
                let radii = (number()?, number()?);
                let rotation = number()?;
                let flag = |d: &mut Cursor| {
                    d.flag()
                        .ok_or_else(|| PathError("A: expected a flag".into()))
                };
                let (large, sweep) = (flag(&mut d)?, flag(&mut d)?);
                let mut number = || {
                    d.number()
                        .ok_or_else(|| PathError("A: expected a number".into()))
                };
                Segment::Arc {
                    radii,
                    rotation,
                    large,
                    sweep,
                    to: (number()?, number()?),
                }
            }
            b'Z' => Segment::Close,
            _ => return Err(PathError(format!("unknown command {name}"))),
        };
        segments.push(segment);
        last = Some(command);
    }
    Ok(segments)
}

/// What's left of a `d` attribute.
struct Cursor<'a>(&'a [u8]);

impl Cursor<'_> {
    /// Skips spaces and at most one comma.
    fn skip(&mut self) {
        let space = |s: &[u8]| s.iter().take_while(|b| b.is_ascii_whitespace()).count();
        self.0 = &self.0[space(self.0)..];
        if let Some(rest) = self.0.strip_prefix(b",") {
            self.0 = &rest[space(rest)..];
        }
    }

    fn done(&mut self) -> bool {
        self.skip();
        self.0.is_empty()
    }

    /// The next command letter, if a letter is next.
    fn command(&mut self) -> Option<u8> {
        self.skip();
        let (&first, rest) = self.0.split_first()?;
        first.is_ascii_alphabetic().then(|| {
            self.0 = rest;
            first
        })
    }

    /// A number as SVG writes them: `-1.5e3`, `.5`, and `1.5.5` as two.
    fn number(&mut self) -> Option<f32> {
        self.skip();
        let s = self.0;
        let digits =
            |from: usize| from + s[from..].iter().take_while(|b| b.is_ascii_digit()).count();
        let mut end = usize::from(matches!(s.first(), Some(b'+' | b'-')));
        end = digits(end);
        if s.get(end) == Some(&b'.') {
            end = digits(end + 1);
        }
        if matches!(s.get(end), Some(b'e' | b'E')) {
            let sign = usize::from(matches!(s.get(end + 1), Some(b'+' | b'-')));
            let exponent = digits(end + 1 + sign);
            if exponent > end + 1 + sign {
                end = exponent;
            }
        }
        let value = std::str::from_utf8(&s[..end]).ok()?.parse().ok()?;
        self.0 = &s[end..];
        Some(value)
    }

    /// An arc flag: one `0` or `1`, which may have the next number glued to it.
    fn flag(&mut self) -> Option<bool> {
        self.skip();
        let (&first, rest) = self.0.split_first()?;
        let flag = match first {
            b'0' => false,
            b'1' => true,
            _ => return None,
        };
        self.0 = rest;
        Some(flag)
    }
}

/// Whether `point` is inside the part: even-odd over its subpaths, each taken as closed.
pub fn contains(part: &Part, (x, y): Point) -> bool {
    let mut inside = false;
    for ring in rings(&part.segments) {
        let Some(&last) = ring.last() else { continue };
        let mut from = last;
        for to in ring {
            if (to.1 > y) != (from.1 > y)
                && x < from.0 + (y - from.1) / (to.1 - from.1) * (to.0 - from.0)
            {
                inside = !inside;
            }
            from = to;
        }
    }
    inside
}

/// The subpaths as polygons, curves flattened.
fn rings(segments: &[Segment]) -> Vec<Vec<Point>> {
    let mut rings: Vec<Vec<Point>> = Vec::new();
    for &segment in segments {
        if let Segment::Move(to) = segment {
            rings.push(vec![to]);
            continue;
        }
        let Some(ring) = rings.last_mut() else {
            continue;
        };
        match segment {
            Segment::Line(to) => ring.push(to),
            Segment::Arc {
                radii,
                rotation,
                large,
                sweep,
                to,
            } => {
                let from = ring[ring.len() - 1];
                ring.extend(arc_points(from, radii, rotation, large, sweep, to));
            }
            Segment::Quad { ctrl, to } => {
                let from = ring[ring.len() - 1];
                ring.extend((1..=8).map(|step| {
                    let t = step as f32 / 8.;
                    let at = |a: f32, b: f32, c: f32| {
                        (1. - t) * (1. - t) * a + 2. * (1. - t) * t * b + t * t * c
                    };
                    (at(from.0, ctrl.0, to.0), at(from.1, ctrl.1, to.1))
                }));
            }
            Segment::Move(_) | Segment::Close => {}
        }
    }
    rings
}

/// Points along an SVG arc from `from` to `to`, `to` last: the centre form of SVG's implementation
/// notes (F.6.5), radii scaled up when they're too small to reach. A zero radius is a line.
fn arc_points(
    from: Point,
    (rx, ry): Point,
    rotation: f32,
    large: bool,
    sweep: bool,
    to: Point,
) -> Vec<Point> {
    let (mut rx, mut ry) = (rx.abs(), ry.abs());
    if rx == 0. || ry == 0. || from == to {
        return vec![to];
    }
    let (sin, cos) = rotation.to_radians().sin_cos();
    let (dx, dy) = ((from.0 - to.0) / 2., (from.1 - to.1) / 2.);
    let (x1, y1) = (cos * dx + sin * dy, -sin * dx + cos * dy);
    let reach = (x1 * x1) / (rx * rx) + (y1 * y1) / (ry * ry);
    if reach > 1. {
        (rx, ry) = (rx * reach.sqrt(), ry * reach.sqrt());
    }
    let (rx2, ry2, x12, y12) = (rx * rx, ry * ry, x1 * x1, y1 * y1);
    let num = (rx2 * ry2 - rx2 * y12 - ry2 * x12).max(0.);
    let mut k = (num / (rx2 * y12 + ry2 * x12)).sqrt();
    if large == sweep {
        k = -k;
    }
    let (cx1, cy1) = (k * rx * y1 / ry, -k * ry * x1 / rx);
    let centre = (
        cos * cx1 - sin * cy1 + (from.0 + to.0) / 2.,
        sin * cx1 + cos * cy1 + (from.1 + to.1) / 2.,
    );
    let angle = |ux: f32, uy: f32| uy.atan2(ux);
    let start = angle((x1 - cx1) / rx, (y1 - cy1) / ry);
    let end = angle((-x1 - cx1) / rx, (-y1 - cy1) / ry);
    let tau = std::f32::consts::TAU;
    let mut span = end - start;
    if sweep && span < 0. {
        span += tau;
    } else if !sweep && span > 0. {
        span -= tau;
    }
    const STEPS: usize = 16;
    let mut points: Vec<Point> = (1..STEPS)
        .map(|step| {
            let t = start + span * step as f32 / STEPS as f32;
            let (x, y) = (rx * t.cos(), ry * t.sin());
            (cos * x - sin * y + centre.0, sin * x + cos * y + centre.1)
        })
        .collect();
    points.push(to);
    points
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diagram::layout::{SIDE_SVG, TOP_SVG};

    fn part(parts: &[Part], id: &str) -> Part {
        let found = parts.iter().find(|part| part.id == id);
        found.unwrap_or_else(|| panic!("no part {id}")).clone()
    }

    #[test]
    fn both_svgs_parse_with_the_named_parts() {
        let top = parse_svg(TOP_SVG).unwrap();
        for id in ["button-left", "button-g9", "logo", "dpi-leds"] {
            assert!(!part(&top, id).segments.is_empty(), "{id}");
        }
        let side = parse_svg(SIDE_SVG).unwrap();
        for id in ["button-g4", "button-g5", "button-g6"] {
            assert!(!part(&side, id).segments.is_empty(), "{id}");
        }
        let arcs = part(&top, "logo").segments;
        assert!(arcs.contains(&Segment::Arc {
            radii: (125.8, 125.8),
            rotation: 0.,
            large: true,
            sweep: false,
            to: (566., 2065.),
        }));
    }

    #[test]
    fn contains_finds_g6() {
        let side = parse_svg(SIDE_SVG).unwrap();
        // G6's point in g502-hotspots.json.
        assert!(contains(&part(&side, "button-g6"), (270., 1250.)));
        assert!(!contains(&part(&side, "button-g5"), (270., 1250.)));
    }

    #[test]
    fn any_way_svg_writes_a_path_parses_the_same() {
        let plain = parse_path("M 0,0 L 10,0 L 10,-5 A 5,5 0 1 0 0,.5 Z").unwrap();
        for d in [
            "M0,0L10,0L10-5A5,5,0,1,0,0,.5Z",
            "M 0 0 10 0 10 -5 A 5 5 0 10 0 .5 Z",
            "M0 0L10 0 10-5A5 5 0 1 0 0 0.5z",
        ] {
            let d = d.replace('z', "Z");
            assert_eq!(parse_path(&d).unwrap(), plain, "{d}");
        }
        assert_eq!(
            parse_path("M1.5.5").unwrap(),
            [Segment::Move((1.5, 0.5))],
            "two numbers"
        );
        assert_eq!(
            parse_path("M1e1-2E-1").unwrap(),
            [Segment::Move((10., -0.2))]
        );
    }

    /// A circle drawn as two half arcs: the chords alone would enclose nothing.
    #[test]
    fn an_arc_is_followed_not_cut_across() {
        let circle = Part {
            id: "c".into(),
            segments: parse_path("M 0,10 A 10,10 0 1 0 20,10 A 10,10 0 1 0 0,10 Z").unwrap(),
        };
        assert!(contains(&circle, (10., 2.)));
        assert!(contains(&circle, (10., 18.)));
        assert!(!contains(&circle, (1., 1.)));
    }

    #[test]
    fn unknown_command_is_an_error() {
        for d in [
            "M 0,0 C 1,1 2,2 3,3",
            "m 0,0",
            "M 0,0 L 1",
            "1,1",
            "M 0,0 Z 1,1",
            "M 0,0 A 1 1 0 2 0 1 1",
        ] {
            let svg = format!(r#"<path id="a" d="{d}"/>"#);
            assert!(parse_svg(&svg).is_err(), "{d}");
        }
        assert!(parse_svg(r#"<path d="M 0,0"/>"#).is_err(), "no id");
    }
}
