//! Random files survive being created, read back and patched into each other. They're made from
//! the files' shapes, so every setting is tested.

use std::fmt::Debug;

use tavo_config::{
    ConfigFile, KeyKind, Node, Presence, ProfileFile, ReadCx, SettingsFile, Shape, StrKind,
    TableShape, Value,
};
use tavo_core::config::ProfileId;
use proptest::collection::vec;
use proptest::prelude::*;
use proptest::sample::select;

/// What the values depend on. Optional fields and map entries are there 60% of the time, so that
/// the settings deep in a mouse's table show up often.
#[derive(Copy, Clone)]
struct Make {
    /// How many more levels of lists and maps there can be, for a button's value, which can
    /// contain itself.
    levels: u32,
}

fn names(prefix: char, count: u8) -> Vec<String> {
    (1..=count).map(|n| format!("{prefix}{n}")).collect()
}

fn text() -> BoxedStrategy<String> {
    let characters = select(vec![
        'a', 'Z', '0', ' ', '\t', '\'', '"', '\\', '\r', '\n', '#', '=', ',', '[', '}', '@', 'é',
        'ゲ', '🎮', '\u{7f}', '\u{0}',
    ]);
    let characters = vec(characters, 0..6).prop_map(|text| text.into_iter().collect());
    prop_oneof![characters, "[a-z]{1,4}"].boxed()
}

impl Make {
    fn inside(self) -> Make {
        Make {
            levels: self.levels.saturating_sub(1),
        }
    }

    fn string(self, kind: StrKind) -> BoxedStrategy<String> {
        match kind {
            StrKind::Any => text(),
            // Not a reserved Windows name, which three letters could spell.
            StrKind::Id => "[a-z0-9_-]{1,3}"
                .prop_filter("a valid id", |id| ProfileId::new(id.clone()).is_ok())
                .boxed(),
            StrKind::Color => "#[0-9a-f]{6}".boxed(),
        }
    }

    fn value(self, shape: &Shape) -> BoxedStrategy<Value> {
        match shape {
            Shape::Bool => any::<bool>().prop_map(Value::Bool).boxed(),
            Shape::Int(range) => range.clone().prop_map(Value::Int).boxed(),
            Shape::Float(range) => {
                // A huge number is hundreds of digits long, which would make its list too long for
                // one line (see `MAKE`).
                let (min, max) = range.clone().into_inner();
                let (min, max) = (min.max(-1e9), max.min(1e9));
                let value = (0..=100u8).prop_map(move |n| min + (max - min) * f64::from(n) / 100.0);
                value.prop_map(Value::Float).boxed()
            }
            Shape::Str(kind) => self.string(*kind).prop_map(Value::Str).boxed(),
            Shape::Choice(choices) => {
                let names: Vec<&str> = choices.iter().map(|(name, _)| *name).collect();
                let name = select(names);
                name.prop_map(|name| Value::Str(name.to_owned())).boxed()
            }
            Shape::List { item, .. } => vec(self.inside().value(item), 0..=3)
                .prop_map(Value::List)
                .boxed(),
            Shape::Table(table) => self.table(table),
            Shape::Map { keys, .. } => self.map(shape, *keys),
            Shape::Tagged { variants, .. } => {
                let tables = variants.iter().map(|(_, table)| table.clone());
                let table = select(tables.collect::<Vec<_>>());
                table.prop_flat_map(move |table| self.table(&table)).boxed()
            }
            Shape::OneOf(shapes) => {
                // Out of levels: only the shapes that can't contain themselves.
                let shapes = shapes.iter().filter(|shape| {
                    self.levels > 0 || !matches!(shape, Shape::List { .. } | Shape::Map { .. })
                });
                proptest::strategy::Union::new(shapes.map(|shape| self.value(shape))).boxed()
            }
            // `effect` decides whether there's an `rgb`.
            Shape::Named("Lighting", _) => {
                let effect = |name: &str| ("effect".to_owned(), Value::Str(name.to_owned()));
                let off = Value::Table(vec![effect("off")]);
                let fixed = "#[0-9a-f]{6}".prop_map(move |rgb| {
                    Value::Table(vec![effect("fixed"), ("rgb".to_owned(), Value::Str(rgb))])
                });
                prop_oneof![Just(off), fixed].boxed()
            }
            Shape::Named(_, shape) => self.value(&shape()),
        }
    }

    fn table(self, table: &TableShape) -> BoxedStrategy<Value> {
        let mut fields = Vec::new();
        for field in &table.fields {
            let value = match field.name {
                "version" => Just(Value::Int(1)).boxed(),
                _ => self.value(&field.shape),
            };
            let value = match field.presence {
                Presence::Required => value.prop_map(Some).boxed(),
                Presence::Optional | Presence::Default(_) => {
                    proptest::option::weighted(0.6, value).boxed()
                }
            };
            let name = field.name.to_owned();
            fields.push(value.prop_map(move |value| Some((name.clone(), value?))));
        }
        let table = fields.prop_map(|fields| Value::Table(fields.into_iter().flatten().collect()));
        table.boxed()
    }

    fn map(self, shape: &Shape, keys: KeyKind) -> BoxedStrategy<Value> {
        let keys = match keys {
            KeyKind::Id | KeyKind::Any => names('a', 3),
            KeyKind::Stage => vec!["1".into(), "2".into(), "255".into()],
        };
        let inside = self.inside();
        let mut entries = Vec::new();
        for key in keys {
            let value = inside.value(&shape.map_value(&key).expect("a valid key"));
            let entry = proptest::option::weighted(0.6, value);
            entries.push(entry.prop_map(move |value| Some((key.clone(), value?))));
        }
        let map = entries.prop_map(|entries| Value::Table(entries.into_iter().flatten().collect()));
        map.boxed()
    }

    fn file<T: ConfigFile + Debug>(self) -> impl Strategy<Value = T> {
        self.value(&T::shape()).prop_map(|value| {
            let mut cx = ReadCx::new();
            let file = T::from_node(&Node::from_value(&value), &mut cx);
            file.unwrap_or_else(|| panic!("{:#?}\n{value:#?}", cx.into_diagnostics("")))
        })
    }
}

/// Each line of `text`, which can't have multi-line strings, gets a comment above it and one at its
/// end, such as `#above 3` and `#after 3`.
fn with_comments(text: &str) -> String {
    let mut out = String::new();
    for (i, line) in text.lines().enumerate() {
        if line.is_empty() {
            out.push('\n');
        } else {
            let indent = &line[..line.len() - line.trim_start().len()];
            out.push_str(&format!("{indent}#above {i}.\n{line} #after {i}.\n"));
        }
    }
    out
}

fn read<T: ConfigFile>(text: &str) -> Result<T, TestCaseError> {
    let parsed = T::read(text);
    let parsed = parsed.map_err(|e| TestCaseError::fail(format!("{e:#?}\n{text}")))?;
    Ok(parsed.value)
}

fn patch<T: ConfigFile>(file: &T, text: &str) -> Result<String, TestCaseError> {
    let patched = file.patch(text);
    patched.map_err(|e| TestCaseError::fail(format!("{e:?}\n{text}")))
}

fn check<T: ConfigFile + Debug>(a: &T, b: &T) -> Result<(), TestCaseError> {
    let text = patch(a, "")?;
    prop_assert_eq!(&read::<T>(&text)?, a);
    prop_assert_eq!(&patch(a, &text)?, &text);

    let text = with_comments(&text);
    prop_assert_eq!(&read::<T>(&text)?, a);
    prop_assert_eq!(&patch(a, &text)?, &text);

    let patched = patch(b, &text)?;
    prop_assert_eq!(&read::<T>(&patched)?, b);
    // What's left can still be edited.
    let restored = patch(a, &patched)?;
    prop_assert_eq!(&read::<T>(&restored)?, a);

    // The two comments of each line either both stay, or are both deleted with what they're about.
    for i in 0..text.lines().count() {
        let count = |place: &str| patched.matches(&format!("#{place} {i}.\n")).count();
        let counts = (count("above"), count("after"));
        prop_assert!(
            counts == (0, 0) || counts == (1, 1),
            "line {i}: {counts:?}\n{text}\n{patched}"
        );
    }
    Ok(())
}

/// 64 cases, unless `PROPTEST_CASES` says otherwise.
fn config() -> ProptestConfig {
    let mut config = ProptestConfig::default();
    if std::env::var_os("PROPTEST_CASES").is_none() {
        config.cases = 64;
    }
    config.failure_persistence = None;
    config
}

/// A button's value can be a list or table of scalars, but no deeper, so that it always fits on one
/// line. A value on several lines that becomes a different kind of value is refused when it has
/// comments inside, because they'd have nowhere to go, and every line here has comments.
const MAKE: Make = Make { levels: 3 };

proptest! {
    #![proptest_config(config())]

    #[test]
    fn profile_files(a in MAKE.file::<ProfileFile>(), b in MAKE.file::<ProfileFile>()) {
        check(&a, &b)?;
    }

    #[test]
    fn settings_files(a in MAKE.file::<SettingsFile>(), b in MAKE.file::<SettingsFile>()) {
        check(&a, &b)?;
    }
}
