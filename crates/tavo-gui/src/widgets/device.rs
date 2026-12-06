//! The device block at the top of the sidebar, and the dropdown it opens. Custom: the kit has
//! nothing like them.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::Selectable;
use gpui_kit::component::popover::PopoverState;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::button::bare;
use super::rail::SelectHandler;
use super::tooltip::open_tooltip;
use super::{Icon, Popover, RailItem, Tag, TagKind, mono_tooltip};
use crate::assets::MONO_FONT;
use crate::theme::{ActivePalette as _, Palette};

/// How something is doing, as a colour: a battery (the caller applies the warning thresholds) or
/// an empty state's icon.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    /// `green`.
    Ok,
    /// `yellow`.
    Warn,
    /// `red`, with the alert icon.
    Bad,
    /// `muted_text`: nothing is wrong ("No device found").
    Neutral,
}

impl Tone {
    pub(super) fn color(self, p: &Palette) -> Hsla {
        match self {
            Tone::Ok => p.green,
            Tone::Warn => p.yellow,
            Tone::Bad => p.red,
            Tone::Neutral => p.muted_text,
        }
    }
}

/// A battery reading: a 15 icon and the percentage (or, with no curve to give one, the voltage) in
/// 12 mono, in the tone's colour. `dim` (the
/// block's whole battery row at 50%) is the last value of a sleeping mouse. The `tooltip` is the block's ("4.02 V · read 3 min ago ·
/// not charging").
#[derive(Clone)]
pub struct BatteryLine {
    level: Level,
    tone: Tone,
    dim: bool,
    tooltip: Option<SharedString>,
    tooltip_open: bool,
}

/// What a battery line shows.
#[derive(Clone, Copy)]
enum Level {
    Percent(u8),
    Millivolts(u16),
}

impl BatteryLine {
    pub fn new(percent: u8, tone: Tone) -> Self {
        Self::with(Level::Percent(percent), tone)
    }

    /// A reading with no percentage: the voltage stands in.
    pub fn volts(millivolts: u16, tone: Tone) -> Self {
        Self::with(Level::Millivolts(millivolts), tone)
    }

    fn with(level: Level, tone: Tone) -> Self {
        Self {
            level,
            tone,
            dim: false,
            tooltip: None,
            tooltip_open: false,
        }
    }

    pub fn dim(mut self, dim: bool) -> Self {
        self.dim = dim;
        self
    }

    #[cfg(test)]
    pub fn is_dim(&self) -> bool {
        self.dim
    }

    /// "80%", or "3.92 V" with no percentage.
    pub(crate) fn label(&self) -> String {
        match self.level {
            Level::Percent(percent) => format!("{percent}%"),
            Level::Millivolts(mv) => format!("{:.2} V", f32::from(mv) / 1000.),
        }
    }

    pub fn tooltip(mut self, tooltip: impl Into<SharedString>) -> Self {
        self.tooltip = Some(tooltip.into());
        self
    }

    /// Draws the tooltip open without a hover, as the dev screen of it needs.
    pub fn tooltip_open(mut self, open: bool) -> Self {
        self.tooltip_open = open;
        self
    }

    fn icon(&self) -> IconName {
        match (self.tone, self.level) {
            (Tone::Bad, _) => IconName::BatteryWarning,
            // the level isn't known
            (_, Level::Millivolts(_)) => IconName::BatteryMedium,
            (_, Level::Percent(60..)) => IconName::BatteryFull,
            (_, Level::Percent(30..)) => IconName::BatteryMedium,
            _ => IconName::BatteryLow,
        }
    }

    fn percent_text(&self, p: &Palette) -> Div {
        div()
            .font_family(MONO_FONT)
            .text_size(px(12.))
            .text_color(self.tone.color(p))
            .child(self.label())
    }
}

type ClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// The device block: padding 12 (10 below), bottom hairline. Name 15/600; then battery and state
/// (13, `muted_text`, 2 below); an optional `hint` line (12, "Changes apply when it wakes"); a red
/// "N problems" tag. Clickable (`on_click`, or inside a [`DeviceDropdown`]): `selected` on hover,
/// and a chevron that shows only on hover and while open.
#[derive(IntoElement)]
pub struct DeviceBlock {
    name: SharedString,
    battery: Option<BatteryLine>,
    state: SharedString,
    hint: Option<SharedString>,
    problems: usize,
    on_problems: Option<ClickHandler>,
    status: Option<(IconName, Tone)>,
    on_click: Option<ClickHandler>,
    trigger: bool,
    open: bool,
}

impl DeviceBlock {
    pub fn new(
        name: impl Into<SharedString>,
        battery: Option<BatteryLine>,
        state_line: impl Into<SharedString>,
    ) -> Self {
        Self {
            name: name.into(),
            battery,
            state: state_line.into(),
            hint: None,
            problems: 0,
            on_problems: None,
            status: None,
            on_click: None,
            trigger: false,
            open: false,
        }
    }

    /// A 15 icon before the state line, both in the tone's colour ("Blocked by G HUB").
    pub fn status(mut self, icon: IconName, tone: Tone) -> Self {
        self.status = Some((icon, tone));
        self
    }

    pub fn hint(mut self, hint: impl Into<SharedString>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    /// No tag for 0.
    pub fn problems(mut self, count: usize) -> Self {
        self.problems = count;
        self
    }

    /// Makes the tag a button of its own: a click on it is not one on the block.
    pub fn on_problems(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_problems = Some(Box::new(handler));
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

/// So the block can be the dropdown's trigger.
impl Selectable for DeviceBlock {
    fn selected(mut self, selected: bool) -> Self {
        self.open = selected;
        self
    }

    fn is_selected(&self) -> bool {
        self.open
    }
}

const GROUP: &str = "device-block";

impl RenderOnce for DeviceBlock {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = cx.palette().clone();
        let clickable = self.trigger || self.on_click.is_some();
        let chevron = clickable.then(|| {
            let icon = if self.open {
                IconName::ChevronUp
            } else {
                IconName::ChevronDown
            };
            div()
                .when(!self.open, |this| {
                    this.invisible().group_hover(GROUP, |s| s.visible())
                })
                .child(Icon::new(icon).color(p.muted_text))
        });
        let dim = self.battery.as_ref().is_some_and(|battery| battery.dim);
        let battery = self.battery.map(|battery| {
            let (drawn, hovered) = match battery.tooltip.clone() {
                // 66 from the sidebar's top as in 23c, but 8 from its edge rather than 16, which
                // leaves the "P" of PROFILE showing beside it.
                Some(text) if battery.tooltip_open => (
                    Some(open_tooltip(text, point(px(-4.), px(32.)), window, cx)),
                    None,
                ),
                tooltip => (None, tooltip),
            };
            div()
                .id("battery")
                .test_support()
                .relative()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(
                    Icon::new(battery.icon())
                        .size(px(15.))
                        .color(battery.tone.color(&p)),
                )
                .child(battery.percent_text(&p))
                .when_some(hovered, |this, text| this.tooltip(mono_tooltip(text)))
                .children(drawn)
        });
        let state = match battery {
            Some(_) => format!("· {}", self.state).into(),
            None => self.state,
        };
        let state_color = self.status.map_or(p.muted_text, |(_, tone)| tone.color(&p));
        let icon = self
            .status
            .map(|(icon, tone)| Icon::new(icon).size(px(15.)).color(tone.color(&p)));
        // A dropdown draws the tag itself, outside its trigger.
        let tag = (!self.trigger)
            .then(|| problems_tag(self.problems, self.on_problems, px(10.), cx))
            .flatten();
        let content = div()
            .w_full()
            .flex()
            .flex_col()
            .items_start()
            .px(px(12.))
            .pt(px(12.))
            .pb(px(10.))
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(px(15.))
                            .line_height(px(20.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.text)
                            .child(self.name.clone()),
                    )
                    .children(chevron),
            )
            .child(
                div()
                    .mt(px(2.))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .text_size(px(13.))
                    .line_height(px(18.))
                    .text_color(state_color)
                    .when(dim, |row| row.opacity(0.5))
                    .children(icon)
                    .children(battery)
                    .child(state),
            )
            .when_some(self.hint, |this, hint| {
                this.child(
                    div()
                        .mt(px(2.))
                        .text_size(px(12.))
                        .line_height(px(16.))
                        .text_color(p.muted_text)
                        .child(hint),
                )
            })
            // The room the problems tag goes over.
            .when(self.problems > 0, |this| {
                this.child(div().mt(px(6.)).h(px(20.)))
            });
        let outer = div()
            .group(GROUP)
            .relative()
            .w_full()
            .border_b_1()
            .border_color(p.border);
        if !clickable {
            return outer.child(content).children(tag);
        }
        let colors = [transparent_black(), p.text, p.selected, p.selected];
        outer
            .child(
                bare("device-block", colors, transparent_black(), cx)
                    .w_full()
                    .h_auto()
                    .px_0()
                    .rounded_none()
                    .accessibility_label(self.name)
                    .when_some(self.on_click, |block, handler| block.on_click(handler))
                    .child(content),
            )
            .children(tag)
    }
}

/// "N problems", `bottom` above the bottom of what it is put in. A button beside the block's own,
/// never inside it or a dropdown's trigger: those would take its click, and Enter on it.
fn problems_tag(
    count: usize,
    on_click: Option<ClickHandler>,
    bottom: Pixels,
    cx: &App,
) -> Option<Div> {
    let text: SharedString = match count {
        0 => return None,
        1 => "1 problem".into(),
        count => format!("{count} problems").into(),
    };
    let none = transparent_black();
    let button = bare("problems-tag", [none; 4], none, cx)
        .h(px(20.))
        .p_0()
        .rounded_full()
        .accessibility_label(text.clone())
        .tab_stop(on_click.is_some())
        .when_some(on_click, |button, handler| button.on_click(handler))
        .child(Tag::new(TagKind::Danger, text).icon(IconName::CircleAlert));
    Some(
        div()
            .absolute()
            .left(px(12.))
            .bottom(bottom)
            .occlude()
            .child(button),
    )
}

type OpenHandler = Box<dyn Fn(&bool, &mut Window, &mut App)>;

/// The [`DeviceBlock`] opening a 260 popover of 44 rows: icon 16, name 13, battery and state 12.
/// The current device is on `selected` with an `accent` check; offline ones are at 50%. Row ids
/// are `("device", index)`. Picking a row calls `on_select` and closes the popover, so
/// `on_open_change(false)` follows.
#[derive(IntoElement)]
pub struct DeviceDropdown {
    items: Vec<RailItem>,
    block: DeviceBlock,
    open: Option<bool>,
    on_select: Option<SelectHandler>,
    on_open_change: Option<OpenHandler>,
}

impl DeviceDropdown {
    pub fn new(items: Vec<RailItem>, block: DeviceBlock) -> Self {
        Self {
            items,
            block,
            open: None,
            on_select: None,
            on_open_change: None,
        }
    }

    /// Without this the dropdown keeps its own open state.
    pub fn open(mut self, open: bool) -> Self {
        self.open = Some(open);
        self
    }

    pub fn on_select(mut self, handler: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_select = Some(Rc::new(handler));
        self
    }

    pub fn on_open_change(
        mut self,
        handler: impl Fn(&bool, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_open_change = Some(Box::new(handler));
        self
    }
}

fn row(
    ix: usize,
    item: RailItem,
    on_pick: impl Fn(&mut Window, &mut App) + 'static,
    cx: &App,
) -> impl IntoElement {
    let p = cx.palette();
    let bg = if item.selected {
        p.selected
    } else {
        transparent_black()
    };
    let icon_color = if item.selected { p.text } else { p.muted_text };
    let separator = item.battery.is_some();
    let colors = [bg, p.text, p.selected, p.selected];
    bare(("device", ix), colors, transparent_black(), cx)
        .w_full()
        .h(px(44.))
        .px(px(8.))
        .rounded(px(4.))
        .when(item.offline, |row| row.opacity(0.5))
        .accessibility_label(item.name.clone())
        .on_click(move |_, window, cx| on_pick(window, cx))
        .child(
            div()
                .w_full()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(Icon::new(item.icon).color(icon_color))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .text_size(px(13.))
                                .line_height(px(17.))
                                .child(item.name),
                        )
                        .child(
                            div()
                                .flex()
                                .gap(px(4.))
                                .text_size(px(12.))
                                .line_height(px(16.))
                                .text_color(p.muted_text)
                                .children(item.battery.map(|battery| battery.percent_text(p)))
                                .child(match separator {
                                    true => format!("· {}", item.state).into(),
                                    false => item.state,
                                }),
                        ),
                )
                .when(item.selected, |this| {
                    this.child(Icon::new(IconName::Check).color(p.accent))
                }),
        )
}

impl RenderOnce for DeviceDropdown {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let mut block = self.block;
        block.trigger = true;
        // 10 above the block's hairline.
        let tag = problems_tag(block.problems, block.on_problems.take(), px(11.), cx);
        let items = self.items;
        let on_select = self.on_select;
        let on_open_change = self.on_open_change;
        let mut popover = Popover::new("device-dropdown");
        // 23a: over the block's bottom padding. It also sits 8 in from the sidebar's edge, since
        // the kit keeps a popover that far inside the window.
        popover.offset = Some(px(-4.));
        let popover = popover
            .trigger(block)
            .when_some(self.open, |popover, open| popover.open(open))
            .when_some(on_open_change, |popover, handler| {
                popover.on_open_change(move |open, window, cx| handler(open, window, cx))
            })
            .content_with_state(move |state: &Entity<PopoverState>, _, cx| {
                let rows = items.iter().cloned().enumerate().map(|(ix, item)| {
                    let (on_select, state) = (on_select.clone(), state.clone());
                    let pick = move |window: &mut Window, cx: &mut App| {
                        if let Some(on_select) = &on_select {
                            on_select(ix, window, cx);
                        }
                        state.update(cx, |state, cx| state.dismiss(window, cx));
                    };
                    row(ix, item, pick, cx)
                });
                div()
                    .id("device-menu")
                    .test_support()
                    .w(px(260.))
                    .p(px(4.))
                    .flex()
                    .flex_col()
                    .children(rows)
            });
        div()
            .relative()
            .w_full()
            .flex()
            .flex_col()
            .child(popover)
            .children(tag)
    }
}
