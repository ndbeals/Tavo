//! Icons. The code names Lucide icons; with Material icons on, a resolver swaps in the Material
//! Symbols Outlined file, in kit controls too.

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon as KitIcon, set_icon_resolver};
use gpui_kit::*;

macro_rules! icons {
    ($($lucide:literal => $material:literal,)*) => {
        /// (Lucide path, Material path). A Lucide icon that isn't here stays Lucide.
        pub(super) const ICONS: &[(&str, &str)] = &[$((
            concat!("icons/", $lucide, ".svg"),
            concat!("icons/material/", $material, ".svg"),
        )),*];
    };
}

icons! {
    // Named by the shell and the pages.
    "activity" => "monitoring",
    "app-window" => "web_asset",
    "arrow-down" => "arrow_downward",
    "arrow-left" => "arrow_back",
    "arrow-left-right" => "swap_horiz",
    "arrow-right" => "arrow_forward",
    "arrow-up" => "arrow_upward",
    "ban" => "block",
    "battery-full" => "battery_5_bar",
    "battery-low" => "battery_2_bar",
    "battery-medium" => "battery_3_bar",
    "battery-warning" => "battery_alert",
    "clock" => "schedule",
    "copy" => "content_copy",
    "cpu" => "memory",
    "external-link" => "open_in_new",
    "folder-open" => "folder_open",
    "gamepad-2" => "sports_esports",
    "gauge" => "speed",
    "headphones" => "headphones",
    "keyboard" => "keyboard",
    "layers" => "layers",
    "lightbulb" => "lightbulb",
    "mouse" => "mouse",
    "mouse-pointer-click" => "ads_click",
    "pin" => "keep",
    "pin-off" => "keep_off",
    "redo-2" => "redo",
    "refresh-cw" => "sync",
    "refresh-cw-off" => "sync_problem",
    "rotate-ccw" => "restart_alt",
    "save" => "save",
    "settings" => "settings",
    "shield" => "shield",
    "sun" => "light_mode",
    "trash" => "delete",
    "undo-2" => "undo",
    "unlink" => "link_off",
    "usb" => "usb",
    // Drawn by kit controls too (select, menu, input, spinner, dialog, notification).
    "check" => "check",
    "chevron-down" => "expand_more",
    "chevron-left" => "chevron_left",
    "chevron-right" => "chevron_right",
    "chevron-up" => "expand_less",
    "chevrons-up-down" => "unfold_more",
    "circle-alert" => "error",
    "circle-check" => "check_circle",
    "circle-x" => "cancel",
    "close" => "close",
    "ellipsis" => "more_horiz",
    "info" => "info",
    "loader" => "progress_activity",
    "loader-circle" => "progress_activity",
    "minus" => "remove",
    "plus" => "add",
    "search" => "search",
    "triangle-alert" => "warning",
    // Window controls.
    "window-close" => "close",
    "window-maximize" => "crop_square",
    "window-minimize" => "minimize",
    "window-restore" => "filter_none",
}

/// Material Symbols Outlined (the default, A1) or Lucide. Redraws every window.
pub fn set_material_icons(on: bool, cx: &mut App) {
    set_icon_resolver(cx, move |path, _| {
        let found = on.then(|| ICONS.iter().find(|(lucide, _)| *lucide == path));
        found.flatten().map(|&(_, material)| material.into())
    });
    cx.refresh_windows();
}

/// Where an icon is drawn from now, for tests outside the widgets.
#[cfg(test)]
pub fn icon_path(lucide: &'static str, cx: &App) -> SharedString {
    gpui_kit::component::resolve_icon_path(lucide.into(), cx)
}

/// Records the path of every icon drawn from now on, in place of the icon set's resolver.
#[cfg(test)]
pub fn record_icons(
    cx: &mut App,
) -> std::sync::Arc<std::sync::Mutex<std::collections::BTreeSet<String>>> {
    let seen = std::sync::Arc::<std::sync::Mutex<std::collections::BTreeSet<String>>>::default();
    let record = seen.clone();
    set_icon_resolver(cx, move |path, _| {
        record
            .lock()
            .expect("no panic while held")
            .insert(path.to_string());
        None
    });
    cx.refresh_windows();
    seen
}

/// Whether the icon at `path` has a file in both styles.
#[cfg(test)]
pub fn has_both_styles(path: &str) -> bool {
    ICONS.iter().any(|(lucide, _)| *lucide == path)
}

/// An icon: 14–16 (default 16), in the surrounding text colour unless `color` is set.
#[derive(IntoElement)]
pub struct Icon {
    name: IconName,
    size: Pixels,
    color: Option<Hsla>,
}

impl Icon {
    pub fn new(name: IconName) -> Self {
        Self {
            name,
            size: px(16.),
            color: None,
        }
    }

    pub fn size(mut self, size: Pixels) -> Self {
        self.size = size;
        self
    }

    pub fn color(mut self, color: Hsla) -> Self {
        self.color = Some(color);
        self
    }
}

impl RenderOnce for Icon {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let icon = KitIcon::new(self.name).size(self.size).flex_shrink_0();
        match self.color {
            Some(color) => icon.text_color(color),
            None => icon,
        }
    }
}
