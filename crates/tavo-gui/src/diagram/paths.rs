//! The mouse drawings: `<path id d>` elements with absolute `M L Q A Z` commands.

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

// shortcut: no implicit repeats and no command glued to its number, as our two drawings are
// written; parse those if a drawing that uses them is added.
fn parse_path(d: &str) -> Result<Vec<Segment>, PathError> {
    let mut tokens = d
        .split(|c: char| c == ',' || c.is_ascii_whitespace())
        .filter(|token| !token.is_empty());
    let mut segments = Vec::new();
    while let Some(command) = tokens.next() {
        let mut number = || {
            tokens
                .next()
                .and_then(|token| token.parse::<f32>().ok())
                .ok_or_else(|| PathError(format!("{command}: expected a number")))
        };
        segments.push(match command {
            "M" => Segment::Move((number()?, number()?)),
            "L" => Segment::Line((number()?, number()?)),
            "Q" => Segment::Quad {
                ctrl: (number()?, number()?),
                to: (number()?, number()?),
            },
            "A" => Segment::Arc {
                radii: (number()?, number()?),
                rotation: number()?,
                large: number()? != 0.,
                sweep: number()? != 0.,
                to: (number()?, number()?),
            },
            "Z" => Segment::Close,
            other => return Err(PathError(format!("unknown command {other}"))),
        });
    }
    Ok(segments)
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
            // shortcut: an arc counts as its chord; no button has one.
            Segment::Line(to) | Segment::Arc { to, .. } => ring.push(to),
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
    fn unknown_command_is_an_error() {
        for d in ["M 0,0 C 1,1 2,2 3,3", "m 0,0", "M 0,0 L 1", "M 0,0 1,1"] {
            let svg = format!(r#"<path id="a" d="{d}"/>"#);
            assert!(parse_svg(&svg).is_err(), "{d}");
        }
        assert!(parse_svg(r#"<path d="M 0,0"/>"#).is_err(), "no id");
    }
}
