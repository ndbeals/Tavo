//! A right-click menu on any element.

use gpui_kit::component::menu::{ContextMenuExt as _, PopupMenu, PopupMenuItem};
use gpui_kit::*;

use super::MenuAction;

/// One row of a context menu.
#[derive(Clone)]
pub enum MenuEntry {
    Item {
        label: SharedString,
        disabled: bool,
        action: MenuAction,
    },
    Separator,
    /// A row that opens a menu of its own.
    Sub {
        label: SharedString,
        items: Vec<MenuEntry>,
    },
}

impl MenuEntry {
    pub fn item(label: impl Into<SharedString>, disabled: bool, action: MenuAction) -> Self {
        MenuEntry::Item {
            label: label.into(),
            disabled,
            action,
        }
    }

    pub fn sub(label: impl Into<SharedString>, items: Vec<MenuEntry>) -> Self {
        MenuEntry::Sub {
            label: label.into(),
            items,
        }
    }
}

fn fill(
    mut menu: PopupMenu,
    entries: &[MenuEntry],
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    for entry in entries {
        menu = match entry {
            MenuEntry::Item {
                label,
                disabled,
                action,
            } => {
                let action = action.clone();
                let item = PopupMenuItem::new(label.clone())
                    .disabled(*disabled)
                    .on_click(move |_, window, cx| action(window, cx));
                menu.item(item)
            }
            MenuEntry::Separator => menu.separator(),
            MenuEntry::Sub { label, items } => {
                let items = items.clone();
                menu.submenu(label.clone(), window, cx, move |sub, window, cx| {
                    fill(sub, &items, window, cx)
                })
            }
        };
    }
    menu
}

/// `element` opens a menu of `entries` on a right click. `entries` runs when the menu opens, so
/// it shows the state of that moment. The element needs an id, which keeps the open menu across
/// frames. An innermost menu takes the click, so a menu on a child hides its parent's.
pub fn with_context_menu<E>(
    element: E,
    entries: impl Fn(&mut App) -> Vec<MenuEntry> + 'static,
) -> impl IntoElement
where
    E: InteractiveElement + ParentElement + Styled + IntoElement + 'static,
{
    element.context_menu(move |menu, window, cx| {
        let entries = entries(cx);
        fill(menu, &entries, window, cx)
    })
}
