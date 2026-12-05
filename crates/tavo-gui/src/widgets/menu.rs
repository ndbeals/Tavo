//! The drop-down menu ("+ Add step").

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::Icon;
use super::button::bare;
use super::dimmed::self_dim;
use crate::assets::MONO_FONT;
use crate::theme::ActivePalette as _;

/// What picking a menu item does.
pub type MenuAction = Rc<dyn Fn(&mut Window, &mut App)>;

/// A ghost button (28 high, radius 6, 13/500) with a 15 chevron that opens a menu (kit dropdown
/// menu) of 13 rows. The menu's surface and row heights are the kit's. Item ids are
/// `menu-item-<label>`, so labels must differ.
#[derive(IntoElement)]
pub struct Menu {
    id: ElementId,
    label: SharedString,
    items: Vec<(SharedString, MenuAction)>,
    chip: bool,
    disabled: bool,
}

impl Menu {
    pub fn button(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        items: Vec<(SharedString, MenuAction)>,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            items,
            chip: false,
            disabled: false,
        }
    }

    /// Looks like a value chip ([`super::Button::chip`]) instead: no chevron.
    pub fn chip(mut self) -> Self {
        self.chip = true;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

impl RenderOnce for Menu {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = cx.palette();
        let none = transparent_black();
        let (items, chip) = (self.items, self.chip);
        let fill = if chip { p.panel } else { none };
        let hover = if chip { p.panel_hover } else { p.panel };
        let label = div()
            .flex()
            .items_center()
            .gap(px(4.))
            .text_size(px(13.))
            .line_height(px(18.))
            .map(|label| match chip {
                true => label
                    .font_family(MONO_FONT)
                    .text_size(px(12.))
                    .line_height(px(16.)),
                false => label.font_weight(FontWeight::MEDIUM),
            })
            .child(self.label.clone())
            .when(!chip, |label| {
                label.child(Icon::new(IconName::ChevronDown).size(px(15.)))
            });
        bare(self.id, [fill, p.text, hover, p.panel_hover], none, cx)
            .map(|b| match chip {
                true => b.h(px(20.)).px(px(6.)).rounded(px(2.)),
                false => b.h(px(28.)).px(px(8.)).rounded(px(6.)),
            })
            .flex_none()
            .disabled(self.disabled)
            .when(self_dim(self.disabled), |b| b.opacity(0.5))
            .accessibility_label(self.label)
            .child(label)
            .dropdown_menu(move |menu, _, _| {
                items.iter().fold(menu, |menu, (label, action)| {
                    let (label, action) = (label.clone(), action.clone());
                    let row = move |_: &mut Window, _: &mut App| {
                        div()
                            .id(SharedString::from(format!("menu-item-{label}")))
                            .test_support()
                            .w_full()
                            .text_size(px(13.))
                            .child(label.clone())
                    };
                    menu.item(
                        PopupMenuItem::element(row)
                            .on_click(move |_, window, cx| action(window, cx)),
                    )
                })
            })
    }
}
