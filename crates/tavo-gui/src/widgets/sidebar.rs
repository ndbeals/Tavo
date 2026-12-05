//! The sidebar and its page list.
//!
//! Our own rows, not the kit's `SidebarMenuItem`: its height is 24.5 at our font size and can't be
//! set.

use gpui_kit::assets::IconName;
use gpui_kit::component::Disableable as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::Icon;
use super::button::bare;
use crate::theme::ActivePalette as _;

type ClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// One row of the page list. Its id is `nav-<label>`.
pub struct NavItem {
    icon: IconName,
    label: SharedString,
    active: bool,
    on_click: Option<ClickHandler>,
}

impl NavItem {
    pub fn new(icon: IconName, label: impl Into<SharedString>) -> Self {
        Self {
            icon,
            label: label.into(),
            active: false,
            on_click: None,
        }
    }

    pub fn active(mut self, active: bool) -> Self {
        self.active = active;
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

/// The sidebar: 200 wide, `frame`, right hairline. `header` at the top and `footer` (padding 10,
/// for the gear: a 28 icon button) at the bottom bring their own content; between them the page
/// list: padding 8, rows 28 high, 4 apart (the screens' 32 pitch), radius 4, 16 icon, 13 text in
/// `list_text`; on hover `selected` behind and the label in `text` (the icon stays). The active row has a 2 left edge in `accent`, `accent` text and icon on `selected`.
/// `dimmed`, the list is off at 40%; a `note` (12 `muted_text`) stands where there is no list.
#[derive(IntoElement)]
pub struct Sidebar {
    header: AnyElement,
    items: Vec<NavItem>,
    footer: AnyElement,
    dimmed: bool,
    note: Option<SharedString>,
}

impl Sidebar {
    pub fn new(header: impl IntoElement, items: Vec<NavItem>, footer: impl IntoElement) -> Self {
        Self {
            header: header.into_any_element(),
            items,
            footer: footer.into_any_element(),
            dimmed: false,
            note: None,
        }
    }

    pub fn dimmed(mut self, dimmed: bool) -> Self {
        self.dimmed = dimmed;
        self
    }

    pub fn note(mut self, note: impl Into<SharedString>) -> Self {
        self.note = Some(note.into());
        self
    }
}

impl RenderOnce for Sidebar {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = cx.palette().clone();
        let mut rows = Vec::new();
        for item in self.items {
            // Text takes its colour at layout, before gpui applies hover styles, so the row
            // remembers the pointer itself.
            let key = SharedString::from(format!("nav-hover-{}", item.label));
            let hovered = window.use_keyed_state(ElementId::from(key.clone()), cx, |_, _| false);
            let lit = !self.dimmed && !item.active && *hovered.read(cx);
            let (colors, edge, icon) = if item.active {
                (
                    [p.selected, p.accent, p.selected, p.selected],
                    p.accent,
                    p.accent,
                )
            } else {
                let colors = [transparent_black(), p.list_text, p.selected, p.selected];
                (colors, transparent_black(), p.muted_text)
            };
            let id = SharedString::from(format!("nav-{}", item.label));
            let row = bare(id, colors, edge, cx)
                .w_full()
                .h(px(28.))
                .rounded(px(4.))
                .map(|row| match item.active {
                    // The edge takes 2 of the padding, so the icons stay in line.
                    true => row.border_l_2().pl(px(8.)).pr(px(10.)),
                    false => row.px(px(10.)),
                })
                .accessibility_label(item.label.clone())
                .disabled(self.dimmed)
                .when_some(item.on_click, |row, handler| row.on_click(handler))
                .child(
                    div()
                        .w_full()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .text_size(px(13.))
                        .child(Icon::new(item.icon).color(icon))
                        .child(
                            div()
                                .when(lit, |label| label.text_color(p.text))
                                .child(item.label),
                        ),
                );
            let row = div()
                .id(key)
                .w_full()
                .on_hover(move |over, _, cx| {
                    hovered.update(cx, |hovered, cx| {
                        *hovered = *over;
                        cx.notify();
                    });
                })
                .child(row);
            rows.push(row);
        }
        div()
            .id("sidebar")
            .test_support()
            .w(px(200.))
            .h_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .bg(p.frame)
            .border_r_1()
            .border_color(p.border)
            .text_color(p.text)
            .child(self.header)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .p(px(8.))
                    .when(self.dimmed, |list| list.opacity(0.4))
                    .children(rows)
                    .children(self.note.map(|note| {
                        div()
                            .id("no-pages")
                            .test_support()
                            .px(px(10.))
                            .py(px(6.))
                            .text_size(px(12.))
                            .line_height(px(16.))
                            .text_color(p.muted_text)
                            .child(note)
                    })),
            )
            // 10 + the 6 around a 28 button's 16 icon puts the gear 16 in.
            .child(div().mt_auto().p(px(10.)).flex().child(self.footer))
    }
}
