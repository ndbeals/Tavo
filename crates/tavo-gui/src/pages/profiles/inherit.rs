//! The inheritance view: the shown profile's settings by the profile each comes from, as a
//! grouped list or as a matrix of the chain.

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::super::profiles_vm::{Cascade, Group, Setting, cascade};
use super::ProfilesPage;
use crate::assets::MONO_FONT;
use crate::model::ProfileId;
use crate::theme::{ActivePalette as _, Palette};
use crate::widgets::{Button, Grid, GridSource, LayerCard, Segmented, Swatch, mono_tooltip, split};

const VIEWS: [&str; 2] = ["Grouped list", "Matrix"];
const FILTERS: [&str; 3] = ["All", "Set here", "Inherited"];

/// A list row, and what its second lines add to it.
const ROW: f32 = 28.;
const STAGES_LINE: f32 = 26.;
const REPLACED_LINE: f32 = 18.;
/// A card's title, and the gap between cards.
const TITLE: f32 = 28.;
const GAP: f32 = 12.;

/// The matrix's first columns, before anyone drags them.
const FINAL_WIDTH: f32 = 300.;
const LAYER_WIDTH: f32 = 180.;

/// What the view is showing, and the matrix's grid.
pub(super) struct Inheritance {
    matrix: bool,
    /// An index of [`FILTERS`].
    filter: usize,
    /// The profile whose settings the list lights up.
    highlight: Option<ProfileId>,
    grid: Grid<Matrix>,
}

impl Inheritance {
    pub(super) fn new(window: &mut Window, cx: &mut Context<ProfilesPage>) -> Self {
        let empty = Matrix {
            page: cx.entity().downgrade(),
            shown: Shown::default(),
        };
        Inheritance {
            matrix: false,
            filter: 0,
            highlight: None,
            grid: Grid::new(empty, window, cx),
        }
    }

    /// Another profile is shown: nothing of the last one stays lit.
    pub(super) fn forget(&mut self) {
        self.highlight = None;
    }
}

/// What both views draw from.
#[derive(Clone, Default)]
struct Shown {
    cascade: Cascade,
    /// The settings the filter keeps, as indices.
    kept: Vec<usize>,
    read_only: bool,
}

impl Shown {
    fn here(&self, setting: &Setting) -> bool {
        self.cascade.source(setting) == Some(0)
    }

    fn colour(&self, setting: &Setting, p: &Palette) -> Hsla {
        let source = self.cascade.source(setting);
        source.map_or(p.muted_text, |depth| p.chain(depth))
    }

    fn name(&self, setting: &Setting) -> String {
        match self.cascade.source(setting) {
            Some(depth) => self.cascade.layers[depth].name.clone(),
            None => setting.row.from.to_string(),
        }
    }

    /// The value in its source's colour, saying whose it is under the pointer.
    fn value(&self, i: usize, p: &Palette) -> impl IntoElement + use<> {
        let setting = &self.cascade.settings[i];
        div()
            .id(("value", i))
            .min_w_0()
            .truncate()
            .text_color(self.colour(setting, p))
            .tooltip(mono_tooltip(format!("From {}", self.name(setting))))
            .child(setting.row.value.clone())
    }

    /// "Label · value", the setting's accessible name.
    fn text(&self, i: usize) -> SharedString {
        let row = &self.cascade.settings[i].row;
        match row.value.is_empty() {
            true => row.label.clone().into(),
            false => format!("{} · {}", row.label, row.value).into(),
        }
    }

    /// "reset" for what is set here, an override for what is inherited. Reset ids count the
    /// settings set here, override ids all of them.
    fn action(&self, i: usize, label: &'static str, page: &WeakEntity<ProfilesPage>) -> Button {
        let setting = &self.cascade.settings[i];
        let here = self.here(setting);
        let (id, label, settings) = match here {
            true => {
                let before = self.cascade.settings[..i].iter();
                let nth = before.filter(|s| self.here(s)).count();
                (("reset", nth), "reset", setting.row.reset.clone())
            }
            false => (("override", i), label, setting.row.set.clone()),
        };
        // A value from outside the chain would stay on top of an override.
        let outside = self.cascade.source(setting).is_none();
        let (page, mouse) = (page.clone(), setting.row.mouse.clone());
        Button::new(id, label)
            .quiet()
            .mono()
            .disabled(self.read_only || outside)
            .on_click(move |_, window, cx| {
                let (mouse, settings) = (mouse.clone(), settings.clone());
                let _ = page.update(cx, |page, cx| {
                    page.change_row(mouse, settings, window, cx);
                });
            })
    }
}

impl ProfilesPage {
    fn shown_settings(&self, cx: &App) -> Shown {
        let Some((summary, _)) = self.shown(cx) else {
            return Shown::default();
        };
        let profiles = self.profiles(cx);
        let cascade = profiles.and_then(|p| cascade(p, &summary.id));
        let cascade = cascade.unwrap_or_default();
        let filter = self.inherit.filter;
        let kept = (0..cascade.settings.len()).filter(|&i| {
            let here = cascade.source(&cascade.settings[i]) == Some(0);
            match filter {
                1 => here,
                2 => !here,
                _ => true,
            }
        });
        let session = self.session.read(cx);
        let read_only = super::page_state(session.state(), None, &summary.id).read_only;
        Shown {
            kept: kept.collect(),
            cascade,
            read_only,
        }
    }

    /// Gives the matrix what the page shows now.
    pub(super) fn fill_matrix(&mut self, cx: &mut Context<Self>) {
        let matrix = Matrix {
            page: cx.entity().downgrade(),
            shown: self.shown_settings(cx),
        };
        self.inherit.grid.set(matrix, cx);
    }

    #[cfg(any(test, feature = "fake"))]
    pub(crate) fn show_inheritance(
        &mut self,
        matrix: bool,
        highlight: Option<ProfileId>,
        cx: &mut Context<Self>,
    ) {
        self.inherit.matrix = matrix;
        self.inherit.highlight = highlight;
        cx.notify();
    }

    /// The switcher and the filter, then the list or the matrix.
    pub(super) fn inheritance(
        &self,
        narrow: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let p = cx.palette().clone();
        let labels = |all: &[&'static str]| -> Vec<SharedString> {
            all.iter().map(|&label| label.into()).collect()
        };
        let page = cx.entity().downgrade();
        let views = Segmented::new("inherit-view", &labels(&VIEWS), self.inherit.matrix.into())
            .on_change(move |ix, _, cx| {
                let _ = page.update(cx, |page, cx| {
                    page.inherit.matrix = ix == 1;
                    cx.notify();
                });
            });
        let page = cx.entity().downgrade();
        let filter = Segmented::new("inherit-filter", &labels(&FILTERS), self.inherit.filter)
            .on_change(move |ix, _, cx| {
                let _ = page.update(cx, |page, cx| {
                    page.inherit.filter = ix;
                    page.fill_matrix(cx);
                    cx.notify();
                });
            });
        let shown = self.shown_settings(cx);
        let (views, filter) = (
            views.disabled(shown.read_only),
            filter.disabled(shown.read_only),
        );
        let body = match self.inherit.matrix {
            true => div()
                .id("matrix")
                .test_support()
                .child(self.inherit.grid.element(cx))
                .into_any_element(),
            false => self.grouped(&shown, narrow, cx).into_any_element(),
        };
        let nothing = shown.kept.is_empty().then(|| {
            let none = match self.inherit.filter {
                1 => "Nothing of its own.",
                _ => "Nothing inherited.",
            };
            div().text_color(p.muted_text).child(none)
        });
        div()
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(8.))
            .pt(px(12.))
            .border_t_1()
            .border_color(p.border)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .child(views)
                    .child(filter),
            )
            .child(body)
            .children(nothing)
    }

    /// The chain as cards, then a card of settings per group.
    fn grouped(
        &self,
        shown: &Shown,
        narrow: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let p = cx.palette().clone();
        let layers = &shown.cascade.layers;
        // A highlight the chain no longer has would dim every row.
        let lit = self.inherit.highlight.as_ref();
        let lit = lit.filter(|id| layers.iter().any(|l| l.id == **id));
        let mut cards = Vec::new();
        for (depth, layer) in layers.iter().enumerate() {
            if depth > 0 {
                // From parent to child.
                cards.push(div().text_color(p.muted_text).child("←").into_any_element());
            }
            let verb = if depth == 0 { "sets" } else { "gives" };
            let label = format!("{} · {verb} {}", layer.name, layer.gives);
            let (id, on) = (layer.id.clone(), lit == Some(&layer.id));
            let card = LayerCard::new(("layer", depth), label, p.chain(depth))
                .selected(on)
                .disabled(shown.read_only)
                .on_click(cx.listener(move |page, _, _, cx| {
                    page.inherit.highlight = (!on).then(|| id.clone());
                    cx.notify();
                }));
            let card = div().flex_1().flex().flex_col().min_w(px(150.)).child(card);
            cards.push(card.into_any_element());
        }

        let column = |groups: [Group; 2], cx: &mut Context<Self>| {
            let mut height = 0.;
            let mut found = Vec::new();
            for group in groups {
                let kept: Vec<usize> = (shown.kept.iter().copied())
                    .filter(|&i| shown.cascade.settings[i].row.group == group)
                    .collect();
                if kept.is_empty() {
                    continue;
                }
                let gap = if found.is_empty() { 0. } else { GAP };
                // The title, its line and the card's own two.
                height += gap + TITLE + 3.;
                let mut card = div()
                    .flex_none()
                    .flex()
                    .flex_col()
                    .border_1()
                    .border_color(p.border)
                    .rounded(px(6.))
                    .bg(p.frame)
                    .child(
                        div()
                            .h(px(TITLE + 1.))
                            .px(px(10.))
                            .flex()
                            .items_center()
                            .border_b_1()
                            .border_color(p.border)
                            .child(super::section_label(group.title(), cx)),
                    );
                for i in kept {
                    let (row, h) = self.row(shown, i, lit, cx);
                    height += h;
                    card = card.child(row);
                }
                found.push(card);
            }
            let column = div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(GAP))
                .min_w_0()
                .children(found);
            (column, height)
        };
        let (left, left_height) = column([Group::Buttons, Group::GShift], cx);
        let (right, right_height) = column([Group::Dpi, Group::Lighting], cx);
        let both = left_height > 0. && right_height > 0.;
        let columns = match both && !narrow {
            // The split fills a height, so it is given the taller column's.
            true => div()
                .flex_none()
                .h(px(left_height.max(right_height)))
                .child(split(
                    "inherit-columns",
                    px(380.),
                    px(240.)..px(620.),
                    left.pr(px(6.)),
                    right.pl(px(6.)),
                )),
            false => div()
                .flex_none()
                .flex()
                .flex_col()
                .gap(px(GAP))
                .child(left)
                .child(right),
        };
        div()
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.))
                    .children(cards),
            )
            .child(columns)
    }

    /// One setting of the list, and how high it is.
    fn row(
        &self,
        shown: &Shown,
        i: usize,
        lit: Option<&ProfileId>,
        cx: &mut Context<Self>,
    ) -> (AnyElement, f32) {
        let p = cx.palette().clone();
        let setting = &shown.cascade.settings[i];
        let here = shown.here(setting);
        let colour = shown.colour(setting, &p);
        let on = lit == Some(&setting.row.from);
        let dim = lit.is_some() && !on;
        let stages = setting.row.label == "DPI stages";
        let replaced = shown.cascade.replaced(setting).filter(|_| here);
        let mut height = ROW;

        let action = shown.action(i, "Override here", &cx.entity().downgrade());
        let action = div().flex_none().child(action);
        let name = div()
            .id(("change", i))
            .test_support()
            .role(Role::Label)
            .aria_label(shown.text(i))
            .flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap(px(8.))
            .child(div().flex_none().child(setting.row.label.clone()))
            .children(
                (setting.row.swatch).map(|rgb| Swatch::new(("setting-swatch", i), rgb).small()),
            )
            .when(!stages, |name| {
                name.child(
                    div()
                        .min_w_0()
                        .font_family(MONO_FONT)
                        .text_size(px(12.))
                        .child(shown.value(i, &p)),
                )
            });
        let first = div()
            .h(px(ROW - 1.))
            .flex()
            .items_center()
            .gap(px(8.))
            .child(name)
            .child(action)
            .child(
                div()
                    .flex_none()
                    .font_family(MONO_FONT)
                    .text_size(px(12.))
                    .text_color(colour)
                    .child(shown.name(setting)),
            );
        let pills = stages.then(|| {
            height += STAGES_LINE;
            let default = shown
                .cascade
                .settings
                .iter()
                .find(|s| s.row.label == "Default DPI" && s.row.mouse == setting.row.mouse);
            let default = default.and_then(|s| s.row.value.strip_prefix("stage "));
            let default = default.and_then(|n| n.parse::<usize>().ok());
            let pills = setting.row.value.split(" / ").enumerate().map(|(n, dpi)| {
                div()
                    .px(px(6.))
                    .h(px(20.))
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .border_1()
                    .border_color(if default == Some(n + 1) {
                        colour
                    } else {
                        p.border
                    })
                    .rounded(px(4.))
                    .when(default == Some(n + 1), |pill| {
                        pill.child(div().size(px(6.)).rounded_full().bg(colour))
                    })
                    .child(dpi.to_owned())
            });
            div()
                .id(("value", i))
                .h(px(STAGES_LINE))
                .flex()
                .items_center()
                .gap(px(4.))
                .overflow_hidden()
                .font_family(MONO_FONT)
                .text_size(px(12.))
                .text_color(colour)
                .tooltip(mono_tooltip(format!("From {}", shown.name(setting))))
                .children(pills)
        });
        let replaced = replaced.map(|(depth, value)| {
            height += REPLACED_LINE;
            div()
                .h(px(REPLACED_LINE))
                .flex()
                .gap(px(4.))
                .overflow_hidden()
                .font_family(MONO_FONT)
                .text_size(px(12.))
                .line_height(px(16.))
                .text_color(p.muted_text)
                .child(format!("replaces {}:", shown.cascade.layers[depth].name))
                .child(div().line_through().child(value.to_owned()))
        });
        let row = div()
            .relative()
            .flex_none()
            .h(px(height))
            .px(px(10.))
            .flex()
            .flex_col()
            .border_t_1()
            .border_color(p.border)
            .when(here, |row| {
                row.child(
                    div()
                        .absolute()
                        .left_0()
                        .top_0()
                        .bottom_0()
                        .w(px(2.))
                        .bg(colour),
                )
            })
            .when(on, |row| {
                row.bg(colour.opacity(0.14)).child(
                    div()
                        .id(("lit", i))
                        .test_support()
                        .absolute()
                        .left_0()
                        .top_0()
                        .bottom_0()
                        .w(px(2.))
                        .bg(colour),
                )
            })
            .when(dim, |row| row.opacity(0.4))
            .child(first)
            .children(pills)
            .children(replaced);
        (row.into_any_element(), height)
    }
}

/// A matrix row: a group's title, or a setting.
#[derive(Clone, Copy)]
enum Line {
    Title(Group),
    Setting(usize),
}

fn lines(shown: &Shown) -> Vec<Line> {
    let mut lines = Vec::new();
    for group in Group::ALL {
        let mut kept = (shown.kept.iter().copied())
            .filter(|&i| shown.cascade.settings[i].row.group == group)
            .peekable();
        if kept.peek().is_some() {
            lines.push(Line::Title(group));
            lines.extend(kept.map(Line::Setting));
        }
    }
    lines
}

/// The matrix: "Final", then a column per profile of the chain, the shown one first.
struct Matrix {
    page: WeakEntity<ProfilesPage>,
    shown: Shown,
}

impl GridSource for Matrix {
    fn columns(&self) -> Vec<(String, String)> {
        let layers = self.shown.cascade.layers.iter();
        let layers = layers.map(|l| (l.id.to_string(), l.name.clone()));
        std::iter::once((String::new(), "FINAL".to_owned()))
            .chain(layers)
            .collect()
    }

    fn width(&self, column: usize) -> Pixels {
        px(if column == 0 {
            FINAL_WIDTH
        } else {
            LAYER_WIDTH
        })
    }

    fn rows(&self) -> usize {
        lines(&self.shown).len()
    }

    fn head(&self, column: usize, cx: &mut App) -> AnyElement {
        let p = cx.palette();
        let Some(depth) = column.checked_sub(1) else {
            return div().w_full().child("FINAL").into_any_element();
        };
        let colour = p.chain(depth);
        let layers = &self.shown.cascade.layers;
        let name = layers.get(depth).map(|l| l.name.clone());
        div()
            .w_full()
            .flex()
            .items_center()
            .gap(px(6.))
            .text_color(colour)
            .child(div().size(px(8.)).flex_none().rounded_full().bg(colour))
            .child(div().flex_1().min_w_0().truncate().children(name))
            // From the parent on the right to this child.
            .when(depth + 1 < layers.len(), |head| {
                head.child(div().flex_none().text_color(p.muted_text).child("←"))
            })
            .into_any_element()
    }

    fn cell(&self, row: usize, column: usize, cx: &mut App) -> AnyElement {
        let p = cx.palette().clone();
        let cell = div().w_full().flex().items_center().gap(px(8.));
        let i = match lines(&self.shown).get(row) {
            Some(&Line::Setting(i)) => i,
            Some(&Line::Title(group)) if column == 0 => {
                let title = super::section_label(group.title(), cx);
                return cell.child(title).into_any_element();
            }
            _ => return cell.into_any_element(),
        };
        let setting = &self.shown.cascade.settings[i];
        let Some(depth) = column.checked_sub(1) else {
            // The cell has the accessible name (see `label`).
            let name = div()
                .flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .justify_between()
                .gap(px(8.))
                .child(div().flex_none().child(setting.row.label.clone()))
                .child(self.shown.value(i, &p));
            let action = self.shown.action(i, "override", &self.page);
            let action = div().flex_none().child(action);
            return cell.child(name).child(action).into_any_element();
        };
        let Some(value) = setting.own.get(depth).cloned().flatten() else {
            return cell.into_any_element();
        };
        let counts = self.shown.cascade.source(setting) == Some(depth);
        let name = self.shown.cascade.layers[depth].name.clone();
        cell.child(
            div()
                .id(("own", row * 64 + depth))
                .min_w_0()
                .truncate()
                .map(|text| match counts {
                    true => text.text_color(p.chain(depth)),
                    false => text.text_color(p.muted_text).line_through(),
                })
                .tooltip(mono_tooltip(format!("From {name}")))
                .child(value),
        )
        .into_any_element()
    }

    fn label(&self, row: usize, column: usize) -> Option<SharedString> {
        let Some(&Line::Setting(i)) = lines(&self.shown).get(row) else {
            return None;
        };
        match column.checked_sub(1) {
            None => Some(self.shown.text(i)),
            Some(depth) => {
                let own = self.shown.cascade.settings[i].own.get(depth)?;
                own.clone().map(SharedString::from)
            }
        }
    }
}
