//! The changes a client can ask the daemon to make to profiles and settings.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::ProfileId;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Edit {
    /// `None` unpins.
    Pin {
        profile: Option<ProfileId>,
    },
    LinkApp {
        profile: ProfileId,
        app: String,
    },
    UnlinkApp {
        profile: ProfileId,
        app: String,
    },
    CreateProfile {
        id: ProfileId,
        name: Option<String>,
        parent: Option<ProfileId>,
    },
}
