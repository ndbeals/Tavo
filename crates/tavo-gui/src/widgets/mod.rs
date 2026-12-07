//! The widgets the shell and the pages are built from.
//!
//! # Kit smoke test (Task 1)
//!
//! gpui-kit 0.11.0, tried on a temporary page that has since been deleted. The user ran it on
//! 2026-12-04 and answered "all good" to all nine checks:
//!
//! 1. A button in the kit `TitleBar` (inside `div().occlude()`) gets its click; the bar drags.
//! 2. Our own title-bar row does the same, and its 26x24 controls highlight, minimize,
//!    maximize/restore and close.
//! 3. The kit bar is one flat colour (set with `.bg`).
//! 4. Inter and JetBrains Mono render.
//! 5. `font.size` 14 or 16 changes the sizes.
//! 6. Slider, switch, tree, dialog and notification take clicks.
//! 7. The sidebar's active row shows a left edge and radius, and the width stays.
//! 8. The Material icon swap changes the gear, mouse, select chevron and window glyphs.
//! 9. Close exits.
//!
//! Measured before that (headless tests, window captures, kit source):
//!
//! - Button, input and select are 28 high at theme `font.size` 14, and 32 at 16.
//! - Failure: kit control text is `text_sm`, 12.25 at `font.size` 14, so wrappers set 13 on their
//!   children.
//! - Failure: the kit sidebar row is `h_7`, 24.5 high at 14, and the wrapper can't set it. The kit
//!   sidebar keeps its width of 200.
//! - Failure: the kit's window controls are fixed at 34 wide with no style hook. Our own row
//!   with `WindowControlArea` draws 26x24.
//! - `TitleBar::new().bg(..)` replaces the kit's gradient.
//! - A bottom-right notification sits 16 from both edges and is 382 wide with its borders.
//! - `set_icon_resolver` reaches kit controls too (the select chevron).

//!
//! # Where these differ from the kit
//!
//! Colours come from `cx.palette()`. Theme `font.size` is 14 (the theme controller sets it), which
//! makes the kit's controls 28 high; the wrappers set their own 13 text. Custom instead of the kit's:
//! the segmented control, the title bar, the sidebar rows, the rail, the device block and dropdown,
//! the card, setting row, swatch, banner and dialog card, the radio, the DPI scale, and the number field (the kit's plain
//! input instead of its number input). Each says why. Call [`init`] once, before opening a dialog.

// The pages are still to use some of these; remove the `allow` as they do.
#![allow(dead_code, unused_imports)]

mod banner;
mod button;
mod card;
mod checkbox;
mod colour_picker;
mod context_menu;
mod device;
mod dialog;
mod dimmed;
mod dpi_scale;
mod empty;
mod grid;
mod icon;
mod input;
mod layer_card;
mod list;
mod menu;
mod notice;
mod number;
mod onboard_diff;
mod popover;
mod radio;
mod rail;
mod segmented;
mod select;
mod setting_row;
mod sidebar;
mod slider;
mod spinner;
mod split;
mod swatch;
mod switch;
mod tag;
#[cfg(test)]
mod tests;
mod title_bar;
mod tooltip;
mod tree;

pub use banner::Banner;
pub use button::{Button, ButtonKind};
pub use card::Card;
pub use checkbox::Checkbox;
pub use colour_picker::ColourPicker;
pub use context_menu::{MenuEntry, with_context_menu};
pub use device::{BatteryLine, DeviceBlock, DeviceDropdown, Tone};
pub use dialog::{
    ConfirmSpec, DialogBody, DialogConfirm, DialogHandle, DialogLive, DialogNow, DialogSpec,
    close_dialogs, confirm, dialog_is_open, open_dialog,
};
pub use dimmed::Dimmed;
pub use dpi_scale::{DpiScale, ScaleDot, ScaleState};
pub use empty::EmptyState;
pub use gpui_kit::assets::IconName;
pub use grid::{Grid, GridSource};
pub use popover::popover_surface;
// The kit state the wrappers take, so pages need nothing from `gpui_kit::component`.
pub use gpui_kit::component::IndexPath;
pub use gpui_kit::component::color_picker::{ColorPickerEvent, ColorPickerState};
pub use gpui_kit::component::input::{InputEvent, InputState};
pub use gpui_kit::component::select::{SelectEvent, SelectState};
pub use gpui_kit::component::slider::{SliderEvent, SliderState, SliderValue};
pub use gpui_kit::component::tree::{TreeEntry, TreeEvent, TreeItem, TreeState};
pub use icon::{Icon, set_material_icons};
#[cfg(test)]
pub use icon::{has_both_styles, icon_path, record_icons};
pub use input::TextInput;
pub use layer_card::LayerCard;
pub use list::ListRow;
pub use menu::{Menu, MenuAction};
pub use notice::{NoticeKind, notice};
pub use number::NumberField;
pub use onboard_diff::OnboardDiffList;
pub use popover::Popover;
pub use radio::Radio;
pub use rail::{Rail, RailItem};
pub use segmented::Segmented;
pub use select::{Choice, Select};
pub use setting_row::SettingRow;
pub use sidebar::{NavItem, Sidebar};
pub use slider::Slider;
pub use spinner::Spinner;
pub use split::split;
pub use swatch::Swatch;
pub use switch::Switch;
pub use tag::{Tag, TagKind};
pub use title_bar::TitleBar;
pub use tooltip::mono_tooltip;
pub use tree::{ProfileRow, ProfileTree, RowAction};

/// The key bindings the widgets need. Call once, after `gpui_kit::init`.
pub fn init(cx: &mut gpui_kit::App) {
    dialog::bind_keys(cx);
}
