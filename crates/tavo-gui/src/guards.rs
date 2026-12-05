//! Source rules the compiler can't check.

use std::fs;
use std::path::Path;

/// Every `.rs` file under `src/` but this one, as (path with `/`, text).
fn sources() -> Vec<(String, String)> {
    fn walk(dir: &Path, root: &Path, out: &mut Vec<(String, String)>) {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(&path, root, out);
            } else if path.extension().is_some_and(|e| e == "rs") {
                let name = path.strip_prefix(root).unwrap().to_string_lossy();
                out.push((name.replace('\\', "/"), fs::read_to_string(&path).unwrap()));
            }
        }
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut out = Vec::new();
    walk(&root, &root, &mut out);
    out.retain(|(name, _)| name != "guards.rs");
    assert!(out.iter().any(|(name, _)| name == "main.rs"));
    out
}

/// `src` without comments and, if `skip_tests`, without top-level `#[cfg(test)]` items.
fn code(src: &str, skip_tests: bool) -> String {
    let mut out = String::new();
    let mut skipping = false;
    for line in src.lines() {
        if skipping {
            // rustfmt: a top-level item ends at a `}` or a `;` that isn't indented.
            skipping = !(line == "}" || (!line.starts_with(' ') && line.ends_with(';')));
        } else if skip_tests && line == "#[cfg(test)]" {
            skipping = true;
        } else if !line.trim_start().starts_with("//") {
            out.push_str(line.split(" // ").next().unwrap_or(line));
            out.push('\n');
        }
    }
    out
}

/// A colour built from numbers, or a `"#rrggbb"` / `"#rrggbbaa"` string.
fn has_colour_literal(code: &str) -> bool {
    ["rgb(0x", "rgba(0x", "hsla("]
        .iter()
        .any(|call| code.contains(call))
        || code.split("\"#").skip(1).any(|rest| {
            let digits = rest.bytes().take_while(u8::is_ascii_hexdigit).count();
            matches!(digits, 6 | 8) && rest[digits..].starts_with('"')
        })
}

#[test]
fn no_colour_literals_outside_theme() {
    for bad in [
        "rgb(0x1a1b26)",
        "rgba(0x1a1b2680)",
        "hsla(0., 0., 0., 1.)",
        r##"let c = "#1a1b26";"##,
        r##"let c = "#1a1b2680";"##,
    ] {
        assert!(has_colour_literal(&code(bad, true)), "{bad}");
    }
    let fine = "/// \"#1a1b26\"\nx(); // hsla(\n#[cfg(test)]\nmod tests {\n    fn a() { hsla(); }\n}\n#[cfg(test)]\nmod guards;\n";
    assert!(!has_colour_literal(&code(fine, true)));
    assert!(has_colour_literal(&code(
        "#[cfg(test)]\nmod guards;\nhsla()",
        true
    )));

    let bad: Vec<_> = sources()
        .into_iter()
        .filter(|(_, src)| has_colour_literal(&code(src, true)))
        .map(|(name, _)| name)
        .collect();
    assert!(bad.is_empty(), "colour literals in {bad:?}");
}

#[test]
fn pages_never_use_kit_components() {
    let allowed = |name: &str| {
        name.starts_with("widgets/")
            || name.starts_with("theme/")
            || matches!(name, "main.rs" | "assets.rs")
            // Temporary: the kit smoke page exists to try the kit itself; it goes away once the
            // user has checked it.
            || name == "smoke.rs"
    };
    let bad: Vec<_> = sources()
        .into_iter()
        .filter(|(name, src)| !allowed(name) && code(src, false).contains("component::"))
        .map(|(name, _)| name)
        .collect();
    assert!(
        bad.is_empty(),
        "use crate::widgets, not kit components: {bad:?}"
    );
}
