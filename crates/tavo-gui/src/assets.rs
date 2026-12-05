//! Asset source: our embedded `assets/` folder first, then the Lucide icons we picked, then
//! gpui-kit's default icons. Also registers the fonts.

use gpui_kit::assets::icon_assets;
use gpui_kit::component::Theme;
use gpui_kit::{App, AssetSource, SharedString};
use rust_embed::RustEmbed;
use std::borrow::Cow;

/// The UI font (DESIGN.md: Inter stands in for the system UI font).
pub const UI_FONT: &str = "Inter";
/// The font for every value the mouse stores.
pub const MONO_FONT: &str = "JetBrains Mono";

#[derive(RustEmbed)]
#[folder = "assets"]
struct Embedded;

// Lucide icons the kit's default set lacks. The code names Lucide icons; the Material files
// are swapped in by the icon resolver.
icon_assets!(
    Picked,
    [
        Activity,
        Gamepad2,
        Gauge,
        Headphones,
        Keyboard,
        Layers,
        Lightbulb,
        Mouse,
        MousePointerClick,
        Pin,
        PinOff,
        Save,
        Shield,
        Trash,
    ]
);

pub struct AppAssets;

impl AssetSource for AppAssets {
    fn load(&self, path: &str) -> gpui_kit::Result<Option<Cow<'static, [u8]>>> {
        if let Some(file) = Embedded::get(path) {
            return Ok(Some(file.data));
        }
        if let Some(icon) = Picked.load(path)? {
            return Ok(Some(icon));
        }
        gpui_kit::assets::Assets.load(path)
    }

    fn list(&self, path: &str) -> gpui_kit::Result<Vec<SharedString>> {
        let mut paths = gpui_kit::assets::Assets.list(path)?;
        paths.extend(Picked.list(path)?);
        paths.extend(
            Embedded::iter()
                .filter(|p| p.starts_with(path))
                .map(|p| SharedString::from(p.into_owned())),
        );
        paths.sort();
        paths.dedup();
        Ok(paths)
    }
}

/// Registers the embedded TTFs and makes Inter and JetBrains Mono the kit's fonts.
pub fn load_fonts(cx: &mut App) {
    let fonts = Embedded::iter()
        .filter(|p| p.starts_with("fonts/") && p.ends_with(".ttf"))
        .filter_map(|p| Embedded::get(&p).map(|f| f.data))
        .collect();
    if let Err(err) = cx.text_system().add_fonts(fonts) {
        eprintln!("couldn't register the fonts: {err}");
    }
    Theme::update(cx, |theme| {
        theme.font_family = UI_FONT.into();
        theme.mono_font_family = MONO_FONT.into();
    });
}

#[cfg(test)]
mod tests {
    use super::AppAssets;
    use gpui_kit::AssetSource;

    #[test]
    fn fonts_are_embedded() {
        let fonts = AppAssets.list("fonts/").unwrap();
        for name in [
            "Inter-Regular",
            "Inter-Medium",
            "Inter-SemiBold",
            "JetBrainsMono-Regular",
        ] {
            assert!(
                fonts.iter().any(|p| p == &format!("fonts/{name}.ttf")),
                "{name}"
            );
        }
    }

    #[test]
    fn picked_and_kit_icons_resolve() {
        for path in [
            "icons/mouse.svg",
            "icons/pin.svg",
            "icons/check.svg",
            "icon.svg",
        ] {
            assert!(AppAssets.load(path).unwrap().is_some(), "{path}");
        }
    }
}
