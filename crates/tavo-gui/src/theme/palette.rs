//! The active colours, a GPUI global that is also written into gpui-kit's theme slots.

use gpui_kit::component::{ThemeColor, ThemeMode};
use gpui_kit::{App, Global, Hsla};

type Field = (&'static str, fn(&mut Palette) -> &mut Hsla);

macro_rules! palette {
    ($($field:ident),* $(,)?) => {
        /// Every colour the window draws; the names are the theme keys after `tavo.`.
        #[derive(Clone, Debug, PartialEq)]
        pub struct Palette {
            pub mode: ThemeMode,
            $(pub $field: Hsla,)*
        }

        pub(super) const FIELDS: &[Field] = &[$((stringify!($field), |p| &mut p.$field)),*];

        impl Palette {
            /// Every field fully transparent: what the built-in theme is resolved over.
            pub(super) fn transparent() -> Palette {
                Palette {
                    mode: ThemeMode::Dark,
                    $($field: Hsla::transparent_black(),)*
                }
            }
        }
    };
}

palette!(
    background,
    frame,
    border,
    panel,
    panel_hover,
    selected,
    strong_border,
    scroll_thumb,
    text,
    muted_text,
    list_text,
    accent,
    on_accent,
    accent_tint,
    green,
    yellow,
    red,
    cyan,
    accent_hover,
    accent_pressed,
    red_hover,
    red_pressed,
    success_tint,
    warning_tint,
    danger_tint,
    banner_background,
    banner_border,
    pressed_fill,
    diagram_line,
    overlay,
    shadow,
    chain_1,
    chain_2,
    chain_3,
    chain_4,
    chain_5,
    chain_6,
    chain_7,
    chain_8,
    chain_9,
    chain_10,
);

impl Global for Palette {}

/// Reads the active palette from the app context.
pub trait ActivePalette {
    fn palette(&self) -> &Palette;
}

impl ActivePalette for App {
    fn palette(&self) -> &Palette {
        self.global::<Palette>()
    }
}

impl Palette {
    /// The colour of a profile `depth` steps below the root of the shown one's inheritance: green
    /// for the root, then the ten, over again past them.
    pub fn chain(&self, depth: usize) -> Hsla {
        let ancestors = [
            self.chain_1,
            self.chain_2,
            self.chain_3,
            self.chain_4,
            self.chain_5,
            self.chain_6,
            self.chain_7,
            self.chain_8,
            self.chain_9,
            self.chain_10,
        ];
        match depth {
            0 => self.green,
            depth => ancestors[(depth - 1) % ancestors.len()],
        }
    }

    /// Writes the palette into the kit's slots, so kit components draw with it too.
    pub(super) fn write_to(&self, c: &mut ThemeColor) {
        c.background = self.background;
        c.popover = self.background;
        c.list = self.background;

        c.title_bar = self.frame;
        c.sidebar = self.frame;

        c.border = self.border;
        c.input = self.border;
        c.sidebar_border = self.border;
        c.title_bar_border = self.border;
        c.switch = self.border;

        c.secondary = self.panel;
        c.muted = self.panel;
        c.tab_bar_segmented = self.panel;
        c.secondary_hover = self.panel_hover;
        c.secondary_active = self.panel_hover;

        c.accent = self.selected;
        c.sidebar_accent = self.selected;
        c.tab_active = self.selected;

        c.table = self.frame;
        c.table_even = self.frame;
        c.table_head = self.frame;
        c.table_head_foreground = self.muted_text;
        c.table_hover = self.selected;
        c.table_active = self.selected;
        c.table_active_border = self.accent;
        c.table_row_border = self.border;

        c.window_border = self.strong_border;
        c.scrollbar_thumb = self.scroll_thumb;

        c.foreground = self.text;
        c.popover_foreground = self.text;
        c.secondary_foreground = self.text;
        c.muted_foreground = self.muted_text;
        c.sidebar_foreground = self.list_text;

        c.primary = self.accent;
        c.ring = self.accent;
        c.sidebar_accent_foreground = self.accent;
        c.tab_active_foreground = self.accent;
        c.slider_bar = self.accent;
        c.slider_thumb = self.accent;
        c.primary_hover = self.accent_hover;
        c.primary_active = self.accent_pressed;
        c.primary_foreground = self.on_accent;
        c.list_active = self.accent_tint;

        c.green = self.green;
        c.success = self.green;
        c.yellow = self.yellow;
        c.warning = self.yellow;
        c.red = self.red;
        c.danger = self.red;
        c.danger_hover = self.red_hover;
        c.danger_active = self.red_pressed;
        c.cyan = self.cyan;
        c.info = self.cyan;

        c.overlay = self.overlay;

        // Kit buttons read their own slots, which a theme file only fills from `primary` and
        // `secondary` when it is applied.
        c.button_primary = c.primary;
        c.button_primary_hover = c.primary_hover;
        c.button_primary_active = c.primary_active;
        c.button_primary_foreground = c.primary_foreground;
        c.button_secondary = c.secondary;
        c.button_secondary_hover = c.secondary_hover;
        c.button_secondary_active = c.secondary_active;
        c.button_secondary_foreground = c.secondary_foreground;
    }
}

#[cfg(test)]
mod tests {
    use super::Palette;
    use crate::theme::controller::builtin;

    #[test]
    fn a_chain_is_green_then_ten_colours_over_again() {
        let p: Palette = builtin();
        assert_eq!(p.chain(0), p.green);
        assert_eq!(p.chain(1), p.chain_1);
        assert_eq!(p.chain(10), p.chain_10);
        assert_eq!(p.chain(11), p.chain_1);
    }
}
