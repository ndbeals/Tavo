//! The device rail: custom, since the kit sidebar's collapsed mode is a 48 menu.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::button::bare;
use super::{BatteryLine, Icon, mono_tooltip};
use crate::theme::ActivePalette as _;

pub(super) type SelectHandler = Rc<dyn Fn(usize, &mut Window, &mut App)>;

/// One device, in the rail or the device dropdown. `selected` is the current device; `battery` and
/// `state` are the dropdown's second line ("78% · Connected").
#[derive(Clone)]
pub struct RailItem {
    pub(super) icon: IconName,
    pub(super) name: SharedString,
    pub(super) selected: bool,
    pub(super) offline: bool,
    pub(super) battery: Option<BatteryLine>,
    pub(super) state: SharedString,
}

impl RailItem {
    pub fn new(icon: IconName, name: impl Into<SharedString>) -> Self {
        Self {
            icon,
            name: name.into(),
            selected: false,
            offline: false,
            battery: None,
            state: SharedString::default(),
        }
    }

    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    pub fn offline(mut self, offline: bool) -> Self {
        self.offline = offline;
        self
    }

    pub fn battery(mut self, battery: BatteryLine) -> Self {
        self.battery = Some(battery);
        self
    }

    pub fn state(mut self, state: impl Into<SharedString>) -> Self {
        self.state = state.into();
        self
    }
}

/// The rail: a 40 column in `frame` with a right hairline; 28 buttons 8 apart, radius 4, 16 icons in
/// `muted_text`, `text` on `selected` under the pointer (not offline ones). Selected: `text` on `selected` with a 2 left edge in `accent`. Offline devices are
/// at 40%. Button ids are `("rail", index)`; the tooltip is the device's name.
#[derive(IntoElement)]
pub struct Rail {
    items: Vec<RailItem>,
    on_select: Option<SelectHandler>,
}

impl Rail {
    pub fn new(items: Vec<RailItem>) -> Self {
        Self {
            items,
            on_select: None,
        }
    }

    /// Gets the clicked item's index.
    pub fn on_select(mut self, handler: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_select = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for Rail {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = cx.palette().clone();
        let mut buttons = Vec::new();
        for (ix, item) in self.items.into_iter().enumerate() {
            // An icon takes its colour when it renders, before gpui applies hover styles, so the
            // rail remembers the pointer itself.
            let hovered = window.use_keyed_state(("rail-hover", ix), cx, |_, _| false);
            let lit = !item.selected && !item.offline && *hovered.read(cx);
            let (colors, edge) = if item.selected {
                ([p.selected, p.text, p.selected, p.selected], p.accent)
            } else {
                let colors = [transparent_black(), p.muted_text, p.selected, p.selected];
                (colors, transparent_black())
            };
            let handler = self.on_select.clone();
            let button = bare(("rail", ix), colors, edge, cx)
                .size(px(28.))
                .px_0()
                .rounded(px(4.))
                .when(item.selected, |button| button.border_l_2())
                .accessibility_label(item.name.clone())
                .when_some(handler, |button, handler| {
                    button.on_click(move |_, window, cx| handler(ix, window, cx))
                })
                .child(match lit {
                    true => Icon::new(item.icon).color(p.text),
                    false => Icon::new(item.icon),
                });
            let button = div()
                .id(("rail-tip", ix))
                .on_hover(move |over, _, cx| {
                    hovered.update(cx, |hovered, cx| {
                        *hovered = *over;
                        cx.notify();
                    });
                })
                .when(item.offline, |this| this.opacity(0.4))
                .tooltip(mono_tooltip(item.name))
                .child(button);
            buttons.push(button);
        }
        div()
            .id("rail")
            .test_support()
            .w(px(40.))
            .h_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .items_center()
            .py(px(8.))
            .gap(px(8.))
            .bg(p.frame)
            .border_r_1()
            .border_color(p.border)
            .children(buttons)
    }
}
