//! The drop-down menu ("+ Add step").

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::*;

use super::Icon;
use super::button::bare;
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
        }
    }
}

impl RenderOnce for Menu {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = cx.palette();
        let none = transparent_black();
        let items = self.items;
        bare(self.id, [none, p.text, p.panel, p.panel_hover], none, cx)
            .h(px(28.))
            .px(px(8.))
            .rounded(px(6.))
            .flex_none()
            .accessibility_label(self.label.clone())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .text_size(px(13.))
                    .line_height(px(18.))
                    .font_weight(FontWeight::MEDIUM)
                    .child(self.label)
                    .child(Icon::new(IconName::ChevronDown).size(px(15.))),
            )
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
