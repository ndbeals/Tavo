//! A mouse's settings in a profile file: its DPI stages, lighting and buttons, in their file form.

use std::collections::BTreeMap;

use tavo_core::Lighting;
use tavo_core::config::{ButtonAction, Dpi, MouseSettings, is_valid_id};

use crate::types::read_buttons;
use crate::{
    Field, FileType, ID_RULE, KeyKind, Node, Presence, ReadCx, Seg, Shape, StrKind, TableShape,
    Value, parse_str, read_choice, read_map, read_table,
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
const EFFECT_DOC: &str = "What the light does: `off` for no light, or `fixed` for one colour.";
const RGB_DOC: &str = "The colour, as #rrggbb. It's needed for `fixed` and not allowed otherwise.";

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
            let lighting = table.optional("lighting", cx, |node, cx| {
                read_id_map(node, cx, Lighting::from_node)
            });
            let buttons = table.optional("buttons", cx, read_buttons);
            let gshift = table.optional("gshift", cx, read_buttons);
            Some(MouseSettings {
                dpi: dpi?.unwrap_or_default(),
                report_rate: report_rate?,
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
            Shape::Table(TableShape {
                fields: vec![
                    Field {
                        name: "effect",
                        doc: EFFECT_DOC.to_owned(),
                        shape: Shape::Choice(vec![
                            ("off", "No light.".to_owned()),
                            ("fixed", "One colour, always on.".to_owned()),
                        ]),
                        presence: Presence::Required,
                    },
                    Field {
                        name: "rgb",
                        doc: RGB_DOC.to_owned(),
                        shape: Shape::Str(StrKind::Color),
                        presence: Presence::Optional,
                    },
                ],
            })
        })
    }

    fn to_value(&self) -> Value {
        match self {
            Lighting::Off => {
                Value::Table(vec![("effect".to_owned(), Value::Str("off".to_owned()))])
            }
            Lighting::Fixed { rgb } => Value::Table(vec![
                ("effect".to_owned(), Value::Str("fixed".to_owned())),
                ("rgb".to_owned(), Value::Str(rgb_text(*rgb))),
            ]),
        }
    }

    fn from_node(node: &Node, cx: &mut ReadCx) -> Option<Self> {
        read_table(node, cx, |table, cx| {
            let effect = table.required("effect", cx, |node, cx| {
                read_choice(node, cx, [("off", "off"), ("fixed", "fixed")])
            });
            let rgb_node = table.get("rgb");
            let rgb = rgb_node.map(|node| {
                cx.within(Seg::Key("rgb".to_owned()), |cx| {
                    parse_str(node, cx, RGB_RULE, parse_rgb)
                })
            });
            let effect = effect?;
            match (effect, rgb_node, rgb) {
                ("off", None, _) => Some(Lighting::Off),
                ("off", Some(node), _) => {
                    cx.within(Seg::Key("rgb".to_owned()), |cx| {
                        cx.error(&node.span, "only `fixed` has an `rgb`")
                    });
                    None
                }
                ("fixed", None, _) => {
                    table.missing("rgb", cx, "missing `rgb`");
                    None
                }
                ("fixed", Some(_), Some(Some(rgb))) => Some(Lighting::Fixed { rgb }),
                // A bad colour is already reported.
                _ => None,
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
