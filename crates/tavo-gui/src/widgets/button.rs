//! Buttons: a kit button drawn only in palette colours.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button as KitButton, ButtonCustomVariant, ButtonVariants as _};
use gpui_kit::component::{Disableable as _, Selectable};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::dimmed::self_dim;
use super::{Icon, mono_tooltip};
use crate::assets::MONO_FONT;
use crate::theme::{ActivePalette as _, Palette};

type ClickHandler = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// A kit button that draws only the colours given: `bg` at rest, `hover` and `active` under the
/// pointer, `edge` for a border the caller adds. The kit's own custom variant fades its resting
/// fill to 20%, so the resting colours are set as the button's style, over it.
pub(super) fn bare(
    id: impl Into<ElementId>,
    [bg, fg, hover, active]: [Hsla; 4],
    edge: Hsla,
    cx: &App,
) -> KitButton {
    KitButton::new(id)
        .custom(
            ButtonCustomVariant::new(cx)
                .color(edge)
                .foreground(fg)
                .hover(hover)
                .active(active),
        )
        .bg(bg)
        .text_color(fg)
        .border_color(edge)
}

/// How a [`Button`] looks; each has a builder method of the same name.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ButtonKind {
    Primary,
    #[default]
    Secondary,
    Ghost,
    DangerGhost,
    Destructive,
    Link,
    Quiet,
    AccentGhost,
    Chip,
    PlainChip,
}

/// A button: 28 high, radius 6, 13/500, icon 15, padding 8.
///
/// - primary: `accent` with `on_accent` text
/// - secondary (the default): `panel`, `panel_hover` under the pointer
/// - ghost: text only, `panel` on hover, `panel_hover` pressed
/// - danger ghost: ghost with `red` text
/// - accent ghost: ghost with `accent` text, `selected` under the pointer ("Change on Buttons")
/// - destructive: solid `red` with `on_accent` text
/// - link: underlined `accent` text, no padding
/// - quiet: `muted_text` 13/400, `accent` under the pointer, no fill or padding, 18 high
/// - chip: a value that can be edited, 12 mono on `panel`, 20 high, radius 2, padding 6
/// - plain chip: the same with no fill or padding ("40 ms")
///
/// [`Button::icon_only`] is a 28x28 ghost with a 16 icon in `muted_text`.
#[derive(Clone, IntoElement)]
pub struct Button {
    id: ElementId,
    label: Option<SharedString>,
    kind: ButtonKind,
    icon: Option<IconName>,
    icon_color: Option<Hsla>,
    /// An 8 dot before the label ("Record").
    dot: Option<Hsla>,
    /// The icon is `yellow`: it writes to flash.
    flash: bool,
    toggled: bool,
    compact: bool,
    marked: bool,
    lights: bool,
    mono: bool,
    wide: bool,
    selected: bool,
    disabled: bool,
    loading: bool,
    tooltip: Option<SharedString>,
    on_click: Option<ClickHandler>,
}

impl Button {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            label: Some(label.into()),
            ..Self::bare(id.into())
        }
    }

    /// 28x28, ghost, 16 icon (the gear, the pin; undo and redo add [`Button::compact`]). Give it a
    /// `tooltip`: it is also the button's accessible name.
    pub fn icon_only(id: impl Into<ElementId>, icon: IconName) -> Self {
        Self {
            kind: ButtonKind::Ghost,
            icon: Some(icon),
            ..Self::bare(id.into())
        }
    }

    /// "Save to mouse": secondary with an amber icon, since it writes to flash.
    pub fn save_to_mouse(id: impl Into<ElementId>) -> Self {
        Self {
            icon: Some(IconName::Cpu),
            flash: true,
            ..Self::new(id, "Save to mouse")
        }
    }

    fn bare(id: ElementId) -> Self {
        Self {
            id,
            label: None,
            kind: ButtonKind::default(),
            icon: None,
            icon_color: None,
            dot: None,
            flash: false,
            toggled: false,
            compact: false,
            marked: false,
            lights: false,
            mono: false,
            wide: false,
            selected: false,
            disabled: false,
            loading: false,
            tooltip: None,
            on_click: None,
        }
    }

    pub(super) fn icon_tint(&self, p: &Palette) -> Option<Hsla> {
        self.icon_color.or_else(|| self.flash.then_some(p.yellow))
    }

    pub fn kind(mut self, kind: ButtonKind) -> Self {
        self.kind = kind;
        self
    }

    pub fn primary(mut self) -> Self {
        self.kind = ButtonKind::Primary;
        self
    }

    pub fn secondary(mut self) -> Self {
        self.kind = ButtonKind::Secondary;
        self
    }

    pub fn ghost(mut self) -> Self {
        self.kind = ButtonKind::Ghost;
        self
    }

    pub fn danger_ghost(mut self) -> Self {
        self.kind = ButtonKind::DangerGhost;
        self
    }

    pub fn destructive(mut self) -> Self {
        self.kind = ButtonKind::Destructive;
        self
    }

    pub fn link(mut self) -> Self {
        self.kind = ButtonKind::Link;
        self
    }

    pub fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }

    /// Tints the icon apart from the label.
    pub fn icon_color(mut self, color: Hsla) -> Self {
        self.icon_color = Some(color);
        self
    }

    pub fn dot(mut self, color: Hsla) -> Self {
        self.dot = Some(color);
        self
    }

    pub fn chip(mut self) -> Self {
        self.kind = ButtonKind::Chip;
        self
    }

    pub fn plain_chip(mut self) -> Self {
        self.kind = ButtonKind::PlainChip;
        self
    }

    /// Stays lit, `accent` on `selected`: the pin while pinned.
    pub fn toggled(mut self, toggled: bool) -> Self {
        self.toggled = toggled;
        self
    }

    /// An icon button in the title bar: 26x24, radius 4, `selected` on hover, like the window
    /// controls beside it.
    pub fn compact(mut self) -> Self {
        self.compact = true;
        self
    }

    /// An icon button selected like a rail button, `text` on `selected` with a 2 left edge in
    /// `accent`: the gear while Settings is open.
    pub fn marked(mut self, marked: bool) -> Self {
        self.marked = marked;
        self
    }

    pub fn accent_ghost(mut self) -> Self {
        self.kind = ButtonKind::AccentGhost;
        self
    }

    pub fn quiet(mut self) -> Self {
        self.kind = ButtonKind::Quiet;
        self
    }

    /// Padding 16: an empty state's primary action, a dialog's confirm.
    pub fn wide(mut self) -> Self {
        self.wide = true;
        self
    }

    /// The kind, for a wrapper that dresses its buttons by it.
    pub(super) fn is_primary(&self) -> bool {
        self.kind == ButtonKind::Primary
    }

    /// A 12 mono label ("reset" on a settings row).
    pub fn mono(mut self) -> Self {
        self.mono = true;
        self
    }

    /// An icon button whose icon turns `text` under the pointer: the gear.
    pub fn lights_on_hover(mut self) -> Self {
        self.lights = true;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// A spinner in the icon's place; the button doesn't click while it shows.
    pub fn loading(mut self, loading: bool) -> Self {
        self.loading = loading;
        self
    }

    /// One line of 12 mono; shown on a disabled button too.
    pub fn tooltip(mut self, tooltip: impl Into<SharedString>) -> Self {
        self.tooltip = Some(tooltip.into());
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }
}

/// So a button can open a [`super::Popover`]. It draws the same while open.
impl Selectable for Button {
    fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    fn is_selected(&self) -> bool {
        self.selected
    }
}

impl RenderOnce for Button {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        // gpui applies hover text colour after text and icons have taken theirs, so these
        // buttons remember the pointer themselves.
        let quiet = self.kind == ButtonKind::Quiet;
        let hover = (quiet || self.lights).then(|| {
            let id = ElementId::NamedChild(self.id.clone().into(), "hover".into());
            let hovered = window.use_keyed_state(id.clone(), cx, |_, _| false);
            (id, hovered)
        });
        let lit = !self.disabled && hover.as_ref().is_some_and(|(_, over)| *over.read(cx));
        let p = cx.palette();
        let tint = self.icon_tint(p);
        let none = transparent_black();
        let mut colors = match self.kind {
            ButtonKind::Primary => [p.accent, p.on_accent, p.accent_hover, p.accent_pressed],
            ButtonKind::Secondary => [p.panel, p.text, p.panel_hover, p.panel_hover],
            ButtonKind::Ghost => [none, p.text, p.panel, p.panel_hover],
            ButtonKind::DangerGhost => [none, p.red, p.panel, p.panel_hover],
            ButtonKind::Destructive => [p.red, p.on_accent, p.red_hover, p.red_pressed],
            ButtonKind::Link => [none, p.accent, none, none],
            ButtonKind::Quiet => [none, p.muted_text, none, none],
            ButtonKind::AccentGhost => [none, p.accent, p.selected, p.selected],
            ButtonKind::Chip => [p.panel, p.text, p.panel_hover, p.selected],
            ButtonKind::PlainChip => [none, p.text, p.panel, p.selected],
        };
        let chip = matches!(self.kind, ButtonKind::Chip | ButtonKind::PlainChip);
        let plain = self.kind == ButtonKind::PlainChip;
        let icon_only = self.label.is_none();
        // A disabled ghost has no fill to show it by, so its text dims further.
        if (icon_only || self.disabled) && matches!(self.kind, ButtonKind::Ghost) {
            colors[1] = p.muted_text;
        }
        if self.toggled {
            colors[0] = p.selected;
            colors[1] = p.accent;
        }
        if self.compact {
            [colors[2], colors[3]] = [p.selected, p.selected];
        }
        if lit && !self.marked && !self.toggled {
            colors[1] = if quiet { p.accent } else { p.text };
        }
        let mut edge = none;
        if self.marked {
            colors = [p.selected, p.text, p.selected, p.selected];
            edge = p.accent;
        }
        let (compact, marked) = (self.compact, self.marked);
        let icon = self.icon.filter(|_| !self.loading).map(|icon| {
            let icon = Icon::new(icon).size(px(if icon_only { 16. } else { 15. }));
            match tint {
                Some(color) => icon.color(color),
                None => icon,
            }
        });
        let name = self.label.clone().or_else(|| self.tooltip.clone());
        let mono = chip || self.mono;
        let label = self.label.map(|label| {
            div()
                .when(quiet || chip, |label| label.min_w_0().truncate())
                .text_size(px(13.))
                .line_height(px(18.))
                .font_weight(match quiet || chip {
                    true => FontWeight::NORMAL,
                    false => FontWeight::MEDIUM,
                })
                .when(mono, |label| {
                    label
                        .font_family(MONO_FONT)
                        .text_size(px(12.))
                        .line_height(px(16.))
                })
                .child(label)
        });
        let dot = self
            .dot
            .map(|color| div().size(px(8.)).mr(px(4.)).rounded_full().bg(color));
        let tooltip_id = ElementId::NamedChild(self.id.clone().into(), "tooltip".into());

        let button = bare(self.id, colors, edge, cx)
            .h(px(28.))
            .rounded(px(6.))
            .flex_none()
            .map(|b| match () {
                _ if compact => b.w(px(26.)).h(px(24.)).rounded(px(4.)).px_0(),
                _ if marked => b.w(px(28.)).rounded(px(4.)).px_0().border_l_2(),
                _ if icon_only => b.w(px(28.)).px_0(),
                _ if matches!(self.kind, ButtonKind::Link) => b.px_0().text_decoration_1(),
                // A long one ends in an ellipsis rather than running out of its row.
                _ if quiet => b.h(px(18.)).px_0().flex_shrink(1.).min_w_0(),
                _ if plain => b.h(px(20.)).rounded(px(2.)).px_0(),
                _ if chip => b.h(px(20.)).rounded(px(2.)).px(px(6.)),
                _ if self.wide => b.px(px(16.)),
                _ => b.px(px(8.)),
            })
            .disabled(self.disabled)
            .loading(self.loading)
            .selected(self.selected)
            .when(self_dim(self.disabled), |b| b.opacity(0.5))
            .when_some(name, |b, name| b.accessibility_label(name))
            .when_some(self.on_click, |b, on_click| {
                b.on_click(move |event, window, cx| on_click(event, window, cx))
            })
            .when(icon.is_some() || label.is_some(), |b| {
                b.child(
                    div()
                        .when(quiet, |row| row.min_w_0())
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .children(dot)
                        .children(icon)
                        .children(label),
                )
            });
        // The kit's tooltip can't be restyled, so ours sits on a wrapper.
        let button = match self.tooltip {
            Some(text) => div()
                .id(tooltip_id)
                .flex_none()
                .tooltip(mono_tooltip(text))
                .child(button)
                .into_any_element(),
            None => button.into_any_element(),
        };
        match hover {
            Some((id, hovered)) => div()
                .id(id)
                .map(|wrapper| match quiet {
                    true => wrapper.flex().min_w_0(),
                    false => wrapper.flex_none(),
                })
                .on_hover(move |over, _, cx| {
                    hovered.update(cx, |hovered, cx| {
                        *hovered = *over;
                        cx.notify();
                    });
                })
                .child(button)
                .into_any_element(),
            None => button,
        }
    }
}
