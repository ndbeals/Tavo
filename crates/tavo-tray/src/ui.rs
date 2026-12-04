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

/// A filled circle.
// shortcut: placeholder until project 4 has an app icon, then include_bytes! it
pub fn placeholder_icon() -> Icon {
    let centre = (ICON_SIZE as f32 - 1.0) / 2.0;
    let radius = ICON_SIZE as f32 / 2.0 - 1.0;
    let rgba = (0..ICON_SIZE * ICON_SIZE)
        .flat_map(|i| {
            let x = (i % ICON_SIZE) as f32 - centre;
            let y = (i / ICON_SIZE) as f32 - centre;
            if x * x + y * y <= radius * radius {
                [0x00, 0xb4, 0xd8, 0xff]
            } else {
                [0; 4]
            }
        })
        .collect();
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
    fn placeholder_icon_builds() {
        let _ = placeholder_icon();
    }
}
