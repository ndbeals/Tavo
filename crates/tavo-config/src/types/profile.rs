//! A mouse's settings in a profile file: its DPI stages, lighting and buttons, in their file form.

use std::collections::BTreeMap;

use tavo_core::config::{ButtonAction, Dpi, MouseSettings, is_valid_id};
use tavo_core::{LIGHTING_BRIGHTNESS, LIGHTING_FULL, LIGHTING_PERIOD_MS, Lighting};

use crate::types::read_buttons;
use crate::{
    Field, FileType, ID_RULE, KeyKind, Node, Presence, ReadCx, Seg, Shape, StrKind, TableShape,
    Value, Values, parse_str, read_choice, read_map, read_table,
};

const DPI_DOC: &str = "The mouse's DPI settings: its stages and the stage it starts on.";
const REPORT_RATE_DOC: &str = "How often the mouse reports its position, in reports per second. \
                               Left out, it isn't set.";
const LIGHTING_DOC: &str = "Each light zone's lighting, by zone name such as `primary` or \
                            `logo`. A zone left out isn't set.";
const BUTTONS_DOC: &str = "What each button does, by button name from `g1` to `g16`: `\"off\"` \
                           or a table with one key, such as `{ key = \"ctrl+c\" }`. A button left \
                           out isn't set.";
const GSHIFT_DOC: &str = "What each button does while a G-Shift button is held, in the same form \
                          as `buttons`. A button left out acts as in `buttons`.";
const STAGES_DOC: &str = "Each DPI stage, by its number from 1, and the DPI it has.";
const DEFAULT_STAGE_DOC: &str = "The number of the stage the mouse starts on.";
const SHIFT_DOC: &str = "The DPI to use while the shift button is held.";
const LIGHTING_OFF_DOC: &str = "`true` turns every light zone off while this profile is active, \
                                and keeps what `lighting` sets.";
const EFFECT_DOC: &str = "What the light does: `off`, `fixed`, `cycle` or `breathing`.";
const RGB_DOC: &str = "The colour, as #rrggbb. It's needed for `fixed` and `breathing` and not \
                       allowed otherwise.";
const PERIOD_DOC: &str = "How long one round takes, in milliseconds. It's needed for `cycle` and \
                          `breathing` and not allowed otherwise.";
const BRIGHTNESS_DOC: &str = "The brightness in percent. It's needed for `cycle` and `breathing`, \
                              left out it's 100 for `fixed`, and it's not allowed otherwise.";

const STAGE_RULE: &str = "not a DPI stage: use a number from 1 to 255";
const RGB_RULE: &str = "not a colour: use # and six hex digits, like #ff8800";

impl FileType for Dpi {
    fn shape() -> Shape {
        Shape::Named("Dpi", || {
            Shape::Table(TableShape {
                fields: vec![
                    Field {
                        name: "stages",
                        doc: STAGES_DOC.to_owned(),
                        shape: Shape::Map {
                            keys: KeyKind::Stage,
                            value: Box::new(u16::shape()),
                        },
                        presence: Presence::Default(Value::Table(Vec::new())),
                    },
                    Field {
                        name: "default_stage",
                        doc: DEFAULT_STAGE_DOC.to_owned(),
                        shape: u8::shape(),
                        presence: Presence::Optional,
                    },
                    Field {
                        name: "shift",
                        doc: SHIFT_DOC.to_owned(),
                        shape: u16::shape(),
                        presence: Presence::Optional,
                    },
                ],
            })
        })
    }

    fn to_value(&self) -> Value {
        let stages: Vec<_> = self
            .stages
            .iter()
            .map(|(stage, dpi)| (stage.to_string(), dpi.to_value()))
            .collect();
        let mut entries = vec![("stages".to_owned(), Value::Table(stages))];
        if let Some(stage) = self.default_stage {
            entries.push(("default_stage".to_owned(), stage.to_value()));
        }
        if let Some(shift) = self.shift {
            entries.push(("shift".to_owned(), shift.to_value()));
        }
        Value::Table(entries)
    }

    fn from_node(node: &Node, cx: &mut ReadCx) -> Option<Self> {
        read_table(node, cx, |table, cx| {
            let stages = table.optional("stages", cx, read_stages);
            let default_stage = table.optional("default_stage", cx, u8::from_node);
            let shift = table.optional("shift", cx, u16::from_node);
            Some(Dpi {
                stages: stages?.unwrap_or_default(),
                default_stage: default_stage?,
                shift: shift?,
            })
        })
    }
}

/// A stage's number: digits with no leading zero, from 1 to 255.
pub(crate) fn stage_number(key: &str) -> Option<u8> {
    let plain = key.bytes().all(|b| b.is_ascii_digit()) && !key.starts_with('0');
    if plain { key.parse().ok() } else { None }
}

fn read_stages(node: &Node, cx: &mut ReadCx) -> Option<BTreeMap<u8, u16>> {
    let entries = read_map(node, cx, |key, value, cx| {
        let stage = stage_number(&key.name);
        if stage.is_none() {
            cx.error(&key.span, STAGE_RULE);
        }
        let dpi = u16::from_node(value, cx);
        Some((stage?, dpi?))
    })?;
    Some(entries.into_iter().collect())
}

impl FileType for MouseSettings {
    fn shape() -> Shape {
        Shape::Named("MouseSettings", || {
            Shape::Table(TableShape {
                fields: vec![
                    Field {
                        name: "dpi",
                        doc: DPI_DOC.to_owned(),
                        shape: Dpi::shape(),
                        presence: Presence::Default(Dpi::default().to_value()),
                    },
                    Field {
                        name: "report_rate",
                        doc: REPORT_RATE_DOC.to_owned(),
                        shape: u16::shape(),
                        presence: Presence::Optional,
                    },
                    Field {
                        name: "lighting_off",
                        doc: LIGHTING_OFF_DOC.to_owned(),
                        shape: bool::shape(),
                        presence: Presence::Optional,
                    },
                    Field {
                        name: "lighting",
                        doc: LIGHTING_DOC.to_owned(),
                        shape: Shape::Map {
                            keys: KeyKind::Id,
                            value: Box::new(Lighting::shape()),
                        },
                        presence: Presence::Default(Value::Table(Vec::new())),
                    },
                    Field {
                        name: "buttons",
                        doc: BUTTONS_DOC.to_owned(),
                        shape: buttons_shape(),
                        presence: Presence::Default(Value::Table(Vec::new())),
                    },
                    Field {
                        name: "gshift",
                        doc: GSHIFT_DOC.to_owned(),
                        shape: buttons_shape(),
                        presence: Presence::Default(Value::Table(Vec::new())),
                    },
                ],
            })
        })
    }

    fn to_value(&self) -> Value {
        let mut entries = vec![("dpi".to_owned(), self.dpi.to_value())];
        if let Some(rate) = self.report_rate {
            entries.push(("report_rate".to_owned(), rate.to_value()));
        }
        if let Some(off) = self.lighting_off {
            entries.push(("lighting_off".to_owned(), off.to_value()));
        }
        let lighting: Vec<_> = self
            .lighting
            .iter()
            .map(|(zone, light)| (zone.clone(), light.to_value()))
            .collect();
        entries.push(("lighting".to_owned(), Value::Table(lighting)));
        entries.push(("buttons".to_owned(), buttons_value(&self.buttons)));
        entries.push(("gshift".to_owned(), buttons_value(&self.gshift)));
        Value::Table(entries)
    }

    fn from_node(node: &Node, cx: &mut ReadCx) -> Option<Self> {
        read_table(node, cx, |table, cx| {
            let dpi = table.optional("dpi", cx, Dpi::from_node);
            let report_rate = table.optional("report_rate", cx, u16::from_node);
            let lighting_off = table.optional("lighting_off", cx, bool::from_node);
            let lighting = table.optional("lighting", cx, |node, cx| {
                read_id_map(node, cx, Lighting::from_node)
            });
            let buttons = table.optional("buttons", cx, read_buttons);
            let gshift = table.optional("gshift", cx, read_buttons);
            Some(MouseSettings {
                dpi: dpi?.unwrap_or_default(),
                report_rate: report_rate?,
                lighting_off: lighting_off?,
                lighting: lighting?.unwrap_or_default(),
                buttons: buttons?.unwrap_or_default(),
                gshift: gshift?.unwrap_or_default(),
            })
        })
    }
}

fn buttons_shape() -> Shape {
    Shape::Map {
        keys: KeyKind::Button,
        value: Box::new(ButtonAction::shape()),
    }
}

fn buttons_value(buttons: &BTreeMap<String, ButtonAction>) -> Value {
    let entries = buttons
        .iter()
        .map(|(name, action)| (name.clone(), action.to_value()));
    Value::Table(entries.collect())
}

impl FileType for Lighting {
    fn shape() -> Shape {
        Shape::Named("Lighting", || {
            let optional = |name, doc: &str, shape| Field {
                name,
                doc: doc.to_owned(),
                shape,
                presence: Presence::Optional,
            };
            Shape::Table(TableShape {
                fields: vec![
                    Field {
                        name: "effect",
                        doc: EFFECT_DOC.to_owned(),
                        shape: Shape::Choice(vec![
                            ("off", "No light.".to_owned()),
                            ("fixed", "One colour, always on.".to_owned()),
                            ("cycle", "Through all the colours.".to_owned()),
                            (
                                "breathing",
                                "One colour fading in and out. Not sent to a mouse yet.".to_owned(),
                            ),
                        ]),
                        presence: Presence::Required,
                    },
                    optional("rgb", RGB_DOC, Shape::Str(StrKind::Color)),
                    optional(
                        "period_ms",
                        PERIOD_DOC,
                        Values::<u16>::shape(&LIGHTING_PERIOD_MS),
                    ),
                    optional(
                        "brightness",
                        BRIGHTNESS_DOC,
                        Values::<u8>::shape(&LIGHTING_BRIGHTNESS),
                    ),
                ],
            })
        })
    }

    fn to_value(&self) -> Value {
        let (effect, rgb, period_ms, brightness) = match *self {
            Lighting::Off => ("off", None, None, None),
            // Full brightness is what a `fixed` light has without the key, so it isn't written.
            Lighting::Fixed { rgb, brightness } => (
                "fixed",
                Some(rgb),
                None,
                Some(brightness).filter(|&b| b != LIGHTING_FULL),
            ),
            Lighting::Cycle {
                period_ms,
                brightness,
            } => ("cycle", None, Some(period_ms), Some(brightness)),
            Lighting::Breathing {
                rgb,
                period_ms,
                brightness,
            } => ("breathing", Some(rgb), Some(period_ms), Some(brightness)),
        };
        let mut entries = vec![("effect".to_owned(), Value::Str(effect.to_owned()))];
        if let Some(rgb) = rgb {
            entries.push(("rgb".to_owned(), Value::Str(rgb_text(rgb))));
        }
        if let Some(period_ms) = period_ms {
            entries.push(("period_ms".to_owned(), period_ms.to_value()));
        }
        if let Some(brightness) = brightness {
            entries.push(("brightness".to_owned(), brightness.to_value()));
        }
        Value::Table(entries)
    }

    fn from_node(node: &Node, cx: &mut ReadCx) -> Option<Self> {
        read_table(node, cx, |table, cx| {
            let choices = ["off", "fixed", "cycle", "breathing"].map(|e| (e, e));
            let effect = table.required("effect", cx, |node, cx| read_choice(node, cx, choices));
            // `None` for a missing or bad value; the bad one is already reported
            let colour = matches!(effect, Some("fixed" | "breathing"));
            let timed = matches!(effect, Some("cycle" | "breathing"));
            let mut field = |key: &'static str, wanted: bool, why: &str| {
                let node = table.get(key);
                match node {
                    Some(node) if effect.is_some() && !wanted => {
                        cx.within(Seg::Key(key.to_owned()), |cx| cx.error(&node.span, why));
                    }
                    None if wanted => table.missing(key, cx, format!("missing `{key}`")),
                    _ => {}
                }
                node
            };
            let rgb = field("rgb", colour, "only `fixed` and `breathing` have an `rgb`");
            let period = field(
                "period_ms",
                timed,
                "only `cycle` and `breathing` have a `period_ms`",
            );
            // A `fixed` light may leave it out.
            let brightness = match effect {
                Some("fixed") => table.get("brightness"),
                _ => field(
                    "brightness",
                    timed,
                    "only `fixed`, `cycle` and `breathing` have a `brightness`",
                ),
            };
            let rgb = rgb.and_then(|node| {
                cx.within(Seg::Key("rgb".to_owned()), |cx| {
                    parse_str(node, cx, RGB_RULE, parse_rgb)
                })
            });
            let period_ms: Option<u16> = period.and_then(|node| {
                cx.within(Seg::Key("period_ms".to_owned()), |cx| {
                    LIGHTING_PERIOD_MS.read(node, cx)
                })
            });
            let brightness: Option<u8> = brightness.and_then(|node| {
                cx.within(Seg::Key("brightness".to_owned()), |cx| {
                    LIGHTING_BRIGHTNESS.read(node, cx)
                })
            });
            match effect? {
                "off" => Some(Lighting::Off),
                "fixed" => Some(Lighting::Fixed {
                    rgb: rgb?,
                    // Left out is full; one that's there but bad is already reported.
                    brightness: match table.get("brightness") {
                        Some(_) => brightness?,
                        None => LIGHTING_FULL,
                    },
                }),
                "cycle" => Some(Lighting::Cycle {
                    period_ms: period_ms?,
                    brightness: brightness?,
                }),
                _ => Some(Lighting::Breathing {
                    rgb: rgb?,
                    period_ms: period_ms?,
                    brightness: brightness?,
                }),
            }
        })
    }
}

/// A colour as #rrggbb, with either case of hex digit.
fn parse_rgb(text: &str) -> Option<[u8; 3]> {
    let hex = text.strip_prefix('#')?;
    if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let byte = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok();
    Some([byte(0)?, byte(2)?, byte(4)?])
}

fn rgb_text(rgb: [u8; 3]) -> String {
    format!("#{:02x}{:02x}{:02x}", rgb[0], rgb[1], rgb[2])
}

/// Reads a table keyed by ids, such as a mouse's zones, with `read` for each value. A key that
/// isn't an id is an error.
pub(crate) fn read_id_map<T>(
    node: &Node,
    cx: &mut ReadCx,
    read: fn(&Node, &mut ReadCx) -> Option<T>,
) -> Option<BTreeMap<String, T>> {
    let entries = read_map(node, cx, |key, value, cx| {
        let id = if is_valid_id(&key.name) {
            Some(key.name.clone())
        } else {
            cx.error(&key.span, ID_RULE);
            None
        };
        let value = read(value, cx);
        Some((id?, value?))
    })?;
    Some(entries.into_iter().collect())
}
