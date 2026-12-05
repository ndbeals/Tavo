//! List rows: DPI stages, macro steps and lists, links, backups, presses, running apps, games.

use gpui_kit::component::Disableable as _;
use gpui_kit::component::Selectable as _;
use gpui_kit::component::list::ListItem;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::theme::ActivePalette as _;

type ClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// A list row (kit `ListItem`): at least 28 high, padding 8, 13 text, its children in a line 8
/// apart. Selected: `accent_tint` with a 2 left edge in `accent`. It is `Styled`: a list of 32 rows
/// sets `.h(px(32.))`. A disabled row is `muted_text` and doesn't click. The hairlines between rows
/// and the box around the list are the caller's.
#[derive(IntoElement)]
pub struct ListRow {
    id: ElementId,
    selected: bool,
    solid: bool,
    disabled: bool,
    style: StyleRefinement,
    children: Vec<AnyElement>,
    on_click: Option<ClickHandler>,
}

impl ListRow {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            selected: false,
            solid: false,
            disabled: false,
            style: StyleRefinement::default(),
            children: Vec::new(),
            on_click: None,
        }
    }

    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    /// Draws the selection on `selected` instead of `accent_tint`, as screen 15's macro list.
    pub fn solid(mut self) -> Self {
        self.solid = true;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Box::new(handler));
        self
    }
}

impl ParentElement for ListRow {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl Styled for ListRow {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for ListRow {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let (accent, fill) = (cx.palette().accent, cx.palette().selected);
        let (selected, solid) = (self.selected, self.selected && self.solid);
        let mut row = ListItem::new(self.id)
            // The kit paints its own selection over any fill set here, so a solid one only
            // tells it the row is active, which also keeps the hover fill off it.
            .selected(selected && !solid)
            .confirmed(solid)
            .when(solid, |row| row.bg(fill))
            .disabled(self.disabled)
            .w_full()
            .min_h(px(28.))
            .py_0()
            .px(px(8.))
            .text_size(px(13.))
            .line_height(px(18.))
            .when_some(self.on_click, |row, handler| row.on_click(handler))
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .children(self.children),
            )
            // The suffix slot is the row's own child, so the edge reaches its sides.
            .when(selected, |row| {
                row.suffix(move |_, _| {
                    div()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .left_0()
                        .w(px(2.))
                        .bg(accent)
                })
            });
        row.style().refine(&self.style);
        row
    }
}
