//! `settings.toml`: the app's settings.

use tavo_core::config::{
    AppSettings, DaemonSettings, DeviceSwitcher, DpiOnSwitch, GuiSettings, IconStyle, ProfileId,
    Settings,
};

use super::{ConfigFile, read_version, version_entry, version_field};
use crate::{
    Field, FileFields, FileType, Node, Presence, ReadCx, Shape, TableShape, Value, Values,
    file_enum, file_struct, read_choice, read_table,
};

/// The app's settings as they're in `settings.toml`.
#[derive(Clone, Debug, PartialEq)]
pub struct SettingsFile(pub Settings);

const VERSION: i64 = 1;

const GUI_DOC: &str = "How the window looks.";

const LOG_LEVELS: [&str; 6] = ["off", "error", "warn", "info", "debug", "trace"];

/// One of [`LOG_LEVELS`].
struct LogLevel;

impl Values<String> for LogLevel {
    fn shape(&self) -> Shape {
        Shape::Choice(LOG_LEVELS.map(|l| (l, format!("Log `{l}`."))).to_vec())
    }

    fn read(&self, node: &Node, cx: &mut ReadCx) -> Option<String> {
        read_choice(node, cx, LOG_LEVELS.map(|l| (l, l.to_owned())))
    }
}

file_enum!(DpiOnSwitch { JumpToDefault => "jump_to_default", KeepStage => "keep_stage" });
file_enum!(IconStyle { Material => "material", Lucide => "lucide" });
file_enum!(DeviceSwitcher { Automatic => "automatic", Rail => "rail", Dropdown => "dropdown" });

// The ranges are the window's too (`tavo-gui`, `settings_vm.rs`).
file_struct!(DaemonSettings, default = DaemonSettings::default(), {
    switch_delay_ms in 0..=5000,
    never_switch_apps,
    dpi_on_switch,
    battery_warn_percent in 1..=50,
    battery_poll_minutes in 1..=1440,
    quit_ghub_on_start,
    dpi_lights,
    lights_off_on_lock,
    backup_minutes in 1..=1440,
    backup_keep in 1..=200,
    log_level in LogLevel,
});

file_struct!(GuiSettings, default = GuiSettings::default(), {
    device_switcher,
    theme,
    icons,
    notice_on_switch,
});

const AUTO_SWITCH_DOC: &str = "Whether the app switches profiles by itself, by the running \
                               programs. Defaults to true.";
const PINNED_DOC: &str = "The profile to use all the time, whatever programs are running. Left \
                          out, none is pinned.";
const LIGHTING_LOCK_DOC: &str = "The profile whose lighting is kept, whatever profile is active. \
                                 Left out, none is locked.";

impl FileType for SettingsFile {
    fn shape() -> Shape {
        Shape::Named("SettingsFile", || {
            let mut fields = vec![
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
            ];
            fields.extend(DaemonSettings::fields());
            fields.push(Field {
                name: "gui",
                doc: GUI_DOC.to_owned(),
                shape: GuiSettings::shape(),
                presence: Presence::Default(GuiSettings::default().to_value()),
            });
            Shape::Table(TableShape { fields })
        })
    }

    fn to_value(&self) -> Value {
        let settings = &self.0.app;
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
        self.0.daemon.write_fields(&mut entries);
        entries.push(("gui".to_owned(), self.0.gui.to_value()));
        Value::Table(entries)
    }

    fn from_node(node: &Node, cx: &mut ReadCx) -> Option<Self> {
        read_version(node, cx, VERSION)?;
        read_table(node, cx, |table, cx| {
            table.get("version");
            let auto_switch = table.optional("auto_switch", cx, bool::from_node);
            let pinned = table.optional("pinned", cx, ProfileId::from_node);
            let lighting_lock = table.optional("lighting_lock", cx, ProfileId::from_node);
            let daemon = DaemonSettings::read_fields(table, cx);
            let gui = table.optional("gui", cx, GuiSettings::from_node);
            Some(SettingsFile(Settings {
                app: AppSettings {
                    auto_switch: auto_switch?.unwrap_or(true),
                    pinned: pinned?,
                    lighting_lock: lighting_lock?,
                },
                daemon: daemon?,
                gui: gui?.unwrap_or_default(),
            }))
        })
    }
}

impl ConfigFile for SettingsFile {
    const VERSION: i64 = VERSION;
}
