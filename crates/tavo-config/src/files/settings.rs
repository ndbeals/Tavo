//! `settings.toml`: the app's settings.

use tavo_core::config::{AppSettings, ProfileId};

use super::{ConfigFile, read_version, version_entry, version_field};
use crate::{Field, FileType, Node, Presence, ReadCx, Shape, TableShape, Value, read_table};

/// The app's settings as they're in `settings.toml`.
#[derive(Clone, Debug, PartialEq)]
pub struct SettingsFile(pub AppSettings);

const VERSION: i64 = 1;

const AUTO_SWITCH_DOC: &str = "Whether the app switches profiles by itself, by the running \
                               programs. Defaults to true.";
const PINNED_DOC: &str = "The profile to use all the time, whatever programs are running. Left \
                          out, none is pinned.";
const LIGHTING_LOCK_DOC: &str = "The profile whose lighting is kept, whatever profile is active. \
                                 Left out, none is locked.";

impl FileType for SettingsFile {
    fn shape() -> Shape {
        Shape::Named("SettingsFile", || {
            Shape::Table(TableShape {
                fields: vec![
                    version_field(VERSION),
                    Field {
                        name: "auto_switch",
                        doc: AUTO_SWITCH_DOC.to_owned(),
                        shape: bool::shape(),
                        presence: Presence::Default(Value::Bool(true)),
                    },
                    Field {
                        name: "pinned",
                        doc: PINNED_DOC.to_owned(),
                        shape: ProfileId::shape(),
                        presence: Presence::Optional,
                    },
                    Field {
                        name: "lighting_lock",
                        doc: LIGHTING_LOCK_DOC.to_owned(),
                        shape: ProfileId::shape(),
                        presence: Presence::Optional,
                    },
                ],
            })
        })
    }

    fn to_value(&self) -> Value {
        let settings = &self.0;
        let mut entries = vec![
            version_entry(VERSION),
            ("auto_switch".to_owned(), settings.auto_switch.to_value()),
        ];
        if let Some(pinned) = &settings.pinned {
            entries.push(("pinned".to_owned(), pinned.to_value()));
        }
        if let Some(lighting_lock) = &settings.lighting_lock {
            entries.push(("lighting_lock".to_owned(), lighting_lock.to_value()));
        }
        Value::Table(entries)
    }

    fn from_node(node: &Node, cx: &mut ReadCx) -> Option<Self> {
        read_version(node, cx, VERSION)?;
        read_table(node, cx, |table, cx| {
            table.get("version");
            let auto_switch = table.optional("auto_switch", cx, bool::from_node);
            let pinned = table.optional("pinned", cx, ProfileId::from_node);
            let lighting_lock = table.optional("lighting_lock", cx, ProfileId::from_node);
            Some(SettingsFile(AppSettings {
                auto_switch: auto_switch?.unwrap_or(true),
                pinned: pinned?,
                lighting_lock: lighting_lock?,
            }))
        })
    }
}

impl ConfigFile for SettingsFile {
    const VERSION: i64 = VERSION;
}
