//! Buttons, macro steps and macros in their file form. A button or step is a table with one key,
//! such as `{ key = "ctrl+c" }`; a button can also be `"off"`.

use std::collections::BTreeMap;

use tavo_core::config::{
    ButtonAction, DpiAction, KeyCombo, MacroDef, Media, MouseButton, ProfileAction, Step, Tilt,
    button_number, parse_combo, parse_media,
};

use crate::{
    Field, FileType, Node, NodeKey, NodeKind, Presence, ReadCx, Seg, Shape, StrKind, TableShape,
    Value, closest_name, parse_str, read_choice, read_map, read_table,
};

const KEY_RULE: &str = "not a key: use key names joined with `+`, like `ctrl+shift+escape`";
const MEDIA_RULE: &str = "not a media key: use a name like `play_pause`";
const PROFILE_RULE: &str = "not a profile: use `cycle`, `previous` or a profile's id";
const BUTTON_RULE: &str = "not a button: use g1 to g16";
const NAME_RULE: &str = "not a macro name: use 1 to 64 characters, not all spaces";
const SEQUENCE_RULE: &str = "a `sequence` has `press`, `hold` and `release`, not `steps`";

const MOUSE_BUTTONS: [(&str, MouseButton, &str); 5] = [
    ("left", MouseButton::Left, "The left button."),
    ("right", MouseButton::Right, "The right button."),
    (
        "middle",
        MouseButton::Middle,
        "The middle button (wheel click).",
    ),
    ("back", MouseButton::Back, "The back button."),
    ("forward", MouseButton::Forward, "The forward button."),
];
const DPI_ACTIONS: [(&str, DpiAction, &str); 5] = [
    ("shift", DpiAction::Shift, "The shift DPI while held."),
    (
        "next",
        DpiAction::Next,
        "The next stage, stopping at the last.",
    ),
    (
        "previous",
        DpiAction::Previous,
        "The previous stage, stopping at the first.",
    ),
    (
        "cycle",
        DpiAction::Cycle,
        "The next stage, after the last the first.",
    ),
    ("default", DpiAction::Default, "The default stage."),
];
const TILTS: [(&str, Tilt, &str); 2] = [
    ("left", Tilt::Left, "Scrolls left."),
    ("right", Tilt::Right, "Scrolls right."),
];

/// Makes a macro of this kind from its `steps`; `None` for a `sequence`, which has three lists.
type Make = Option<fn(Vec<Step>) -> MacroDef>;
const KINDS: [(&str, Make, &str); 4] = [
    (
        "once",
        Some(|steps| MacroDef::Once { steps }),
        "Runs `steps` once per press.",
    ),
    (
        "while_held",
        Some(|steps| MacroDef::WhileHeld { steps }),
        "Runs `steps`, then again while the button is held.",
    ),
    (
        "toggle",
        Some(|steps| MacroDef::Toggle { steps }),
        "A press starts repeating `steps`; the next press or a `stop` ends it.",
    ),
    (
        "sequence",
        None,
        "`press` once, `hold` repeated while held, `release` on release.",
    ),
];

fn choice<T>(entries: &[(&'static str, T, &str)]) -> Shape {
    Shape::Choice(
        entries
            .iter()
            .map(|(name, _, doc)| (*name, (*doc).to_owned()))
            .collect(),
    )
}

fn read_in<T: Copy>(
    node: &Node,
    cx: &mut ReadCx,
    entries: &[(&'static str, T, &str)],
) -> Option<T> {
    read_choice(
        node,
        cx,
        entries.iter().map(|(name, value, _)| (*name, *value)),
    )
}

/// A table of fields, each optional, of which a value has exactly one.
fn one_of(fields: &[(&'static str, &str, Shape)]) -> Shape {
    let field = |(name, doc, shape): &(&'static str, &str, Shape)| Field {
        name,
        doc: (*doc).to_owned(),
        shape: shape.clone(),
        presence: Presence::Optional,
    };
    Shape::Table(TableShape {
        fields: fields.iter().map(field).collect(),
    })
}

/// The only key of a table, and its value. `what` is "a button" or "a step".
fn only_key<'a>(node: &'a Node, cx: &mut ReadCx, what: &str) -> Option<(&'a NodeKey, &'a Node)> {
    let NodeKind::Table(entries) = &node.kind else {
        cx.wrong_type(node, "a table");
        return None;
    };
    if let [(key, value)] = &entries[..] {
        return Some((key, value));
    }
    cx.error(&node.span, format!("{what} is one table with one key"));
    None
}

fn unknown_key(key: &NodeKey, cx: &mut ReadCx, what: &str, names: &[&str]) {
    let message = match closest_name(&key.name, names.iter().copied()) {
        Some(name) => format!("unknown {what}; did you mean `{name}`?"),
        None => format!("unknown {what}; use one of `{}`", names.join("`, `")),
    };
    cx.error(&key.span, message);
}

/// A macro's name is what the window shows, so any short text on one line.
pub(crate) fn is_macro_name(name: &str) -> bool {
    !name.trim().is_empty() && name.chars().count() <= 64 && !name.chars().any(char::is_control)
}

fn read_macro_name(node: &Node, cx: &mut ReadCx) -> Option<String> {
    parse_str(node, cx, NAME_RULE, |name| {
        is_macro_name(name).then(|| name.to_owned())
    })
}

/// Reads a profile's macros by name.
pub(crate) fn read_macros(node: &Node, cx: &mut ReadCx) -> Option<BTreeMap<String, MacroDef>> {
    let entries = read_map(node, cx, |key, value, cx| {
        let name = is_macro_name(&key.name).then(|| key.name.clone());
        if name.is_none() {
            cx.error(&key.span, NAME_RULE);
        }
        let def = MacroDef::from_node(value, cx);
        Some((name?, def?))
    })?;
    Some(entries.into_iter().collect())
}

fn read_combo(node: &Node, cx: &mut ReadCx) -> Option<KeyCombo> {
    parse_str(node, cx, KEY_RULE, |text| parse_combo(text).ok())
}

fn read_media(node: &Node, cx: &mut ReadCx) -> Option<Media> {
    parse_str(node, cx, MEDIA_RULE, |text| parse_media(text).ok())
}

fn one(key: &str, value: Value) -> Value {
    Value::Table(vec![(key.to_owned(), value)])
}

fn text(value: impl Into<String>) -> Value {
    Value::Str(value.into())
}

fn name_of<T: PartialEq>(entries: &[(&'static str, T, &str)], value: &T) -> Value {
    let found = entries.iter().find(|(_, v, _)| v == value);
    text(found.map_or("", |(name, _, _)| *name))
}

const ACTIONS: [&str; 9] = [
    "mouse", "key", "media", "dpi", "profile", "macro", "stop", "tilt", "gshift",
];

impl FileType for ButtonAction {
    fn shape() -> Shape {
        Shape::Named("ButtonAction", || {
            Shape::OneOf(vec![
                Shape::Choice(vec![
                    ("off", "Does nothing.".to_owned()),
                    (
                        "battery",
                        "Shows the battery level on the DPI lights.".to_owned(),
                    ),
                ]),
                one_of(&[
                    (
                        "mouse",
                        "Acts as this mouse button.",
                        choice(&MOUSE_BUTTONS),
                    ),
                    (
                        "key",
                        "Presses keys, like `ctrl+c`.",
                        Shape::Str(StrKind::Any),
                    ),
                    (
                        "media",
                        "Presses a media key, like `play_pause`.",
                        Shape::Str(StrKind::Any),
                    ),
                    ("dpi", "Changes the DPI stage.", choice(&DPI_ACTIONS)),
                    (
                        "profile",
                        "Switches profile: `cycle`, `previous` or a profile's id.",
                        Shape::Str(StrKind::Id),
                    ),
                    (
                        "macro",
                        "Runs the macro with this name.",
                        Shape::Str(StrKind::Any),
                    ),
                    (
                        "stop",
                        "Stops the macro with this name.",
                        Shape::Str(StrKind::Any),
                    ),
                    ("tilt", "Scrolls sideways while held.", choice(&TILTS)),
                    ("gshift", "`true`: G-Shift while held.", Shape::Bool),
                ]),
            ])
        })
    }

    fn to_value(&self) -> Value {
        match self {
            ButtonAction::Off => text("off"),
            ButtonAction::Mouse(b) => one("mouse", name_of(&MOUSE_BUTTONS, b)),
            ButtonAction::Key(c) => one("key", text(*c)),
            ButtonAction::Media(m) => one("media", text(*m)),
            ButtonAction::Dpi(d) => one("dpi", name_of(&DPI_ACTIONS, d)),
            ButtonAction::Profile(p) => one("profile", text(p.clone())),
            ButtonAction::Macro(name) => one("macro", text(name.clone())),
            ButtonAction::Stop(name) => one("stop", text(name.clone())),
            ButtonAction::Tilt(t) => one("tilt", name_of(&TILTS, t)),
            ButtonAction::GShift => one("gshift", Value::Bool(true)),
            ButtonAction::Battery => text("battery"),
        }
    }

    fn from_node(node: &Node, cx: &mut ReadCx) -> Option<Self> {
        if let NodeKind::Str(_) = node.kind {
            return read_choice(
                node,
                cx,
                [
                    ("off", ButtonAction::Off),
                    ("battery", ButtonAction::Battery),
                ],
            );
        }
        if !matches!(node.kind, NodeKind::Table(_)) {
            cx.wrong_type(node, "`\"off\"`, `\"battery\"` or a table");
            return None;
        }
        let (key, value) = only_key(node, cx, "a button")?;
        cx.within(Seg::Key(key.name.clone()), |cx| match key.name.as_str() {
            "mouse" => read_in(value, cx, &MOUSE_BUTTONS).map(ButtonAction::Mouse),
            "key" => read_combo(value, cx).map(ButtonAction::Key),
            "media" => read_media(value, cx).map(ButtonAction::Media),
            "dpi" => read_in(value, cx, &DPI_ACTIONS).map(ButtonAction::Dpi),
            "profile" => parse_str(value, cx, PROFILE_RULE, |text| {
                ProfileAction::try_from(text.to_owned()).ok()
            })
            .map(ButtonAction::Profile),
            "macro" => read_macro_name(value, cx).map(ButtonAction::Macro),
            "stop" => read_macro_name(value, cx).map(ButtonAction::Stop),
            "tilt" => read_in(value, cx, &TILTS).map(ButtonAction::Tilt),
            "gshift" => {
                let on = bool::from_node(value, cx)?;
                if !on {
                    cx.error(&value.span, "`gshift` can only be `true`");
                }
                on.then_some(ButtonAction::GShift)
            }
            _ => {
                unknown_key(key, cx, "action", &ACTIONS);
                None
            }
        })
    }
}

const STEPS: [&str; 7] = ["tap", "down", "up", "wait", "text", "click", "media"];

impl FileType for Step {
    fn shape() -> Shape {
        Shape::Named("Step", || {
            one_of(&[
                (
                    "tap",
                    "Presses and releases keys, 20 ms apart.",
                    Shape::Str(StrKind::Any),
                ),
                (
                    "down",
                    "Presses keys and keeps them down.",
                    Shape::Str(StrKind::Any),
                ),
                ("up", "Releases keys.", Shape::Str(StrKind::Any)),
                ("wait", "Waits this many milliseconds.", u16::shape()),
                ("text", "Types this text.", Shape::Str(StrKind::Any)),
                ("click", "Clicks this mouse button.", choice(&MOUSE_BUTTONS)),
                ("media", "Presses a media key.", Shape::Str(StrKind::Any)),
            ])
        })
    }

    fn to_value(&self) -> Value {
        match self {
            Step::Tap(c) => one("tap", text(*c)),
            Step::Down(c) => one("down", text(*c)),
            Step::Up(c) => one("up", text(*c)),
            Step::Wait(ms) => one("wait", ms.to_value()),
            Step::Text(t) => one("text", text(t.clone())),
            Step::Click(b) => one("click", name_of(&MOUSE_BUTTONS, b)),
            Step::Media(m) => one("media", text(*m)),
        }
    }

    fn from_node(node: &Node, cx: &mut ReadCx) -> Option<Self> {
        let (key, value) = only_key(node, cx, "a step")?;
        cx.within(Seg::Key(key.name.clone()), |cx| match key.name.as_str() {
            "tap" => read_combo(value, cx).map(Step::Tap),
            "down" => read_combo(value, cx).map(Step::Down),
            "up" => read_combo(value, cx).map(Step::Up),
            "wait" => u16::from_node(value, cx).map(Step::Wait),
            "text" => String::from_node(value, cx).map(Step::Text),
            "click" => read_in(value, cx, &MOUSE_BUTTONS).map(Step::Click),
            "media" => read_media(value, cx).map(Step::Media),
            _ => {
                unknown_key(key, cx, "step", &STEPS);
                None
            }
        })
    }
}

impl FileType for MacroDef {
    fn shape() -> Shape {
        // A table like `Lighting`, not `Shape::Tagged`: a patch can then change a macro's kind.
        Shape::Named("MacroDef", || {
            let steps = |name, doc: &str| Field {
                name,
                doc: doc.to_owned(),
                shape: Vec::<Step>::shape(),
                presence: Presence::Optional,
            };
            Shape::Table(TableShape {
                fields: vec![
                    Field {
                        name: "kind",
                        doc: "How the macro runs.".to_owned(),
                        shape: choice(&KINDS),
                        presence: Presence::Required,
                    },
                    steps(
                        "steps",
                        "The steps of a macro that isn't a `sequence`, in order.",
                    ),
                    steps("press", "A `sequence`'s steps run once on press."),
                    steps("hold", "A `sequence`'s steps repeated while held."),
                    steps("release", "A `sequence`'s steps run once on release."),
                ],
            })
        })
    }

    fn to_value(&self) -> Value {
        let (kind, lists) = match self {
            MacroDef::Once { steps } => ("once", vec![("steps", steps)]),
            MacroDef::WhileHeld { steps } => ("while_held", vec![("steps", steps)]),
            MacroDef::Toggle { steps } => ("toggle", vec![("steps", steps)]),
            MacroDef::Sequence {
                press,
                hold,
                release,
            } => (
                "sequence",
                vec![("press", press), ("hold", hold), ("release", release)],
            ),
        };
        let mut entries = vec![("kind".to_owned(), text(kind))];
        entries.extend(lists.into_iter().map(|(k, v)| (k.to_owned(), v.to_value())));
        Value::Table(entries)
    }

    fn from_node(node: &Node, cx: &mut ReadCx) -> Option<Self> {
        read_table(node, cx, |table, cx| {
            let kinds = KINDS.map(|(name, make, _)| (name, make));
            if let Some(make) = table.tag("kind", cx, kinds)? {
                return table
                    .required("steps", cx, Vec::<Step>::from_node)
                    .map(make);
            }
            let stray = table.get("steps");
            if let Some(node) = stray {
                let seg = Seg::Key("steps".to_owned());
                cx.within(seg, |cx| cx.error(&node.span, SEQUENCE_RULE));
            }
            let press = table.optional("press", cx, Vec::<Step>::from_node);
            let hold = table.optional("hold", cx, Vec::<Step>::from_node);
            let release = table.optional("release", cx, Vec::<Step>::from_node);
            let sequence = MacroDef::Sequence {
                press: press?.unwrap_or_default(),
                hold: hold?.unwrap_or_default(),
                release: release?.unwrap_or_default(),
            };
            stray.is_none().then_some(sequence)
        })
    }
}

/// A button's number from its name, written only as `g1` to `g16`: not `G4` or `g04`, so each
/// button has one key and inherits as one setting.
pub(crate) fn button_key(name: &str) -> Option<u8> {
    button_number(name).filter(|n| format!("g{n}") == name)
}

/// Reads a table of buttons by name, `g1` to `g16`. Another name is an error.
pub(crate) fn read_buttons(node: &Node, cx: &mut ReadCx) -> Option<BTreeMap<String, ButtonAction>> {
    let entries = read_map(node, cx, |key, value, cx| {
        let name = button_key(&key.name).map(|_| key.name.clone());
        if name.is_none() {
            match button_number(&key.name) {
                Some(n) => cx.error(&key.span, format!("not a button; did you mean `g{n}`?")),
                None => cx.error(&key.span, BUTTON_RULE),
            }
        }
        let action = ButtonAction::from_node(value, cx);
        Some((name?, action?))
    })?;
    Some(entries.into_iter().collect())
}
