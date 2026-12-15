//! Generated OpenRPC document and JSON Schema bundle for the IPC API.

use crate::types::{Backup, Game, RunningApp};
use crate::types::{
    ConfigStatus, DaemonInfo, DevicesReply, ErrorCode, Event, OnboardReply, PROTOCOL_VERSION,
    ProfileReply, ProfilesReply, SaveReply, SubscriptionId, Topic,
};
use schemars::generate::SchemaSettings;
use schemars::{Schema, SchemaGenerator};
use serde_json::{Value, json};
use tavo_core::config::{ActiveProfile, Edit, ProfileId};
use tavo_core::{Battery, DeviceId, Lighting, Mode};

type SchemaFn = fn(&mut SchemaGenerator) -> Schema;

struct ParamDoc {
    name: &'static str,
    required: bool,
    schema: SchemaFn,
}

/// A subscription's notifications: their schema and the errors that can end them.
struct NotificationDoc {
    /// The notification's method name.
    method: &'static str,
    schema: SchemaFn,
    errors: &'static [ErrorCode],
}

struct MethodDoc {
    name: &'static str,
    summary: &'static str,
    params: Vec<ParamDoc>,
    /// OpenRPC `paramStructure`; `None` leaves the default ("either": by name or by position).
    param_structure: Option<&'static str>,
    result: Option<SchemaFn>,
    notification: Option<NotificationDoc>,
}

fn param(name: &'static str, schema: SchemaFn) -> ParamDoc {
    ParamDoc {
        name,
        required: true,
        schema,
    }
}

/// An ordinary request/reply method.
fn edit_method(
    name: &'static str,
    summary: &'static str,
    params: Vec<ParamDoc>,
    result: SchemaFn,
) -> MethodDoc {
    MethodDoc {
        name,
        summary,
        params,
        param_structure: None,
        result: Some(result),
        notification: None,
    }
}

/// The single declaration of the API surface that feeds the OpenRPC document.
fn methods() -> Vec<MethodDoc> {
    vec![
        MethodDoc {
            name: "daemon.info",
            summary: "Daemon version, protocol version, pid and uptime.",
            params: vec![],
            param_structure: None,
            result: Some(|g| g.subschema_for::<DaemonInfo>()),
            notification: None,
        },
        edit_method(
            "daemon.shutdown",
            "Acknowledges, then shuts the daemon down gracefully.",
            vec![],
            |_| Schema::try_from(json!({"type": "null"})).expect("object schema"),
        ),
        edit_method(
            "devices.list",
            "Devices known right now, and whether G HUB is running.",
            vec![],
            |g| g.subschema_for::<DevicesReply>(),
        ),
        edit_method(
            "device.dpi",
            "Current DPI.",
            vec![param("id", |g| g.subschema_for::<DeviceId>())],
            |g| g.subschema_for::<u16>(),
        ),
        edit_method(
            "device.set_dpi",
            "Sets the DPI; replies with the DPI now in effect.",
            vec![
                param("id", |g| g.subschema_for::<DeviceId>()),
                param("dpi", |g| g.subschema_for::<u16>()),
            ],
            |g| g.subschema_for::<u16>(),
        ),
        edit_method(
            "device.report_rate",
            "Current report rate in Hz.",
            vec![param("id", |g| g.subschema_for::<DeviceId>())],
            |g| g.subschema_for::<u16>(),
        ),
        edit_method(
            "device.set_report_rate",
            "Sets the report rate in Hz (switches to host mode first when needed); replies with the rate now in effect.",
            vec![
                param("id", |g| g.subschema_for::<DeviceId>()),
                param("hz", |g| g.subschema_for::<u16>()),
            ],
            |g| g.subschema_for::<u16>(),
        ),
        edit_method(
            "device.mode",
            "Whether the device runs its onboard profile or is driven by the host.",
            vec![param("id", |g| g.subschema_for::<DeviceId>())],
            |g| g.subschema_for::<Mode>(),
        ),
        edit_method(
            "device.set_mode",
            "Switches between onboard and host mode.",
            vec![
                param("id", |g| g.subschema_for::<DeviceId>()),
                param("mode", |g| g.subschema_for::<Mode>()),
            ],
            |_| Schema::try_from(json!({"type": "null"})).expect("object schema"),
        ),
        edit_method(
            "device.set_lighting",
            "Sets one lighting zone.",
            vec![
                param("id", |g| g.subschema_for::<DeviceId>()),
                param("zone", |g| g.subschema_for::<u8>()),
                param("lighting", |g| g.subschema_for::<Lighting>()),
            ],
            |_| Schema::try_from(json!({"type": "null"})).expect("object schema"),
        ),
        edit_method(
            "device.battery",
            "Battery state.",
            vec![param("id", |g| g.subschema_for::<DeviceId>())],
            |g| g.subschema_for::<Battery>(),
        ),
        edit_method(
            "device.onboard_profile",
            "The onboard profile directory and one profile (the enabled one when no sector is given).",
            vec![
                param("id", |g| g.subschema_for::<DeviceId>()),
                param("sector", |g| g.subschema_for::<Option<u16>>()),
            ],
            |g| g.subschema_for::<OnboardReply>(),
        ),
        edit_method(
            "device.button_test",
            "The button tester: while on, only left click reaches apps, no binding or macro runs and button events keep coming. Also off once the caller's connection closes, the mouse's link drops or the daemon stops. Refused while an on-board profile is active.",
            vec![
                param("id", |g| g.subschema_for::<DeviceId>()),
                param("enabled", |g| g.subschema_for::<bool>()),
            ],
            |_| Schema::try_from(json!({"type": "null"})).expect("object schema"),
        ),
        edit_method(
            "device.spy",
            "Kept for older clients: button reporting is always on while the daemon has the mouse, so this accepts either value and changes nothing.",
            vec![
                param("id", |g| g.subschema_for::<DeviceId>()),
                param("enabled", |g| g.subschema_for::<bool>()),
            ],
            |_| Schema::try_from(json!({"type": "null"})).expect("object schema"),
        ),
        edit_method(
            "debug.macro_write",
            "Writes raw macro bytes to a flash sector. Writes flash.",
            vec![
                param("id", |g| g.subschema_for::<DeviceId>()),
                param("sector", |g| g.subschema_for::<u16>()),
                param("body", |g| g.subschema_for::<Vec<u8>>()),
            ],
            |_| Schema::try_from(json!({"type": "null"})).expect("object schema"),
        ),
        edit_method(
            "debug.bind",
            "Rebinds one button with raw binding bytes. Writes flash; replies with the backup file path.",
            vec![
                param("id", |g| g.subschema_for::<DeviceId>()),
                param("button", |g| g.subschema_for::<u8>()),
                param("binding", |g| g.subschema_for::<[u8; 4]>()),
            ],
            |g| g.subschema_for::<String>(),
        ),
        edit_method(
            "profiles.list",
            "Every profile, the active one and the app-wide settings.",
            vec![],
            |g| g.subschema_for::<ProfilesReply>(),
        ),
        edit_method(
            "profile.get",
            "A profile's settings merged over its parents, each with the profile it came from, how each button runs, and its on-board slot and state. Refused for an unknown id.",
            vec![param("id", |g| g.subschema_for::<ProfileId>())],
            |g| g.subschema_for::<ProfileReply>(),
        ),
        edit_method(
            "profile.save",
            "Saves `default` (slot 1) or a profile with an on-board slot to the mouse's on-board memory. Writes flash; replies with the sectors written, their backups and the warnings. Refused for a host-mode profile, with no mouse that has on-board profiles, or when the profile has an error. A failure once writing started names the backups.",
            vec![param("id", |g| g.subschema_for::<ProfileId>())],
            |g| g.subschema_for::<SaveReply>(),
        ),
        edit_method(
            "profile.use",
            "Makes a profile active until focus moves to an app linked to another profile. Refused for an unknown id.",
            vec![param("id", |g| g.subschema_for::<ProfileId>())],
            |g| g.subschema_for::<ActiveProfile>(),
        ),
        edit_method(
            "config.edit",
            "Changes the config files; one undo step. Refused when the change doesn't make sense or a file it touches has an error.",
            vec![param("edit", |g| g.subschema_for::<Edit>())],
            |_| Schema::try_from(json!({"type": "null"})).expect("object schema"),
        ),
        edit_method(
            "config.undo",
            "Undoes the newest step; replies with its description, or null when there's nothing to undo.",
            vec![],
            |g| g.subschema_for::<Option<String>>(),
        ),
        edit_method(
            "config.redo",
            "Redoes the newest undone step; replies with its description, or null when there's nothing to redo.",
            vec![],
            |g| g.subschema_for::<Option<String>>(),
        ),
        edit_method(
            "config.problems",
            "Everything wrong with the config files and the profiles in them, by file and position.",
            vec![],
            |g| g.subschema_for::<ConfigStatus>(),
        ),
        edit_method(
            "config.backups",
            "The config backups, newest first.",
            vec![],
            |g| g.subschema_for::<Vec<Backup>>(),
        ),
        edit_method(
            "config.restore",
            "Puts a backup in place of its file, as one undo step; replies with the step's description, or null when the file already held it. Refused for an unknown name.",
            vec![param("name", |g| g.subschema_for::<String>())],
            |g| g.subschema_for::<Option<String>>(),
        ),
        edit_method(
            "device.reset_battery_history",
            "Forgets the battery readings a device's discharge curve is learned from.",
            vec![param("id", |g| g.subschema_for::<DeviceId>())],
            |_| Schema::try_from(json!({"type": "null"})).expect("object schema"),
        ),
        edit_method(
            "daemon.diagnostics",
            "A report for a bug report: no paths and none of the user's names.",
            vec![],
            |g| g.subschema_for::<String>(),
        ),
        edit_method(
            "apps.running",
            "The apps with a window now, for linking one to a profile; tavo's own are left out.",
            vec![],
            |g| g.subschema_for::<Vec<RunningApp>>(),
        ),
        edit_method(
            "games.scan",
            "The games Steam, Epic, GOG and Xbox have installed, each with the profile that already links it. A store that isn't there or can't be read is left out.",
            vec![],
            |g| g.subschema_for::<Vec<Game>>(),
        ),
        edit_method(
            "ghub.quit",
            "Ends the processes in G HUB's install folder, but not its updater. Refused on any instance but the default one, and when a process doesn't exit within 5 s (the message names it).",
            vec![],
            |_| Schema::try_from(json!({"type": "null"})).expect("object schema"),
        ),
        MethodDoc {
            name: "rpc.discover",
            summary: "This API's OpenRPC document.",
            params: vec![],
            param_structure: None,
            result: Some(|g| g.subschema_for::<Value>()),
            notification: None,
        },
        MethodDoc {
            name: "subscribe",
            summary: "Current state for the topics, then live events. The first notifications are the current \
                      state (for `devices`, one `device_added` per known device); each is delivered as an `event` \
                      notification and the result is the subscription id.",
            params: vec![ParamDoc {
                name: "topics",
                required: true,
                schema: |g| g.subschema_for::<Vec<Topic>>(),
            }],
            param_structure: None,
            result: Some(|g| g.subschema_for::<SubscriptionId>()),
            notification: Some(NotificationDoc {
                method: "event",
                schema: |g| g.subschema_for::<Event>(),
                errors: &[ErrorCode::ShuttingDown, ErrorCode::Lagged],
            }),
        },
        MethodDoc {
            name: "unsubscribe",
            summary: "Cancels a subscription made with `subscribe`. Takes the id positionally \
                      (`\"params\":[id]`); the result is false when no such subscription is open.",
            params: vec![ParamDoc {
                name: "subscription",
                required: true,
                schema: |g| g.subschema_for::<SubscriptionId>(),
            }],
            param_structure: Some("by-position"),
            result: Some(|g| g.subschema_for::<bool>()),
            notification: None,
        },
    ]
}

/// Names of every documented method.
pub fn method_names() -> Vec<&'static str> {
    methods().iter().map(|m| m.name).collect()
}

/// The OpenRPC 1.4.1 document for the API (served by `rpc.discover`).
pub fn openrpc_document() -> Value {
    let mut generator = SchemaSettings::draft07()
        .with(|s| s.definitions_path = "/components/schemas".into())
        .into_generator();
    let methods: Vec<Value> = methods()
        .into_iter()
        .map(|m| {
            let params: Vec<Value> = m
                .params
                .iter()
                .map(|p| json!({"name": p.name, "required": p.required, "schema": (p.schema)(&mut generator).to_value()}))
                .collect();
            let mut method = json!({"name": m.name, "summary": m.summary, "params": params});
            if let Some(structure) = m.param_structure {
                method["paramStructure"] = json!(structure);
            }
            if let Some(result) = m.result {
                method["result"] = json!({"name": "result", "schema": result(&mut generator).to_value()});
            }
            if let Some(notification) = m.notification {
                method["x-tavo-notification"] = json!({
                    "method": notification.method,
                    "schema": (notification.schema)(&mut generator).to_value(),
                    "errors": error_refs(notification.errors),
                });
            }
            method
        })
        .collect();
    let schemas = generator.take_definitions(true);
    let errors: serde_json::Map<String, Value> = ErrorCode::ALL
        .iter()
        .map(|e| {
            let error = json!({"code": e.code(), "message": e.description()});
            (e.name().to_owned(), error)
        })
        .collect();
    json!({
        "openrpc": "1.4.1",
        "info": {"title": "G HUB replacement daemon", "version": PROTOCOL_VERSION},
        "methods": methods,
        "components": {"schemas": schemas, "errors": errors},
    })
}

/// OpenRPC reference objects pointing at `components.errors`.
fn error_refs(codes: &[ErrorCode]) -> Vec<Value> {
    codes
        .iter()
        .map(|e| json!({"$ref": format!("#/components/errors/{}", e.name())}))
        .collect()
}

/// A draft-07 JSON Schema bundle of every wire type.
pub fn json_schema_bundle() -> Value {
    let mut generator = SchemaSettings::draft07().into_generator();
    for m in methods() {
        for p in &m.params {
            (p.schema)(&mut generator);
        }
        if let Some(result) = m.result {
            result(&mut generator);
        }
        if let Some(notification) = m.notification {
            (notification.schema)(&mut generator);
        }
    }
    json!({
        "$schema": "http://json-schema.org/draft-07/schema#",
        "title": "tavo IPC types",
        "definitions": generator.take_definitions(true),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::TavoApiServer;
    use crate::test_util::StubServer;
    use std::path::Path;

    const SCHEMA_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../schema");

    #[test]
    fn schema_files_are_current() {
        // TAVO_UPDATE_SCHEMA=1 rewrites the files instead of comparing (used by `mise run schema`).
        for (file, value) in [
            ("tavo.openrpc.json", openrpc_document()),
            ("tavo.schema.json", json_schema_bundle()),
        ] {
            let path = Path::new(SCHEMA_DIR).join(file);
            let fresh = serde_json::to_string_pretty(&value).unwrap() + "\n";
            if std::env::var_os("TAVO_UPDATE_SCHEMA").is_some() {
                std::fs::write(&path, &fresh).unwrap();
            } else {
                let committed = std::fs::read_to_string(&path)
                    .unwrap_or_default()
                    .replace("\r\n", "\n");
                assert_eq!(committed, fresh, "{file} is stale: run `mise run schema`");
            }
        }
    }

    #[test]
    fn openrpc_shape() {
        let doc = openrpc_document();
        assert_eq!(doc["openrpc"], "1.4.1");
        assert_eq!(doc["info"]["version"], PROTOCOL_VERSION);
        let sub = doc["methods"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["name"] == "subscribe")
            .unwrap();
        assert_eq!(sub["x-tavo-notification"]["method"], "event");
        assert!(doc["components"]["schemas"]["Event"].is_object());
        assert!(
            !serde_json::to_string(&doc)
                .unwrap()
                .contains("#/definitions/")
        );
    }

    #[test]
    fn method_names_listed() {
        for name in ["devices.list", "device.set_lighting", "debug.bind"] {
            assert!(method_names().contains(&name), "{name}");
        }
    }

    #[test]
    fn topics_are_documented() {
        let doc = openrpc_document();
        let topics = doc["components"]["schemas"]["Topic"].to_string();
        for t in ["devices", "battery", "buttons"] {
            assert!(topics.contains(t), "{topics}");
        }
        for schema in ["DevicesReply", "OnboardReply", "Event"] {
            assert!(doc["components"]["schemas"][schema].is_object(), "{schema}");
        }
    }

    #[test]
    fn method_table_matches_server() {
        // A do-nothing server impl (test-only) registers exactly the trait's methods.
        let module = StubServer::default().into_rpc();
        let mut served: Vec<_> = module.method_names().collect();
        let mut documented = method_names();
        served.sort();
        documented.sort();
        assert_eq!(served, documented);
    }

    fn method<'a>(doc: &'a Value, name: &str) -> &'a Value {
        doc["methods"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["name"] == name)
            .unwrap()
    }

    #[test]
    fn subscription_id_is_documented_as_a_js_safe_integer() {
        let doc = openrpc_document();
        let id_ref = json!({"$ref": "#/components/schemas/SubscriptionId"});
        assert_eq!(method(&doc, "subscribe")["result"]["schema"], id_ref);
        let unsubscribe = method(&doc, "unsubscribe");
        assert_eq!(unsubscribe["params"][0]["schema"], id_ref);
        // jsonrpsee's unsubscribe handler reads only a positional `[id]`.
        assert_eq!(unsubscribe["paramStructure"], "by-position");
        let id = &doc["components"]["schemas"]["SubscriptionId"];
        assert_eq!(id["type"], "integer", "{id}");
        assert_eq!(id["minimum"], 0, "{id}");
        assert_eq!(id["maximum"], SubscriptionId::MAX, "{id}");
        assert_eq!(SubscriptionId::MAX, 9_007_199_254_740_991);
        assert!(json_schema_bundle()["definitions"]["SubscriptionId"].is_object());
    }

    #[test]
    fn every_error_code_is_documented() {
        let doc = openrpc_document();
        for code in ErrorCode::ALL {
            let error = &doc["components"]["errors"][code.name()];
            assert_eq!(error["code"], code.code(), "{}", code.name());
            assert!(error["message"].is_string());
        }
        let refs = &method(&doc, "subscribe")["x-tavo-notification"]["errors"];
        assert_eq!(
            refs,
            &json!([
                {"$ref": "#/components/errors/ShuttingDown"},
                {"$ref": "#/components/errors/Lagged"},
            ])
        );
        // The README's prose must keep up too.
        let readme = std::fs::read_to_string(Path::new(SCHEMA_DIR).join("README.md")).unwrap();
        for code in ErrorCode::ALL {
            assert!(
                readme.contains(&format!("`{}`", code.code())),
                "README.md does not mention {}",
                code.code()
            );
        }
        assert!(
            !readme.contains(r#""subscription":"<id>""#),
            "README.md shows a string subscription id"
        );
    }

    /// What a third-party client sees on the pipe: the subscribe result and every notification's
    /// `params.subscription` are the same integer within the documented range, and passing it
    /// back positionally (as documented) unsubscribes.
    #[tokio::test]
    async fn subscription_ids_on_the_wire_match_the_schema() {
        use crate::test_util::{LineClient, serve_for_test};
        use jsonrpsee::RpcModule;

        let mut module = RpcModule::new(());
        module.merge(StubServer::default().into_rpc()).unwrap();
        let (instance, _shutdown) = serve_for_test(module);
        let mut client = LineClient::connect(&instance).await;

        let sub = client
            .request(
                r#"{"jsonrpc":"2.0","id":1,"method":"subscribe","params":{"topics":["devices"]}}"#,
            )
            .await;
        let id = sub["result"].clone();
        let n = id
            .as_u64()
            .unwrap_or_else(|| panic!("subscription id is not an integer: {sub}"));
        assert!(n <= SubscriptionId::MAX, "{n}");
        assert_eq!(
            serde_json::from_value::<SubscriptionId>(id.clone()).unwrap(),
            SubscriptionId(n)
        );
        let note = client.recv_json().await;
        assert_eq!(note["method"], "event");
        assert_eq!(note["params"]["subscription"], id);

        let unsub = json!({"jsonrpc":"2.0","id":2,"method":"unsubscribe","params":[id]});
        client.send(&unsub.to_string()).await;
        let resp = loop {
            let line = client.recv_json().await;
            if line.get("id").is_some() {
                break line;
            }
        };
        assert_eq!(resp, json!({"jsonrpc":"2.0","id":2,"result":true}));
    }
}
