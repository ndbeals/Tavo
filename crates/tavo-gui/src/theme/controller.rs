//! Which theme is active: the built-in or one from the themes folder, which gpui-kit's
//! `ThemeRegistry` watches.

use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::component::{Theme, ThemeConfig, ThemeRegistry, ThemeSet};
use gpui_kit::{Anchor, App, Global, px};

use super::files::{self, BUILTIN, FileError, FileTheme};
use super::palette::Palette;
use super::resolve::resolve;
use crate::assets::{MONO_FONT, UI_FONT};

const BUILTIN_JSON: &str = include_str!("../../assets/themes/tokyo-night.json");

/// The built-in palette: its theme file over a transparent base, so Rust holds no colour.
pub(super) fn builtin() -> Palette {
    let theme = files::parse(BUILTIN_JSON)
        .expect("the built-in theme parses")
        .remove(0);
    resolve(&Palette::transparent(), &theme.colors).0
}

struct Controller {
    selected: String,
    /// The watched themes folder.
    dir: Option<PathBuf>,
    files: Vec<FileTheme>,
    errors: Vec<FileError>,
    /// Our own copy: a registry reload drops everything it didn't read from the folder.
    builtin: Rc<ThemeConfig>,
}

impl Global for Controller {}

/// Applies the built-in theme and follows registry reloads. Call once, after `gpui_kit::init`.
pub fn init(cx: &mut App) {
    let set: ThemeSet = serde_json::from_str(BUILTIN_JSON).expect("the built-in theme parses");
    cx.set_global(Controller {
        selected: BUILTIN.into(),
        dir: None,
        files: Vec::new(),
        errors: Vec::new(),
        builtin: Rc::new(set.themes[0].clone()),
    });
    // Registered after the kit's own observer, which loads the theme config over our colours.
    cx.observe_global::<ThemeRegistry>(|cx| {
        rescan(cx);
        apply(cx);
    })
    .detach();
    apply(cx);
}

/// The theme names: the built-in first, then the folder's by name.
pub fn themes(cx: &App) -> Vec<String> {
    let mut names: Vec<String> = cx
        .global::<Controller>()
        .files
        .iter()
        .map(|t| t.name.clone())
        .collect();
    names.sort();
    names.insert(0, BUILTIN.into());
    names
}

/// Makes `name` the theme; a name that isn't there shows the built-in until it is.
pub fn select(name: &str, cx: &mut App) {
    cx.global_mut::<Controller>().selected = name.into();
    apply(cx);
}

/// Adds the themes in `json` as if the watched folder held them.
#[cfg(test)]
pub fn add_for_test(json: &str, cx: &mut App) {
    let themes = files::parse(json).expect("a theme file");
    let themes = themes.into_iter().map(|t| FileTheme {
        name: t.name,
        mode: t.mode,
        colors: t.colors,
        path: PathBuf::new(),
    });
    cx.global_mut::<Controller>().files.extend(themes);
    apply(cx);
}

/// Loads the themes in `dir`, creating it if needed, and follows changes to them.
#[allow(dead_code)] // fake builds only until the session, Task 24, calls it
pub fn watch(dir: PathBuf, cx: &mut App) {
    cx.global_mut::<Controller>().dir = Some(dir.clone());
    // The reload notifies the registry's observers, ours included.
    if let Err(err) = ThemeRegistry::watch_dir(dir, cx, |_| {}) {
        eprintln!("couldn't watch the themes folder: {err}");
    }
}

fn rescan(cx: &mut App) {
    let controller = cx.global_mut::<Controller>();
    let Some(dir) = &controller.dir else {
        return;
    };
    let (mut themes, errors) = files::scan(dir);
    // A file that can't be read right now (an editor halfway through saving it) keeps the themes
    // it had; a deleted file loses them.
    let mut kept = std::mem::take(&mut controller.files);
    kept.retain(|old| {
        errors.iter().any(|e| e.path == old.path)
            && !themes
                .iter()
                .any(|t| t.path == old.path || t.name == old.name)
    });
    themes.append(&mut kept);
    controller.files = themes;
    controller.errors = errors;
}

fn apply(cx: &mut App) {
    let controller = cx.global::<Controller>();
    let name = controller.selected.as_str();
    let (palette, config) = match controller.files.iter().find(|t| t.name == name) {
        Some(theme) => {
            // shortcut: skipped keys and theme files that fail aren't shown anywhere (the
            // problems popover lists the daemon's config only); show them once the spec says where.
            let (mut palette, _problems) = resolve(&builtin(), &theme.colors);
            palette.mode = theme.mode;
            // The kit's config fills the slots the palette doesn't have. A file that is broken
            // right now isn't in the registry, so the config in use is kept. The kit can also
            // reject a file we can read; then its default for that mode stands in.
            let registry = ThemeRegistry::global(cx);
            let current = Theme::global(cx);
            let config = registry
                .themes()
                .get(name)
                .or_else(|| {
                    [&current.dark_theme, &current.light_theme]
                        .into_iter()
                        .find(|c| c.name == name)
                })
                .filter(|c| c.mode == theme.mode)
                .unwrap_or_else(|| match theme.mode.is_dark() {
                    true => &controller.builtin,
                    false => registry.default_light_theme(),
                })
                .clone();
            (palette, config)
        }
        None => (builtin(), controller.builtin.clone()),
    };
    Theme::update(cx, |theme| theme.apply_config(&config));
    // A second update: switching mode can make the first one load the config again at its end.
    Theme::update(cx, |theme| {
        palette.write_to(&mut theme.colors);
        // The wrappers are sized for these, whatever a theme file says. At 14 the kit's controls
        // are 28 high.
        theme.font_size = px(14.);
        theme.font_family = UI_FONT.into();
        theme.mono_font_family = MONO_FONT.into();
        // Notices: bottom right, the kit's margins of 16.
        theme.notification.placement = Anchor::BottomRight;
        theme.notification.width = px(380.);
    });
    cx.set_global(palette);
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use gpui_kit::TestAppContext;
    use gpui_kit::component::{Theme, ThemeRegistry};

    use super::*;
    use crate::theme::ActivePalette as _;

    /// A themes folder whose one file holds "Mine" (light, with an accent only our key sets)
    /// and "Other".
    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("tavo-themes-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("mine.json"),
            r##"{"themes":[
                {"name":"Mine","mode":"light","font.size":16,"font.family":"Arial",
                 "mono_font.family":"Consolas","colors":{"tavo.accent":"#000002"}},
                {"name":"Other","mode":"dark"}
            ]}"##,
        )
        .unwrap();
        dir
    }

    /// What a change in the watched folder does: the registry is touched, its observers run.
    fn reload(cx: &mut TestAppContext) {
        cx.update(|cx| {
            ThemeRegistry::global_mut(cx);
        });
    }

    fn start(dir: &Path, cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            init(cx);
            cx.global_mut::<Controller>().dir = Some(dir.into());
        });
        reload(cx);
    }

    /// The active palette, after checking the kit's slots carry it.
    fn active(cx: &mut TestAppContext) -> Palette {
        cx.update(|cx| {
            let palette = cx.palette().clone();
            let kit = Theme::global(cx);
            assert_eq!(kit.mode, palette.mode);
            assert_eq!(kit.background, palette.background);
            assert_eq!(kit.primary, palette.accent);
            assert_eq!(kit.button_primary_hover, palette.accent_hover);
            assert_eq!(kit.tokens.primary.color, palette.accent);
            assert_eq!(kit.tokens.slider_thumb.color, palette.accent);
            palette
        })
    }

    #[gpui_kit::test]
    fn select_switches_and_the_kit_follows(cx: &mut TestAppContext) {
        let dir = folder("select");
        start(&dir, cx);
        assert_eq!(cx.update(|cx| themes(cx)), [BUILTIN, "Mine", "Other"]);
        assert_eq!(active(cx), builtin());

        cx.update(|cx| select("Mine", cx));
        let mine = active(cx);
        assert_ne!(mine.accent, builtin().accent);
        assert_eq!(mine.background, builtin().background);
        // A reload makes the kit apply its own colours again; ours must come back.
        reload(cx);
        assert_eq!(active(cx), mine);

        // Back to dark: the kit already holds this config, the case that reapplies it twice.
        cx.update(|cx| select(BUILTIN, cx));
        assert_eq!(active(cx), builtin());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[gpui_kit::test]
    fn select_applies_the_files_own_kit_config(cx: &mut TestAppContext) {
        let dir = folder("config");
        // `link` is a kit slot the palette doesn't write, so only the file's config can set it.
        let json = r##"{"themes":[{"name":"Mine","mode":"dark","colors":{"link":"#010203"}}]}"##;
        std::fs::write(dir.join("mine.json"), json).unwrap();
        start(&dir, cx);
        // What the registry's own load of the folder does in the app.
        cx.update(|cx| {
            ThemeRegistry::global_mut(cx)
                .load_themes_from_str(json)
                .unwrap();
            select("Mine", cx);
        });
        active(cx);
        let link = gpui_kit::component::try_parse_color("#010203").unwrap();
        cx.update(|cx| assert_eq!(Theme::global(cx).link, link));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[gpui_kit::test]
    fn broken_file_keeps_previous_colours(cx: &mut TestAppContext) {
        let dir = folder("broken");
        start(&dir, cx);
        cx.update(|cx| select("Mine", cx));
        let mine = active(cx);

        std::fs::write(dir.join("mine.json"), r#"{"themes":[{"name":"Mi"#).unwrap();
        // Twice: the second scan has only the kept theme to go on.
        for _ in 0..2 {
            reload(cx);
            assert_eq!(active(cx), mine);
            cx.update(|cx| {
                assert_eq!(cx.global::<Controller>().errors.len(), 1);
                assert_eq!(themes(cx), [BUILTIN, "Mine", "Other"]);
            });
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[gpui_kit::test]
    fn our_fonts_survive_init_and_select(cx: &mut TestAppContext) {
        let ours = |cx: &mut TestAppContext| {
            cx.update(|cx| {
                let theme = Theme::global(cx);
                assert_eq!(theme.font_size, px(14.));
                assert_eq!(theme.font_family.as_ref(), UI_FONT);
                assert_eq!(theme.mono_font_family.as_ref(), MONO_FONT);
            })
        };
        let dir = folder("fonts");
        start(&dir, cx);
        ours(cx);
        // "Mine" asks for another size and other families; the wrappers are sized for ours.
        cx.update(|cx| select("Mine", cx));
        ours(cx);
        reload(cx);
        ours(cx);
        cx.update(|cx| select(BUILTIN, cx));
        ours(cx);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[gpui_kit::test]
    fn deleted_active_theme_falls_back_to_builtin(cx: &mut TestAppContext) {
        let dir = folder("deleted");
        start(&dir, cx);
        cx.update(|cx| select("Mine", cx));
        assert_ne!(active(cx), builtin());

        std::fs::remove_file(dir.join("mine.json")).unwrap();
        reload(cx);
        assert_eq!(active(cx), builtin());
        cx.update(|cx| assert_eq!(themes(cx), [BUILTIN]));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
