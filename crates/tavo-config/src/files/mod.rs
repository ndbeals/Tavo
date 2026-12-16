//! The profile and settings files. They work on text in memory only; reading and writing real files
//! is the daemon's job.

use crate::patch::patch;
use crate::{
    Diagnostic, Field, FileType, KeyPath, Node, NodeKind, Presence, ReadCx, Seg, Severity, Shape,
    Value, normalize,
};
use tavo_core::PRODUCT_NAME;

mod profile;
#[cfg(test)]
mod profile_tests;
mod settings;
#[cfg(test)]
mod tests;

pub use profile::ProfileFile;
pub use settings::SettingsFile;

/// A file's value, and the warnings it gave.
#[derive(Clone, Debug, PartialEq)]
pub struct Parsed<T> {
    pub value: T,
    pub warnings: Vec<Diagnostic>,
}

/// Why a file couldn't be patched. `Debug` never includes any of the file's text.
#[derive(Clone, Debug, PartialEq)]
pub enum PatchError {
    /// The file has errors, so it's left alone.
    Unreadable(Vec<Diagnostic>),
    /// The file's layout can't be kept. If `toml_edit` can't write it back unchanged, this is the
    /// first line that differs. Otherwise, it's where the part that can't be edited safely is.
    Layout { line: u32 },
    /// Patching didn't give the config that was asked for.
    Mismatch,
}

/// The message of the error from [`ConfigFile::check`] when nothing more specific is known.
const NOT_SAVABLE: &str = "this config can't be saved as it is: reading it back from a file \
                           gives something different";

/// A whole file.
pub trait ConfigFile: FileType + Clone + PartialEq {
    /// The `version` it's written with, and the newest one this program can read.
    const VERSION: i64;

    /// Reads `text` (normalised first). `Err` has every diagnostic, errors and warnings, if
    /// there's any error.
    fn read(text: &str) -> Result<Parsed<Self>, Vec<Diagnostic>> {
        let text = normalize(text);
        let node = Node::parse(&text)?;
        let mut cx = ReadCx::new();
        let value = Self::from_node(&node, &mut cx);
        let mut diagnostics = cx.into_diagnostics(&text);
        let has_error = diagnostics.iter().any(|d| d.severity == Severity::Error);
        match value {
            Some(value) if !has_error => Ok(Parsed {
                value,
                warnings: diagnostics,
            }),
            _ => {
                if !has_error {
                    diagnostics.push(unexpected());
                }
                Err(diagnostics)
            }
        }
    }

    /// Changes `text` (normalised first) to hold `self`, and nothing else in it. `""` makes a new
    /// file. If `text` already holds `self`, this gives it back without any changes.
    ///
    /// The result is always read back, so it's an error if it wouldn't load as `self` (except for
    /// what [`ConfigFile::as_loaded`] leaves out).
    fn patch(&self, text: &str) -> Result<String, PatchError> {
        let text = normalize(text);
        let new = self.as_loaded();
        let (old_value, new_value) = if text.is_empty() {
            (Value::Table(Vec::new()), self.to_value())
        } else {
            let old = Self::read(&text).map_err(PatchError::Unreadable)?.value;
            if old == new {
                return Ok(text.into_owned());
            }
            let file = Node::parse(&text).map_err(|_| PatchError::Mismatch)?;
            self.values_to_patch(&old, &file)?
        };
        let patched = patch(&text, &old_value, &new_value, &Self::shape())?;
        match Self::read(&patched) {
            Ok(read) if read.value == new => Ok(patched),
            _ => Err(PatchError::Mismatch),
        }
    }

    /// What [`ConfigFile::patch`] changes from and to. `old` is what's in `file`. Each list in the
    /// first value must have an item for each one in the file, in the same order.
    fn values_to_patch(&self, old: &Self, file: &Node) -> Result<(Value, Value), PatchError> {
        let _ = file;
        Ok((old.to_value(), self.to_value()))
    }

    /// Whether `self` can be written and read back as it is, with exactly the rules used for
    /// loading. Positions mean nothing here, so only the paths and messages do.
    fn check(&self) -> Result<(), Vec<Diagnostic>> {
        let node = Node::from_value(&self.to_value());
        let mut cx = ReadCx::new();
        let value = Self::from_node(&node, &mut cx);
        let mut diagnostics = cx.into_diagnostics("");
        let has_error = diagnostics.iter().any(|d| d.severity == Severity::Error);
        if value.as_ref() == Some(&self.as_loaded()) && !has_error {
            return Ok(());
        }
        if !has_error {
            diagnostics.push(Diagnostic {
                severity: Severity::Error,
                line: 1,
                column: 1,
                path: KeyPath::default(),
                message: NOT_SAVABLE.to_owned(),
            });
        }
        Err(diagnostics)
    }

    /// What reading this config's file gives back, when that isn't `self` itself. Only what the
    /// loader treats as the same as missing differs: see each file's docs.
    fn as_loaded(&self) -> Self {
        self.clone()
    }
}

fn unexpected() -> Diagnostic {
    Diagnostic {
        severity: Severity::Error,
        line: 1,
        column: 1,
        path: KeyPath::default(),
        message: "the file couldn't be read".to_owned(),
    }
}

/// The `version` field of a whole file's shape.
pub(crate) fn version_field(version: i64) -> Field {
    Field {
        name: "version",
        doc: "The version of this file's format, which only changes when older files need \
              converting. It's always the first line."
            .to_owned(),
        shape: Shape::Int(1..=version),
        presence: Presence::Required,
    }
}

/// Checks `version` of a whole file, before anything else in it. Only this problem is reported
/// if there is one. The file's own number is never repeated.
pub(crate) fn read_version(node: &Node, cx: &mut ReadCx, supported: i64) -> Option<()> {
    let NodeKind::Table(entries) = &node.kind else {
        cx.wrong_type(node, "a table");
        return None;
    };
    let version = entries.iter().find(|(key, _)| key.name == "version");
    let Some((_, version)) = version else {
        let message = format!("missing `version`: add `version = {supported}`");
        cx.within(Seg::Key("version".into()), |cx| {
            cx.error(&node.span, message)
        });
        return None;
    };
    cx.within(Seg::Key("version".into()), |cx| match version.kind {
        NodeKind::Int(found) if found < 1 => {
            cx.error(&version.span, "`version` must be 1 or more");
            None
        }
        NodeKind::Int(found) if found > supported => {
            let message = format!(
                "this file is from a newer version of {PRODUCT_NAME}: this one supports `version` up \
                 to {supported}"
            );
            cx.error(&version.span, message);
            None
        }
        NodeKind::Int(_) => Some(()),
        _ => {
            cx.wrong_type(version, "a whole number");
            None
        }
    })
}

/// A whole file's `version` entry, which `to_value` writes first.
pub(crate) fn version_entry(version: i64) -> (String, Value) {
    ("version".to_owned(), Value::Int(version))
}
