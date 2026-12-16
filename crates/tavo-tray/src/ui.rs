//! What the icon shows.

use std::path::Path;
use tavo_core::PRODUCT_NAME;

use tavo_ipc::Instance;
use tray_icon::Icon;

const ICON_SIZE: u32 = 32;

/// "tavo", plus the instance's name when it isn't the default one, then the active profile's name.
pub fn tooltip(instance: &Instance, profile: Option<&str>) -> String {
    let mut tip = if instance.is_default() {
        PRODUCT_NAME.to_owned()
    } else {
        format!("{PRODUCT_NAME} ({})", instance.name())
    };
    if let Some(profile) = profile {
        // Windows cuts a tooltip at 127 characters; a long name must not push the rest out.
        let name: String = profile.chars().take(80).collect();
        tip.push_str(&format!("\nProfile: {name}"));
    }
    tip
}

/// Open tavo works only when `tavo-gui.exe` was found.
pub fn open_enabled(gui: Option<&Path>) -> bool {
    gui.is_some()
}

/// The app icon as raw 32x32 RGBA, rendered from the window's icon:
/// `magick -background none -density 384 crates/tavo-gui/assets/icon.svg -resize 32x32 -depth 8 rgba:crates/tavo-tray/assets/icon-32.rgba`
pub fn app_icon() -> Icon {
    let rgba = include_bytes!("../assets/icon-32.rgba").to_vec();
    Icon::from_rgba(rgba, ICON_SIZE, ICON_SIZE).expect("a 32x32 RGBA buffer is a valid icon")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tooltip_names_non_default_instances() {
        assert_eq!(tooltip(&Instance::default_instance(), None), "Tavo");
        assert_eq!(tooltip(&Instance::new("dev").unwrap(), None), "Tavo (dev)");
    }

    #[test]
    fn tooltip_shows_the_profile() {
        let tip = tooltip(&Instance::default_instance(), Some("Shooter"));
        assert_eq!(tip, "Tavo\nProfile: Shooter");
        let long = "x".repeat(300);
        assert!(tooltip(&Instance::default_instance(), Some(&long)).len() < 127);
    }

    #[test]
    fn open_item_disabled_without_gui() {
        assert!(!open_enabled(None));
        assert!(open_enabled(Some(Path::new(r"C:\x\tavo-gui.exe"))));
    }

    #[test]
    fn app_icon_builds() {
        let _ = app_icon();
    }
}
