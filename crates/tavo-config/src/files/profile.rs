//! A profile's file. Its id is the file's name, so the file doesn't hold one.

use tavo_core::config::{MacroDef, MouseSettings, Profile, ProfileId};

use super::{ConfigFile, read_version, version_entry, version_field};
use crate::types::{read_id_map, read_macros};
use crate::{
    Field, FileType, KeyKind, Node, NodeKind, Presence, ReadCx, Shape, TableShape, Value,
    read_table,
};

/// A profile's file, which holds everything in a [`Profile`] but its id.
#[derive(Clone, Debug, PartialEq)]
pub struct ProfileFile(pub Profile);

const VERSION: i64 = 1;

const NAME_DOC: &str = "The profile's name, as the app shows it.";
const PARENT_DOC: &str = "The profile this one inherits from. Left out, it has no parent.";
const STANDALONE_DOC: &str = "Whether this profile inherits from nothing, not even `default`. \
                              Then `parent` is ignored. Defaults to false.";
const AUTO_SWITCH_DOC: &str = "Whether the app switches to this profile when one of its `apps` \
                               is running. Defaults to true.";
const APPS_DOC: &str = "The names of the programs that switch to this profile when they run, \
                        such as `game.exe`.";
const RUNNING_APPS_DOC: &str = "Programs that switch to this profile for as long as they run, \
                                written as in `apps`.";
const ONBOARD_DOC: &str = "The on-board profile slot, 2 to 5, that `tavo profile save` writes \
                           it to. Left out, it's a host-mode profile only. Not inherited.";
const MACROS_DOC: &str = "Macros by name, which any mouse's buttons can run.";
const ONBOARD_RULE: &str = "onboard must be 2–5 (slot 1 is default's)";
const MICE_DOC: &str = "Each mouse's settings, by model key such as `g502-lightspeed`. A mouse \
                        with no entry has nothing set.";

impl FileType for ProfileFile {
    fn shape() -> Shape {
        Shape::Named("ProfileFile", || {
            Shape::Table(TableShape {
                fields: vec![
                    version_field(VERSION),
                    Field {
                        name: "name",
                        doc: NAME_DOC.to_owned(),
                        shape: String::shape(),
                        presence: Presence::Required,
                    },
                    Field {
                        name: "parent",
                        doc: PARENT_DOC.to_owned(),
                        shape: ProfileId::shape(),
                        presence: Presence::Optional,
                    },
                    Field {
                        name: "standalone",
                        doc: STANDALONE_DOC.to_owned(),
                        shape: bool::shape(),
                        presence: Presence::Default(Value::Bool(false)),
                    },
                    Field {
                        name: "auto_switch",
                        doc: AUTO_SWITCH_DOC.to_owned(),
                        shape: bool::shape(),
                        presence: Presence::Default(Value::Bool(true)),
                    },
                    Field {
                        name: "onboard",
                        doc: ONBOARD_DOC.to_owned(),
                        shape: Shape::Int(2..=5),
                        presence: Presence::Optional,
                    },
                    Field {
                        name: "apps",
                        doc: APPS_DOC.to_owned(),
                        shape: Vec::<String>::shape(),
                        presence: Presence::Default(Value::List(Vec::new())),
                    },
                    Field {
                        name: "running_apps",
                        doc: RUNNING_APPS_DOC.to_owned(),
                        shape: Vec::<String>::shape(),
                        presence: Presence::Default(Value::List(Vec::new())),
                    },
                    Field {
                        name: "mice",
                        doc: MICE_DOC.to_owned(),
                        shape: Shape::Map {
                            keys: KeyKind::Id,
                            value: Box::new(MouseSettings::shape()),
                        },
                        presence: Presence::Default(Value::Table(Vec::new())),
                    },
                    Field {
                        name: "macros",
                        doc: MACROS_DOC.to_owned(),
                        shape: Shape::Map {
                            keys: KeyKind::Name,
                            value: Box::new(MacroDef::shape()),
                        },
                        presence: Presence::Default(Value::Table(Vec::new())),
                    },
                ],
            })
        })
    }

    fn to_value(&self) -> Value {
        let profile = &self.0;
        let mut entries = vec![
            version_entry(VERSION),
            ("name".to_owned(), profile.name.to_value()),
        ];
        if let Some(parent) = &profile.parent {
            entries.push(("parent".to_owned(), parent.to_value()));
        }
        if profile.standalone {
            entries.push(("standalone".to_owned(), profile.standalone.to_value()));
        }
        entries.push(("auto_switch".to_owned(), profile.auto_switch.to_value()));
        if let Some(slot) = profile.onboard {
            entries.push(("onboard".to_owned(), slot.to_value()));
        }
        entries.push(("apps".to_owned(), profile.apps.to_value()));
        if !profile.running_apps.is_empty() {
            let running = profile.running_apps.to_value();
            entries.push(("running_apps".to_owned(), running));
        }
        let mice: Vec<_> = profile
            .mice
            .iter()
            .map(|(model, settings)| (model.clone(), settings.to_value()))
            .collect();
        entries.push(("mice".to_owned(), Value::Table(mice)));
        let macros = profile
            .macros
            .iter()
            .map(|(name, m)| (name.clone(), m.to_value()));
        entries.push(("macros".to_owned(), Value::Table(macros.collect())));
        Value::Table(entries)
    }

    fn from_node(node: &Node, cx: &mut ReadCx) -> Option<Self> {
        read_version(node, cx, VERSION)?;
        read_table(node, cx, |table, cx| {
            table.get("version");
            let name = table.required("name", cx, String::from_node);
            let parent = table.optional("parent", cx, ProfileId::from_node);
            let standalone = table.optional("standalone", cx, bool::from_node);
            let auto_switch = table.optional("auto_switch", cx, bool::from_node);
            let onboard = table.optional("onboard", cx, read_onboard);
            let apps = table.optional("apps", cx, Vec::<String>::from_node);
            let running_apps = table.optional("running_apps", cx, Vec::<String>::from_node);
            let mice = table.optional("mice", cx, |node, cx| {
                read_id_map(node, cx, MouseSettings::from_node)
            });
            let macros = table.optional("macros", cx, read_macros);
            Some(ProfileFile(Profile {
                name: name?,
                parent: parent?,
                standalone: standalone?.unwrap_or(false),
                auto_switch: auto_switch?.unwrap_or(true),
                onboard: onboard?,
                apps: apps?.unwrap_or_default(),
                running_apps: running_apps?.unwrap_or_default(),
                mice: mice?.unwrap_or_default(),
                macros: macros?.unwrap_or_default(),
            }))
        })
    }
}

fn read_onboard(node: &Node, cx: &mut ReadCx) -> Option<u8> {
    let NodeKind::Int(n) = node.kind else {
        cx.wrong_type(node, "a whole number");
        return None;
    };
    let slot = u8::try_from(n).ok().filter(|n| (2..=5).contains(n));
    if slot.is_none() {
        cx.error(&node.span, ONBOARD_RULE);
    }
    slot
}

impl ConfigFile for ProfileFile {
    const VERSION: i64 = VERSION;
}
