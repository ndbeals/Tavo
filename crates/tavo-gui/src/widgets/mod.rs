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
//! the segmented control, the title bar, the sidebar rows, the rail, the device block and dropdown
//! (each says why).

// The shell (Task 6) and the pages are the first to use these; remove the `allow`s as they do.
#![allow(dead_code, unused_imports)]

mod button;
mod device;
mod icon;
mod input;
mod popover;
mod rail;
mod segmented;
mod select;
mod sidebar;
mod switch;
mod tag;
#[cfg(test)]
mod tests;
mod title_bar;
mod tooltip;

pub use button::Button;
pub use device::{BatteryLine, DeviceBlock, DeviceDropdown, Tone};
pub use gpui_kit::assets::IconName;
// The kit state the wrappers take, so pages need nothing from `gpui_kit::component`.
pub use gpui_kit::component::IndexPath;
pub use gpui_kit::component::input::{InputEvent, InputState};
pub use gpui_kit::component::select::{SelectEvent, SelectState};
pub use icon::{Icon, set_material_icons};
pub use input::TextInput;
pub use popover::Popover;
pub use rail::{Rail, RailItem};
pub use segmented::Segmented;
pub use select::Select;
pub use sidebar::{NavItem, Sidebar};
pub use switch::Switch;
pub use tag::{Tag, TagKind};
pub use title_bar::TitleBar;
pub use tooltip::mono_tooltip;
