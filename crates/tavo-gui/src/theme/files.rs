//! Reads gpui-kit theme files: `*.json` directly in the themes folder. The kit's registry loads
//! the same files but drops our `tavo.` keys.

use std::path::{Path, PathBuf};

use gpui_kit::component::ThemeMode;
use serde::Deserialize;
use serde_json::{Map, Value};

/// The built-in theme's name.
pub const BUILTIN: &str = "Tokyo Night";

/// One theme read from a file.
#[derive(Clone, Debug)]
pub struct FileTheme {
    pub name: String,
    pub mode: ThemeMode,
    pub colors: Map<String, Value>,
    pub path: PathBuf,
}

/// A file (or a theme in it) that could not be used.
#[derive(Clone, Debug)]
#[allow(dead_code)] // nothing shows these yet; see the shortcut in controller.rs
pub struct FileError {
    pub path: PathBuf,
    pub line: Option<usize>,
    pub message: String,
}

#[derive(Deserialize)]
struct RawSet {
    themes: Vec<RawTheme>,
}

#[derive(Deserialize)]
pub(super) struct RawTheme {
    pub name: String,
    pub mode: ThemeMode,
    #[serde(default)]
    pub colors: Map<String, Value>,
}

pub(super) fn parse(text: &str) -> serde_json::Result<Vec<RawTheme>> {
    serde_json::from_str::<RawSet>(text).map(|set| set.themes)
}

/// Reads every theme file in `dir`; a missing folder gives two empty lists.
pub fn scan(dir: &Path) -> (Vec<FileTheme>, Vec<FileError>) {
    let mut themes: Vec<FileTheme> = Vec::new();
    let mut errors = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return (themes, errors);
    };
    let mut paths: Vec<PathBuf> = entries
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.is_file() && p.extension().is_some_and(|e| e == "json"))
        .collect();
    paths.sort();
    for path in paths {
        let parsed = std::fs::read_to_string(&path)
            .map_err(|e| (None, e.to_string()))
            .and_then(|text| parse(&text).map_err(|e| (Some(e.line()), e.to_string())));
        let set = match parsed {
            Ok(set) => set,
            Err((line, message)) => {
                errors.push(FileError {
                    path,
                    line,
                    message,
                });
                continue;
            }
        };
        for theme in set {
            let name = theme.name;
            // Ours, and the two the kit's registry keeps for itself.
            let taken = if [BUILTIN, "Default Dark", "Default Light"].contains(&name.as_str()) {
                Some(format!("theme \"{name}\" uses a built-in name; rename it"))
            } else {
                themes.iter().find(|t| t.name == name).map(|first| {
                    let first = first.path.display();
                    format!("theme \"{name}\" is already defined in {first}")
                })
            };
            match taken {
                Some(message) => errors.push(FileError {
                    path: path.clone(),
                    line: None,
                    message,
                }),
                None => themes.push(FileTheme {
                    name,
                    mode: theme.mode,
                    colors: theme.colors,
                    path: path.clone(),
                }),
            }
        }
    }
    (themes, errors)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scan_rejects_built_in_and_duplicate_names() {
        let dir = std::env::temp_dir().join(format!("tavo-scan-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let one = |name: &str| format!(r#"{{"themes":[{{"name":"{name}","mode":"light"}}]}}"#);
        for (file, name) in [
            ("a", "Mine"),
            ("b", "Mine"),
            ("c", "Tokyo Night"),
            ("d", "Default Dark"),
        ] {
            std::fs::write(dir.join(format!("{file}.json")), one(name)).unwrap();
        }
        std::fs::write(dir.join("e.json"), "{\n oops").unwrap();
        std::fs::write(dir.join("f.txt"), "not a theme").unwrap();
        let (themes, errors) = scan(&dir);
        std::fs::remove_dir_all(&dir).unwrap();

        assert_eq!(themes.len(), 1);
        assert!(themes[0].path.ends_with("a.json") && themes[0].mode == ThemeMode::Light);
        let bad: Vec<_> = errors
            .iter()
            .map(|e| e.path.file_name().unwrap().to_str().unwrap())
            .collect();
        assert_eq!(bad, ["b.json", "c.json", "d.json", "e.json"]);
        assert!(errors[0].message.contains("a.json"));
        assert_eq!(errors[3].line, Some(2));
        assert!(scan(&dir).0.is_empty() && scan(&dir).1.is_empty());
    }
}
