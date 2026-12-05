//! What the icon shows.

use std::path::Path;

use tavo_ipc::Instance;
use tray_icon::Icon;

const ICON_SIZE: u32 = 32;

/// "tavo", plus the instance's name when it isn't the default one.
pub fn tooltip(instance: &Instance) -> String {
    if instance.is_default() {
        "tavo".to_owned()
    } else {
        format!("tavo ({})", instance.name())
    }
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
        assert_eq!(tooltip(&Instance::default_instance()), "tavo");
        assert_eq!(tooltip(&Instance::new("dev").unwrap()), "tavo (dev)");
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
