//! The profile tree.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::list::ListItem;
use gpui_kit::component::menu::{ContextMenuExt as _, PopupMenuItem};
use gpui_kit::component::tree::{TreeEntry, TreeState, tree};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::{Icon, Tag, TagKind};
use crate::assets::MONO_FONT;
use crate::model::ProfileId;
use crate::theme::ActivePalette as _;

/// What a row shows besides its name (the `TreeItem`'s label).
#[derive(Clone, Copy, Debug, Default)]
pub struct ProfileRow {
    /// "N set": how many settings the profile sets itself.
    pub set: usize,
    /// The "fallback" tag.
    pub fallback: bool,
    /// The green dot: the profile in use.
    pub active: bool,
}

type RowRenderer = Rc<dyn Fn(&TreeEntry, &mut Window, &mut App) -> ProfileRow>;

/// What a row's right-click menu offers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RowAction {
    NewChild,
    Unparent,
}

pub type RowActions = Rc<dyn Fn(RowAction, ProfileId, &mut Window, &mut App)>;

/// One level's indent, and where its guide line stands in it.
const INDENT: f32 = 31.;
const GUIDE: f32 = 14.;

/// The profile tree (kit `tree()`): rows 28 high, 2 apart, radius 4, 13 text (`list_text` below
/// the root), a 14 chevron on rows with children, each level 31 further in behind hairline guides,
/// "N set" in 12 mono `muted_text` at the right. The selected row is the page list's (screen 16):
/// `accent` 500 text on `selected` with a 2 left edge, from its indent on.
///
/// A click on a row's name or "N set" only selects it; the chevron also expands or collapses. A
/// page learns the selection with `cx.observe` on the `TreeState` and its `selected_item()` (there
/// is no selection event). `set_items` clears the selection, and expansion is whatever the new
/// items say, so a page restores both after calling it. It fills its container, which needs a height and must be on
/// `background`: the selected row paints it over the kit's own full-width highlight.
#[derive(IntoElement)]
pub struct ProfileTree {
    state: Entity<TreeState>,
    row: RowRenderer,
    act: RowActions,
}

impl ProfileTree {
    pub fn new(
        state: &Entity<TreeState>,
        row: impl Fn(&TreeEntry, &mut Window, &mut App) -> ProfileRow + 'static,
        act: RowActions,
    ) -> Self {
        Self {
            state: state.clone(),
            row: Rc::new(row),
            act,
        }
    }
}

impl RenderOnce for ProfileTree {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let (render, act) = (self.row, self.act);
        let state = self.state.clone();
        div()
            .size_full()
            .child(tree(&self.state, move |ix, entry, selected, window, cx| {
                let row = render(entry, window, cx);
                let line = line(ix, &state, entry, row, selected, act.clone(), cx);
                ListItem::new(entry.item().id.clone()).p_0().child(line)
            }))
    }
}

fn line(
    ix: usize,
    state: &Entity<TreeState>,
    entry: &TreeEntry,
    row: ProfileRow,
    selected: bool,
    act: RowActions,
    cx: &App,
) -> impl IntoElement {
    let p = cx.palette();
    let (id, depth) = (entry.item().id.clone(), entry.depth());
    let guides = (0..entry.depth()).map(|level| {
        div()
            .absolute()
            .top_0()
            .bottom_0()
            .left(px(level as f32 * INDENT + GUIDE))
            .w(px(1.))
            .bg(p.border)
    });
    let chevron = if entry.is_expanded() {
        IconName::ChevronDown
    } else {
        IconName::ChevronRight
    };
    let toggle = entry.is_folder().then(|| {
        div()
            .id(SharedString::from(format!("chevron-{}", entry.item().id)))
            .test_support()
            .flex_none()
            .child(Icon::new(chevron).size(px(14.)).color(p.muted_text))
    });
    let name = div()
        .flex()
        .flex_1()
        .min_w_0()
        .items_center()
        .gap(px(6.))
        .child(
            div()
                .id(SharedString::from(format!("profile-{}", entry.item().id)))
                .test_support()
                .min_w_0()
                .truncate()
                .when(selected, |label| label.font_weight(FontWeight::MEDIUM))
                .child(entry.item().label.clone()),
        )
        .when(row.fallback, |name| {
            name.child(Tag::new(TagKind::Neutral, "fallback").mono())
        })
        .when(row.active, |name| {
            name.child(div().size(px(6.)).flex_none().rounded_full().bg(p.green))
        });
    // The kit selects and toggles on a click anywhere in the row; stopping the click here leaves
    // that to the chevron, which has no handler of its own.
    let (state, on_right) = (state.clone(), state.clone());
    let select = div()
        .id(SharedString::from(format!("select-{}", entry.item().id)))
        .flex()
        .flex_1()
        .min_w_0()
        .h_full()
        .items_center()
        .gap(px(8.))
        .pr(px(8.))
        // A leaf's name stands 16 in, where a chevron and its gap would be.
        .when(!entry.is_folder(), |select| select.pl(px(16.)))
        .on_click(move |_, _, cx| {
            cx.stop_propagation();
            state.update(cx, |state, cx| state.set_selected_index(Some(ix), cx));
        })
        .child(name)
        .child(
            div()
                .id(SharedString::from(format!("count-{}", entry.item().id)))
                .test_support()
                .flex_none()
                .font_family(MONO_FONT)
                .text_size(px(12.))
                .text_color(p.muted_text)
                .child(format!("{} set", row.set)),
        );
    let content = div()
        .ml(px(entry.depth() as f32 * INDENT))
        .h(px(28.))
        .flex()
        .items_center()
        .gap(px(6.))
        .pl(px(8.))
        .rounded(px(4.))
        .when(entry.depth() > 0, |content| content.text_color(p.list_text))
        .when(selected, |content| {
            // The edge takes 2 of the padding, so the names stay in line; its side is square.
            content
                .bg(p.selected)
                .text_color(p.accent)
                .rounded_l(px(0.))
                .border_l_2()
                .border_color(p.accent)
                .pl(px(6.))
        })
        .children(toggle)
        .child(select);
    div()
        .relative()
        .w_full()
        .py(px(1.))
        .text_size(px(13.))
        .line_height(px(18.))
        .when(selected, |line| line.bg(p.background))
        .children(guides)
        .child(content)
        .id(SharedString::from(format!("row-{}", entry.item().id)))
        // The menu is about the row under the pointer, so that row is the selected one too.
        .on_mouse_down(MouseButton::Right, move |_, _, cx| {
            on_right.update(cx, |state, cx| state.set_selected_index(Some(ix), cx));
        })
        .context_menu(move |menu, _, _| {
            let item = |label: &'static str, action, disabled| {
                let (act, id) = (act.clone(), id.clone());
                PopupMenuItem::new(label)
                    .disabled(disabled)
                    .on_click(move |_, window, cx| {
                        if let Ok(id) = ProfileId::new(&*id) {
                            act(action, id, window, cx);
                        }
                    })
            };
            // A root (`default`, or a profile that is standalone already) has no parent to leave.
            menu.item(item("New child profile", RowAction::NewChild, false))
                .item(item("Unparent", RowAction::Unparent, depth == 0))
        })
}
