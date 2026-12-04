//! Profile ids: what makes one valid.

use std::borrow::Cow;
use std::fmt;

use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Deserialize, Serialize};

const MAX_LEN: usize = 64;

/// Text that isn't a valid id (see [`is_valid_id`]).
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error(
    "{0:?} isn't a valid id: use 1 to 64 of a-z, 0-9, _ and -, and not a reserved Windows name"
)]
pub struct InvalidId(pub String);

macro_rules! text_id {
    ($(#[$meta:meta])* $name:ident, $schema_description:literal) => {
        $(#[$meta])*
        #[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        #[serde(try_from = "String", into = "String")]
        pub struct $name(Cow<'static, str>);

        impl TryFrom<String> for $name {
            type Error = InvalidId;

            fn try_from(s: String) -> Result<Self, InvalidId> {
                $name::new(s)
            }
        }

        impl From<$name> for String {
            fn from(id: $name) -> String {
                id.0.into_owned()
            }
        }

        impl JsonSchema for $name {
            fn schema_name() -> Cow<'static, str> {
                stringify!($name).into()
            }

            fn json_schema(_: &mut SchemaGenerator) -> Schema {
                json_schema!({
                    "description": $schema_description,
                    "type": "string",
                    "pattern": "^[a-z0-9_-]+$",
                    "minLength": 1,
                    "maxLength": MAX_LEN
                })
            }
        }

        impl $name {
            pub fn new(s: impl Into<String>) -> Result<Self, InvalidId> {
                let s = s.into();
                if is_valid_id(&s) && !is_reserved(&s) {
                    Ok($name(Cow::Owned(s)))
                } else {
                    Err(InvalidId(s))
                }
            }

            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }
    };
}

text_id! {
    /// Identifies a profile; it is also the profile's file name.
    ProfileId,
    "Names a profile: 1 to 64 of a-z, 0-9, _ and -, and not a reserved Windows name."
}

impl ProfileId {
    pub fn default_id() -> ProfileId {
        ProfileId(Cow::Borrowed("default"))
    }
}

/// 1 to 64 of `a-z 0-9 _ -`.
pub fn is_valid_id(s: &str) -> bool {
    (1..=MAX_LEN).contains(&s.len())
        && s.bytes()
            .all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'_' | b'-'))
}

/// A Windows device name, which can't be a file name.
fn is_reserved(s: &str) -> bool {
    let numbered = s.strip_prefix("com").or(s.strip_prefix("lpt"));
    matches!(s, "con" | "prn" | "aux" | "nul")
        || numbered.is_some_and(|n| matches!(n.as_bytes(), [b'1'..=b'9']))
}
