//! What the file format allows, and the descriptions of its fields and values.

use std::any::TypeId;
use std::borrow::Cow;
use std::collections::HashMap;
use std::ops::RangeInclusive;
use std::sync::{LazyLock, Mutex, PoisonError};

use schemars::{JsonSchema, SchemaGenerator};
use serde_json::Value as Json;

use tavo_core::config::is_valid_id;

use crate::Value;
use crate::types::{button_key, is_macro_name, stage_number};

/// What a value can be in a file.
#[derive(Clone, Debug)]
pub enum Shape {
    Bool,
    Int(RangeInclusive<i64>),
    /// Finite numbers. Whole numbers are allowed too.
    Float(RangeInclusive<f64>),
    Str(StrKind),
    /// One of these strings. Each has its description.
    Choice(Vec<(&'static str, String)>),
    List {
        item: Box<Shape>,
        /// The key whose value identifies an item.
        id_key: Option<&'static str>,
        /// The key whose value says what kind of item it is. Items of different kinds never
        /// match each other.
        kind_key: Option<&'static str>,
    },
    Table(TableShape),
    /// A table whose keys aren't fixed.
    Map {
        keys: KeyKind,
        value: Box<Shape>,
    },
    /// A table whose `tag` key says which variant it is. Make the variants with
    /// [`TableShape::variant`], so that each one's fields start with the tag, which holds the
    /// variant's description.
    Tagged {
        tag: &'static str,
        variants: Vec<(&'static str, TableShape)>,
    },
    OneOf(Vec<Shape>),
    /// A shape with a name, made only when needed, so that shapes can contain themselves.
    Named(&'static str, fn() -> Shape),
}

/// The text a string can hold.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum StrKind {
    Any,
    Id,
    Color,
}

/// The keys of a [`Shape::Map`].
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum KeyKind {
    /// An id, such as a mouse's model key or a lighting zone.
    Id,
    /// A macro's name.
    Name,
    /// A DPI stage's number, from 1.
    Stage,
    /// A button's name, `g1` to `g16`.
    Button,
}

/// A table's fields, in Rust field order.
#[derive(Clone, Debug)]
pub struct TableShape {
    pub fields: Vec<Field>,
}

#[derive(Clone, Debug)]
pub struct Field {
    /// The key in the file.
    pub name: &'static str,
    /// The Rust doc comment, with its line breaks.
    pub doc: String,
    pub shape: Shape,
    pub presence: Presence,
}

/// What it means when a field is missing.
#[derive(Clone, Debug, PartialEq)]
pub enum Presence {
    /// It's an error.
    Required,
    /// Its value is `None`.
    Optional,
    /// It has this value.
    Default(Value),
}

impl Shape {
    /// The value of an empty table, if that's allowed: every default, without the optional
    /// fields. `None` for anything that isn't a table or map, or that has a required field. Those
    /// have a default only as a field, in its [`Presence`].
    pub fn default_value(&self) -> Option<Value> {
        match self {
            Shape::Table(table) => {
                let mut entries = Vec::new();
                for field in &table.fields {
                    match &field.presence {
                        Presence::Required => return None,
                        Presence::Optional => {}
                        Presence::Default(value) => {
                            entries.push((field.name.to_owned(), value.clone()));
                        }
                    }
                }
                Some(Value::Table(entries))
            }
            Shape::Map { .. } => Some(Value::Table(Vec::new())),
            Shape::Named(_, shape) => shape().default_value(),
            Shape::Bool
            | Shape::Int(_)
            | Shape::Float(_)
            | Shape::Str(_)
            | Shape::Choice(_)
            | Shape::List { .. }
            | Shape::Tagged { .. }
            | Shape::OneOf(_) => None,
        }
    }
}

impl KeyKind {
    /// The shape of the entry under `key`, given the map's `value` shape, or `None` if `key` isn't
    /// spelled like one of these keys.
    fn value_for(self, key: &str, value: &Shape) -> Option<Shape> {
        let allowed = match self {
            KeyKind::Id => is_valid_id(key),
            KeyKind::Name => is_macro_name(key),
            KeyKind::Stage => stage_number(key).is_some(),
            KeyKind::Button => button_key(key).is_some(),
        };
        allowed.then(|| value.clone())
    }
}

impl Shape {
    /// For a [`Shape::Map`]: the shape of the entry under `key`, or `None` if the key isn't spelled
    /// like one of the map's keys (or this isn't a map). It sees through [`Shape::Named`].
    pub fn map_value(&self, key: &str) -> Option<Shape> {
        match self {
            Shape::Map { keys, value } => keys.value_for(key, value),
            Shape::Named(_, shape) => shape().map_value(key),
            _ => None,
        }
    }
}

impl TableShape {
    /// A variant for [`Shape::Tagged`]: its required `tag` field, described by `doc`, then
    /// `fields`.
    pub fn variant(
        tag: &'static str,
        name: &'static str,
        doc: &str,
        mut fields: Vec<Field>,
    ) -> (&'static str, TableShape) {
        let tag = Field {
            name: tag,
            doc: doc.to_owned(),
            shape: Shape::Choice(vec![(name, doc.to_owned())]),
            presence: Presence::Required,
        };
        fields.insert(0, tag);
        (name, TableShape { fields })
    }
}

/// A core type's doc comments, taken from its IPC schema. Everything is looked up by its Rust
/// name, not its name in the file. Looking up something that doesn't have a description panics.
pub struct Docs {
    type_name: Cow<'static, str>,
    schema: Json,
}

impl Docs {
    /// Works out each type's schema only once.
    pub fn of<T: JsonSchema + 'static>() -> &'static Docs {
        static CACHE: LazyLock<Mutex<HashMap<TypeId, &'static Docs>>> =
            LazyLock::new(Mutex::default);
        let mut cache = CACHE.lock().unwrap_or_else(PoisonError::into_inner);
        let &mut docs = cache.entry(TypeId::of::<T>()).or_insert_with(|| {
            Box::leak(Box::new(Docs {
                type_name: T::schema_name(),
                schema: T::json_schema(&mut SchemaGenerator::default()).to_value(),
            }))
        });
        docs
    }

    /// A struct's field.
    #[track_caller]
    pub fn field(&self, field: &str) -> &str {
        self.found(description(&self.schema["properties"][field]), field)
    }

    /// An enum's variant, with or without data.
    #[track_caller]
    pub fn variant(&self, variant: &str) -> &str {
        let schema = self.variant_schema(variant);
        self.found(schema.and_then(description), variant)
    }

    /// A field written directly in an enum's variant, such as `bands` in `Ranges { bands }`.
    #[track_caller]
    pub fn variant_field(&self, variant: &str, field: &str) -> &str {
        let schema = self.variant_schema(variant);
        let doc = schema.and_then(|schema| description(&schema["properties"][field]));
        self.found(doc, &format!("{variant}::{field}"))
    }

    /// The [`Shape::Choice`] entry for a variant without data. Panics unless `value` matches the
    /// variant's name, because these enums use the same text in files and over IPC.
    #[track_caller]
    pub fn choice(&self, variant: &str, value: &'static str) -> (&'static str, String) {
        let expected = snake_case(variant);
        assert_eq!(value, expected, "{}::{variant} in files", self.type_name);
        (value, self.variant(variant).to_owned())
    }

    fn variant_schema(&self, variant: &str) -> Option<&Json> {
        let name = snake_case(variant);
        let mut variants = self.schema["oneOf"].as_array()?.iter();
        variants.find(|v| v["const"] == name || v["properties"]["type"]["const"] == name)
    }

    #[track_caller]
    fn found<'a>(&self, doc: Option<&'a str>, name: &str) -> &'a str {
        doc.unwrap_or_else(|| {
            panic!(
                "no description for `{name}` in `{}`: it has no doc comment, the name is wrong, \
                 or serde renames it",
                self.type_name
            )
        })
    }
}

fn description(schema: &Json) -> Option<&str> {
    schema["description"].as_str().filter(|doc| !doc.is_empty())
}

/// A variant's name after serde's `rename_all = "snake_case"`, which all core's enums use.
fn snake_case(variant: &str) -> String {
    let mut name = String::new();
    for (i, c) in variant.char_indices() {
        if i > 0 && c.is_ascii_uppercase() {
            name.push('_');
        }
        name.push(c.to_ascii_lowercase());
    }
    name
}
