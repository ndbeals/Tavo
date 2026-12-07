//! The DPI & Report rate page: the stages on a scale and in a list, the DPI-shift line and the
//! report rate.

use std::collections::BTreeMap;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::dpi_vm::{
    MAX_STAGES, StageRow, accept_dpi, delete_settings, dpi_at, drag_settings, new_stage,
    scale_position, shift_line, stage_rows,
};
use super::header::{
    asleep_hint, page_header, page_state, read_only_banner, read_only_body, save_button,
};
use crate::assets::MONO_FONT;
use crate::model::{ProfileId, inheritance, model_key, name_of};
use crate::protocol::{
    DeviceKind, DeviceState, Edit, MouseSetting, Presence, ProfileDetail, Profiles, Request,
};
use crate::session::Session;
use crate::theme::ActivePalette as _;
use crate::widgets::{
    Button, DpiScale, IconName, InputEvent, InputState, ListRow, NumberField, Radio, ScaleDot,
    ScaleState, Segmented, Tag, TagKind,
};

/// Below this window width the right column goes under the stages, which would otherwise be too
/// narrow for a row.
const STACK_BELOW: f32 = 1140.;

/// "Change on Buttons" was clicked.
pub struct OpenButtons;

/// Where an edit goes. A field keeps the one it was filled for.
#[derive(Clone, PartialEq)]
struct Target {
    profile: ProfileId,
    /// The mouse's model key.
    mouse: String,
}

/// A delete or add rewrites stages from what the rows hold.
#[derive(Clone, Copy)]
enum Waiting {
    Delete(u8),
    Add,
    /// A stage dragged to this DPI.
    Drag(u8, u16),
}

/// One stage's input. Kept once made, so a switch of profile never takes a field being typed in.
struct Field {
    input: Entity<InputState>,
    /// What it was filled with, and where an edit of it goes.
    filled: Option<(Target, String)>,
    _events: Subscription,
}

pub struct DpiPage {
    session: Entity<Session>,
    /// By stage number.
    fields: BTreeMap<u8, Field>,
    /// Changes sent and not yet answered: until then the daemon's news is older than the fields.
    unanswered: u32,
    /// Asked while a change was out: it runs once the rows are current again.
    waiting: Option<(Target, Waiting)>,
    /// The scale's width and the dot being dragged.
    scale: Entity<ScaleState>,
    _session: Subscription,
    _scale: Subscription,
}

impl EventEmitter<OpenButtons> for DpiPage {}

impl DpiPage {
    pub fn new(session: Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let observer = cx.observe_in(&session, window, |this, _, window, cx| {
            this.sync(window, cx);
            cx.notify();
        });
        let scale = cx.new(|_| ScaleState::default());
        let scale_seen = cx.observe(&scale, |_, _, cx| cx.notify());
        let mut page = DpiPage {
            session,
            fields: BTreeMap::new(),
            unanswered: 0,
            waiting: None,
            scale,
            _session: observer,
            _scale: scale_seen,
        };
        page.sync(window, cx);
        page
    }

    /// The active profile in full and the selected mouse, once both are known.
    fn shown<'a>(
        &self,
        cx: &'a App,
    ) -> Option<(Target, &'a Profiles, &'a ProfileDetail, &'a DeviceState)> {
        let session = self.session.read(cx);
        let device = session.selected_device()?;
        if device.kind != DeviceKind::Mouse {
            return None;
        }
        let profiles = session.state().profiles.as_ref()?;
        let detail = profiles.details.get(&profiles.active.id)?;
        let target = Target {
            profile: profiles.active.id.clone(),
            mouse: model_key(&device.info.name),
        };
        Some((target, profiles, detail, device))
    }

    fn rows(&self, cx: &App) -> Option<(Target, Vec<StageRow>)> {
        let (target, _, detail, device) = self.shown(cx)?;
        // An asleep mouse's DPI is old news.
        let current = device
            .dpi
            .filter(|_| device.presence == Presence::Connected);
        let m = detail.reply.resolved.mice.get(&target.mouse);
        let rows = m.map_or_else(Vec::new, |m| stage_rows(m, &target.profile, current));
        Some((target, rows))
    }

    /// Whether the field holds something typed and not yet sent.
    fn typing(field: &Field, window: &Window, cx: &App) -> bool {
        let input = field.input.read(cx);
        (field.filled.as_ref()).is_some_and(|(_, text)| input.value() != text.as_str())
            && input.focus_handle(cx).is_focused(window)
    }

    /// Puts each field on its stage of the active profile. A field being typed in is left alone,
    /// target and all.
    fn sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((target, rows)) = self.rows(cx) else {
            return;
        };
        for row in &rows {
            let stage = row.stage;
            self.fields.entry(stage).or_insert_with(|| {
                let input = cx.new(|cx| InputState::new(window, cx));
                // Typed values go out on Enter or blur, never per keystroke.
                let events = cx.subscribe_in(&input, window, move |this, _, event, window, cx| {
                    if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                        this.commit(stage, window, cx);
                    }
                });
                Field {
                    input,
                    filled: None,
                    _events: events,
                }
            });
        }
        let waiting = self.unanswered > 0;
        for (stage, field) in &mut self.fields {
            let ahead = waiting && (field.filled.as_ref()).is_some_and(|(of, _)| *of == target);
            if ahead || Self::typing(field, window, cx) {
                continue;
            }
            let row = rows.iter().find(|r| r.stage == *stage);
            let wanted = row.map(|r| (target.clone(), r.dpi.to_string()));
            if field.filled != wanted {
                let text = wanted.as_ref().map_or_else(String::new, |w| w.1.clone());
                field
                    .input
                    .update(cx, |input, cx| input.set_value(text, window, cx));
                field.filled = wanted;
            }
        }
    }

    /// Sends what was typed into a stage, if it changed and means something, and returns it;
    /// otherwise puts the old value back.
    fn commit(
        &mut self,
        stage: u8,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<(Target, u16)> {
        let field = self.fields.get_mut(&stage)?;
        let (target, text) = field.filled.clone()?;
        let typed = field.input.read(cx).value();
        if typed == text.as_str() {
            // A switch of profile may have passed it by while it was being typed in.
            if self.shown(cx).is_some_and(|(shown, ..)| shown != target) {
                self.sync(window, cx);
            }
            return None;
        }
        let devices = &self.session.read(cx).state().devices;
        let mouse = devices
            .iter()
            .find(|d| model_key(&d.info.name) == target.mouse);
        let caps = mouse.and_then(|d| d.info.capabilities.dpi.as_ref());
        let dpi = caps.and_then(|caps| accept_dpi(&typed, caps));
        let dpi = dpi.filter(|dpi| dpi.to_string() != text);
        let new = dpi.map_or(text, |dpi| dpi.to_string());
        field
            .input
            .update(cx, |input, cx| input.set_value(new.clone(), window, cx));
        field.filled = Some((target.clone(), new));
        let Some(dpi) = dpi else {
            self.sync(window, cx);
            return None;
        };
        let setting = MouseSetting::DpiStage {
            stage,
            dpi: Some(dpi),
        };
        self.send(target.clone(), vec![setting], window, cx);
        Some((target, dpi))
    }

    /// Not every click moves the focus, so what was typed goes out before a click does its own.
    fn commit_all(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<(u8, Target, u16)> {
        let stages: Vec<u8> = self.fields.keys().copied().collect();
        let sent = stages.into_iter().filter_map(|stage| {
            let (target, dpi) = self.commit(stage, window, cx)?;
            Some((stage, target, dpi))
        });
        sent.collect()
    }

    fn set_default(&mut self, stage: u8, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_all(window, cx);
        let Some((target, rows)) = self.rows(cx) else {
            return;
        };
        if rows.iter().any(|r| r.stage == stage && !r.default) {
            let setting = MouseSetting::DefaultStage(Some(stage));
            self.send(target, vec![setting], window, cx);
        }
    }

    /// Keeps `what` for later if a change is still out.
    fn wait(&mut self, what: Waiting, cx: &App) -> bool {
        if self.unanswered == 0 {
            return false;
        }
        self.waiting = self.shown(cx).map(|(target, ..)| (target, what));
        true
    }

    fn delete(&mut self, stage: u8, window: &mut Window, cx: &mut Context<Self>) {
        if self.wait(Waiting::Delete(stage), cx) {
            return;
        }
        let Some((target, mut rows)) = self.rows(cx) else {
            return;
        };
        // What was being typed into this stage goes with it, or leaving the field would send it.
        if let Some(field) = self.fields.get_mut(&stage)
            && (field.filled.as_ref()).is_some_and(|(of, _)| *of == target)
        {
            field.filled = None;
        }
        // A delete may move the stages below, with what was just typed into them.
        for (stage, of, dpi) in self.commit_all(window, cx) {
            let row = rows.iter_mut().find(|r| r.stage == stage);
            if let Some(row) = row.filter(|_| of == target) {
                row.dpi = dpi;
            }
        }
        let settings = delete_settings(&rows, stage);
        self.send(target, settings, window, cx);
    }

    /// A stage dragged to `dpi`: the stages swap places as needed to stay in DPI order.
    fn drag(&mut self, stage: u8, dpi: u16, window: &mut Window, cx: &mut Context<Self>) {
        if self.wait(Waiting::Drag(stage, dpi), cx) {
            return;
        }
        let Some((target, mut rows)) = self.rows(cx) else {
            return;
        };
        // What was just typed into a stage counts as its DPI.
        for (stage, of, dpi) in self.commit_all(window, cx) {
            let row = rows.iter_mut().find(|r| r.stage == stage);
            if let Some(row) = row.filter(|_| of == target) {
                row.dpi = dpi;
            }
        }
        let settings = drag_settings(&rows, stage, dpi);
        if !settings.is_empty() {
            self.send(target, settings, window, cx);
        }
    }

    fn add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.wait(Waiting::Add, cx) {
            return;
        }
        self.commit_all(window, cx);
        let Some((target, rows)) = self.rows(cx) else {
            return;
        };
        let device = self.session.read(cx).selected_device();
        let caps = device.and_then(|d| d.info.capabilities.dpi.as_ref());
        if let Some(setting) = caps.and_then(|caps| new_stage(&rows, caps)) {
            self.send(target, vec![setting], window, cx);
        }
    }

    /// Sets the report rate in the shown profile; `None` inherits it again.
    fn set_rate(&mut self, hz: Option<u16>, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_all(window, cx);
        let Some((target, ..)) = self.shown(cx) else {
            return;
        };
        self.send(target, vec![MouseSetting::ReportRate(hz)], window, cx);
    }

    fn open_buttons(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_all(window, cx);
        cx.emit(OpenButtons);
    }

    fn focus_stage(&mut self, stage: u8, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(field) = self.fields.get(&stage) {
            field.input.update(cx, |input, cx| input.focus(window, cx));
        }
    }

    fn send(
        &mut self,
        target: Target,
        settings: Vec<MouseSetting>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let change = Edit::SetMouse {
            profile: target.profile,
            mouse: target.mouse,
            settings,
        };
        let reply = self
            .session
            .update(cx, |session, cx| session.request(Request::Edit(change), cx));
        self.unanswered += 1;
        // A refused change leaves a field showing what was typed, so fill again once all are
        // answered.
        cx.spawn_in(window, async move |this, cx| {
            let _ = reply.await;
            this.update_in(cx, |this, window, cx| {
                this.unanswered -= 1;
                this.sync(window, cx);
                let next = this.waiting.take_if(|_| this.unanswered == 0);
                // Not if the page has moved to another profile or mouse.
                if let Some((of, what)) = next
                    && this.shown(cx).is_some_and(|(target, ..)| target == of)
                {
                    match what {
                        Waiting::Delete(stage) => this.delete(stage, window, cx),
                        Waiting::Add => this.add(window, cx),
                        Waiting::Drag(stage, dpi) => this.drag(stage, dpi, window, cx),
                    }
                }
                cx.notify();
            })
        })
        .detach();
    }

    /// The stages: where they come from, the scale, a row each and "+ Add stage".
    fn stages(&self, read_only: bool, window: &Window, cx: &mut Context<Self>) -> Option<Div> {
        let p = cx.palette().clone();
        let (target, rows) = self.rows(cx)?;
        let (_, profiles, detail, _) = self.shown(cx)?;
        let m = detail.reply.resolved.mice.get(&target.mouse);
        let default = m.and_then(|m| m.default_stage.as_ref());
        let here =
            rows.iter().any(|r| r.set_here) || default.is_some_and(|d| d.from == target.profile);
        let from = m.and_then(|m| m.stages.values().next()).map(|s| &s.from);
        let source = match (here, from) {
            (true, _) => Some((TagKind::SetIn, "Set in", &target.profile)),
            (false, Some(from)) => Some((TagKind::InheritedFrom, "Inherited from", from)),
            (false, None) => None,
        };
        let source = source.map(|(kind, words, id)| {
            Tag::new(kind, format!("{words} {}", name_of(&profiles.list, id)))
        });

        let caps = self.session.read(cx).selected_device();
        let caps = caps.and_then(|d| d.info.capabilities.dpi.clone());
        let held = self.scale.read(cx).drag;
        let dots = rows.iter().map(|row| {
            // The dot being dragged shows the DPI it would be let go at.
            let dragged = held.filter(|(stage, _)| *stage == row.stage);
            let dpi = (dragged.zip(caps.as_ref())).and_then(|((_, at), caps)| dpi_at(at, caps));
            let dpi = dpi.unwrap_or(row.dpi);
            ScaleDot {
                stage: row.stage,
                dpi,
                position: scale_position(dpi),
                default: row.default,
                active: row.active,
            }
        });
        let page = cx.weak_entity();
        let dropped = page.clone();
        let scale = DpiScale::new(dots.collect(), &self.scale).when(!read_only, |scale| {
            scale
                .on_click(move |stage, window, cx| {
                    // The window is closing if the page is gone.
                    let _ = page.update(cx, |page, cx| page.focus_stage(stage, window, cx));
                })
                .on_drag(move |stage, at, window, cx| {
                    let Some(dpi) = caps.as_ref().and_then(|caps| dpi_at(at, caps)) else {
                        return;
                    };
                    let _ = dropped.update(cx, |page, cx| page.drag(stage, dpi, window, cx));
                })
        });

        // A stage the shown profile lacks stays while it is typed in, or its value would be lost.
        let kept = self.fields.iter().filter(|(stage, field)| {
            Self::typing(field, window, cx) && !rows.iter().any(|r| r.stage == **stage)
        });
        let mut lines: Vec<(u8, Option<StageRow>)> =
            rows.iter().map(|r| (r.stage, Some(*r))).collect();
        lines.extend(kept.map(|(&stage, _)| (stage, None)));
        lines.sort_by_key(|line| line.0);

        let list = lines
            .into_iter()
            .enumerate()
            .filter_map(|(ix, (stage, row))| {
                let field = self.fields.get(&stage)?;
                let n = usize::from(stage);
                let input = div()
                    .id(("dpi-input", n))
                    .test_support()
                    .flex_none()
                    .w(px(124.))
                    .child(
                        NumberField::new(&field.input)
                            .unit("DPI")
                            .disabled(read_only),
                    );
                let number = div()
                    .w(px(16.))
                    .flex_none()
                    .flex()
                    .justify_center()
                    .font_family(MONO_FONT)
                    .text_size(px(12.))
                    .text_color(p.muted_text)
                    .child(stage.to_string());
                let controls = row.map(|row| {
                    let radio = Radio::new(("dpi-default", n), row.default)
                        .label("Default")
                        .disabled(read_only)
                        .on_change({
                            let page = cx.weak_entity();
                            move |_, window, cx| {
                                let _ =
                                    page.update(cx, |page, cx| page.set_default(stage, window, cx));
                            }
                        });
                    let delete = Button::icon_only(("dpi-delete", n), IconName::Trash)
                        .tooltip(format!("Delete stage {stage}"))
                        .disabled(read_only || !row.set_here)
                        .on_click(
                            cx.listener(move |page, _, window, cx| page.delete(stage, window, cx)),
                        );
                    div()
                        .flex_1()
                        .flex()
                        .items_center()
                        .gap(px(12.))
                        .child(div().ml(px(8.)).child(radio))
                        .children(
                            row.active
                                .then(|| Tag::new(TagKind::ActiveNow, "Active now")),
                        )
                        .child(div().ml_auto().child(delete))
                });
                let line = ListRow::new(("dpi-stage", n))
                    .h(px(32.))
                    .when(ix > 0, |line| line.border_t_1().border_color(p.border))
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .items_center()
                            .gap(px(12.))
                            .child(number)
                            .child(input)
                            .children(controls),
                    );
                Some(line)
            });
        let list: Vec<_> = list.collect();

        let add = Button::new("dpi-add", "+ Add stage")
            .ghost()
            .disabled(read_only || rows.len() >= MAX_STAGES)
            .on_click(cx.listener(|page, _, window, cx| page.add(window, cx)));
        let count = div()
            .font_family(MONO_FONT)
            .text_size(px(12.))
            .text_color(p.muted_text)
            .child(format!("{} of {MAX_STAGES} stages", rows.len()));

        let stages = div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(group_title("DPI STAGES", source, cx))
            .child(scale)
            .when(!list.is_empty(), |stages| {
                stages.child(
                    div()
                        .flex()
                        .flex_col()
                        .border_1()
                        .border_color(p.border)
                        .rounded(px(6.))
                        .overflow_hidden()
                        .bg(p.frame.opacity(0.4))
                        .children(list),
                )
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(add)
                    .child(count),
            );
        Some(stages)
    }

    /// The DPI-shift line and the report rate.
    fn side(&self, read_only: bool, cx: &mut Context<Self>) -> Option<Div> {
        let p = cx.palette().clone();
        let (target, profiles, detail, device) = self.shown(cx)?;
        let m = detail.reply.resolved.mice.get(&target.mouse);
        let shift = shift_line(m);
        let rate = m.and_then(|m| m.report_rate.as_ref());
        let rate = rate.map(|r| (r.value, r.from.clone()));
        let rates = device.info.capabilities.report_rates_hz.clone();
        let here = rate
            .as_ref()
            .is_some_and(|(_, from)| *from == target.profile);
        let inherited = rate.as_ref().filter(|_| !here);
        let name = |id: &ProfileId| name_of(&profiles.list, id);
        let profile = name(&target.profile);
        let source = rate.as_ref().map(|(_, from)| match here {
            true => Tag::new(TagKind::SetIn, format!("Set in {profile}")),
            false => Tag::new(
                TagKind::InheritedFrom,
                format!("Inherited from {}", name(from)),
            ),
        });

        let selected = (rate.as_ref()).and_then(|(hz, _)| rates.iter().position(|r| r == hz));
        let labels: Vec<SharedString> = (rates.iter().enumerate())
            .map(|(ix, hz)| match Some(ix) == selected {
                true => format!("{hz} Hz").into(),
                false => hz.to_string().into(),
            })
            .collect();
        let segmented = Segmented::new("report-rate", &labels, selected.unwrap_or(usize::MAX))
            .mono()
            .muted(inherited.is_some())
            .disabled(read_only)
            .on_change({
                let page = cx.weak_entity();
                move |ix, window, cx| {
                    let hz = rates.get(ix).copied();
                    // A click on the one that is on already has nothing to say.
                    if Some(ix) != selected {
                        let _ = page.update(cx, |page, cx| page.set_rate(hz, window, cx));
                    }
                }
            });
        // Override what is inherited, or go back to it; `default` has nothing above it.
        let link = match inherited {
            Some(&(hz, _)) => Some(("rate-override", format!("Override in {profile}"), Some(hz))),
            None if here && target.profile != ProfileId::default_id() => {
                Some(("rate-reset", "Reset to inherited".to_string(), None))
            }
            None => None,
        };
        let link = link.map(|(id, label, hz)| {
            Button::new(id, label)
                .accent_ghost()
                .disabled(read_only)
                .on_click(cx.listener(move |page, _, window, cx| page.set_rate(hz, window, cx)))
        });

        let section = || div().pt(px(8.)).border_t_1().border_color(p.border);
        let shift_row = section()
            .h(px(32.))
            .flex()
            .items_center()
            .child(
                div()
                    .w(px(90.))
                    .flex_none()
                    .text_size(px(13.))
                    .child("DPI shift"),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_family(MONO_FONT)
                    .text_size(px(12.))
                    .child(shift),
            )
            .child(
                Button::new("change-on-buttons", "Change on Buttons")
                    .accent_ghost()
                    .disabled(read_only)
                    .on_click(cx.listener(|page, _, window, cx| page.open_buttons(window, cx))),
            );
        let report = section()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(group_title("REPORT RATE", source, cx))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(segmented)
                    .children(link),
            )
            .child(
                div()
                    .text_size(px(13.))
                    .line_height(px(18.))
                    .text_color(p.muted_text)
                    .child("Lower rates use less battery."),
            );
        Some(
            div()
                .flex()
                .flex_col()
                .gap(px(20.))
                .child(shift_row)
                .child(report),
        )
    }
}

/// An 11/600 muted section label, with where its settings come from.
fn group_title(label: &'static str, source: Option<Tag>, cx: &App) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .h(px(22.))
        .child(
            div()
                .text_size(px(11.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(cx.palette().muted_text)
                .child(label),
        )
        .children(source)
}

impl Render for DpiPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let session = self.session.read(cx);
        let state = session.state();
        let device = session.selected_device();
        let profiles = state.profiles.as_ref();
        let line = profiles.map(|profiles| {
            let (list, id) = (&profiles.list, &profiles.active.id);
            format!("{}, {}", name_of(list, id), inheritance(list, id))
        });
        let default = ProfileId::default_id();
        let profile = profiles.map_or(&default, |p| &p.active.id);
        let may = page_state(state, device, profile);
        let banner = read_only_banner(state, profile)
            .map(|banner| div().flex_none().px(px(16.)).pt(px(16.)).child(banner));
        let hint = asleep_hint(device, may, cx);

        let actions = vec![save_button(may, &self.session, profile).into_any_element()];
        let header = page_header("DPI & Report rate", line, actions, cx);
        let stacked = window.viewport_size().width < px(STACK_BELOW);
        let stages = self.stages(may.read_only, window, cx);
        let side = self.side(may.read_only, cx);
        let p = cx.palette();
        let side = side.map(|side| match stacked {
            true => side,
            false => side
                .w(px(460.))
                .flex_none()
                .pl(px(28.))
                .border_l_1()
                .border_color(p.border),
        });
        let columns = div()
            .flex()
            .gap(px(if stacked { 20. } else { 28. }))
            .p(px(16.))
            .map(|columns| match stacked {
                true => columns.flex_col(),
                false => columns.items_start(),
            })
            .children(stages.map(|stages| stages.min_w_0().when(!stacked, |s| s.flex_1())))
            .children(side);
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(header)
            .children(hint)
            .children(banner)
            .child(
                div()
                    .id("dpi-body")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(read_only_body(columns, may.read_only)),
            )
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{AnyWindowHandle, AppContext as _, ElementId, TestAppContext};
    use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};

    // Not `super::*`: the module's `gpui_kit::*` would shadow `#[test]`.
    use crate::fake::FakeDaemon;
    use crate::model::{Opening, ProfileId, View, model_key};
    use crate::pages::testing::{self, click, leave_field, press, sent, type_over};
    use crate::protocol::{Edit, Envelope, Inbound, MouseSetting, Request};

    fn open(
        cx: &mut TestAppContext,
    ) -> (
        AnyWindowHandle,
        UnboundedReceiver<Envelope>,
        UnboundedSender<Inbound>,
    ) {
        let opening = Opening {
            view: View::Dpi,
            ..Default::default()
        };
        testing::open(opening, cx)
    }

    /// Reports what a switch to `profile` would.
    fn switch_to(profile: &str, daemon: &UnboundedSender<Inbound>, cx: &mut TestAppContext) {
        let mut other = FakeDaemon::seeded();
        let id = ProfileId::new(profile).unwrap();
        for message in other.handle(Request::UseProfile(id)) {
            if let Inbound::Update(_) = message {
                daemon.send(message).unwrap();
            }
        }
        cx.run_until_parked();
    }

    fn set(profile: &str, settings: Vec<MouseSetting>) -> Request {
        Request::Edit(Edit::SetMouse {
            profile: ProfileId::new(profile).unwrap(),
            mouse: model_key("G502 LIGHTSPEED"),
            settings,
        })
    }

    fn stage(stage: u8, dpi: u16) -> MouseSetting {
        MouseSetting::DpiStage {
            stage,
            dpi: Some(dpi),
        }
    }

    fn focus_stage(window: AnyWindowHandle, stage: usize, cx: &mut TestAppContext) {
        cx.update_window(window, |_, window, cx| {
            window.click(("dpi-input", stage), cx)
        })
        .unwrap();
        cx.run_until_parked();
    }

    fn click_row(window: AnyWindowHandle, id: &'static str, n: usize, cx: &mut TestAppContext) {
        cx.update_window(window, |_, window, cx| window.click((id, n), cx))
            .unwrap();
        cx.run_until_parked();
    }

    fn segment(label: &'static str) -> ElementId {
        ElementId::NamedChild(Arc::new("report-rate".into()), label.into())
    }

    #[gpui_kit::test]
    fn edit_goes_to_the_profile_it_started_on(cx: &mut TestAppContext) {
        let (window, mut requests, daemon) = open(cx);
        // Stage 4: Racing has no such stage, so its row would go with the switch.
        for (n, typed, dpi) in [(1, "1234", 1250), (4, "99999", 25600)] {
            switch_to("shooter", &daemon, cx);
            focus_stage(window, n, cx);
            type_over(window, typed, cx);
            switch_to("racing", &daemon, cx);
            assert_eq!(sent(&mut requests), [], "never per keystroke");
            press(window, "enter", cx);
            let wanted = set("shooter", vec![stage(n as u8, dpi)]);
            assert_eq!(sent(&mut requests), [wanted]);
            leave_field(window, cx);
            assert_eq!(sent(&mut requests), []);
        }
    }

    /// A value typed back to what it was leaves nothing behind: the field moves on with the page.
    #[gpui_kit::test]
    fn an_untouched_field_follows_the_switch(cx: &mut TestAppContext) {
        let (window, mut requests, daemon) = open(cx);
        focus_stage(window, 1, cx);
        type_over(window, "900", cx);
        switch_to("racing", &daemon, cx);
        type_over(window, "800", cx);
        press(window, "enter", cx);
        assert_eq!(sent(&mut requests), []);
        type_over(window, "500", cx);
        press(window, "enter", cx);
        assert_eq!(sent(&mut requests), [set("racing", vec![stage(1, 500)])]);
    }

    #[gpui_kit::test]
    fn inherited_stage_cannot_be_deleted(cx: &mut TestAppContext) {
        let (window, mut requests, daemon) = open(cx);
        // Racing's stages are all `default`'s.
        switch_to("racing", &daemon, cx);
        click_row(window, "dpi-delete", 1, cx);
        assert_eq!(sent(&mut requests), []);

        switch_to("shooter", &daemon, cx);
        click_row(window, "dpi-delete", 5, cx);
        let gone = MouseSetting::DpiStage {
            stage: 5,
            dpi: None,
        };
        assert_eq!(sent(&mut requests), [set("shooter", vec![gone])]);
    }

    #[gpui_kit::test]
    fn add_stage_stops_at_five(cx: &mut TestAppContext) {
        let (window, mut requests, daemon) = open(cx);
        click(window, "dpi-add", cx);
        assert_eq!(sent(&mut requests), []);

        switch_to("racing", &daemon, cx);
        click(window, "dpi-add", cx);
        // It starts at the DPI of the stage before it.
        assert_eq!(sent(&mut requests), [set("racing", vec![stage(4, 1600)])]);
    }

    #[gpui_kit::test]
    fn leaving_the_field_sends_the_value_once(cx: &mut TestAppContext) {
        let (window, mut requests, _daemon) = open(cx);
        focus_stage(window, 1, cx);
        leave_field(window, cx);
        assert_eq!(sent(&mut requests), []);

        focus_stage(window, 1, cx);
        type_over(window, "900", cx);
        leave_field(window, cx);
        assert_eq!(sent(&mut requests), [set("shooter", vec![stage(1, 900)])]);

        // Leaving the page counts too.
        focus_stage(window, 3, cx);
        type_over(window, "3000", cx);
        click(window, "nav-Profiles", cx);
        cx.update_window(window, |_, window, cx| window.render_frame(cx))
            .unwrap();
        cx.run_until_parked();
        assert_eq!(sent(&mut requests), [set("shooter", vec![stage(3, 3000)])]);
    }

    #[gpui_kit::test]
    fn clicks_send_what_was_typed_first(cx: &mut TestAppContext) {
        let (window, mut requests, daemon) = open(cx);
        focus_stage(window, 1, cx);
        type_over(window, "900", cx);
        click_row(window, "dpi-default", 4, cx);
        leave_field(window, cx);
        assert_eq!(
            sent(&mut requests),
            [
                set("shooter", vec![stage(1, 900)]),
                set("shooter", vec![MouseSetting::DefaultStage(Some(4))]),
            ]
        );
        testing::answer_all(&daemon, 2, cx);
        // The default already: nothing to say.
        click_row(window, "dpi-default", 2, cx);
        assert_eq!(sent(&mut requests), []);

        // A deleted stage takes its half-typed value with it.
        focus_stage(window, 5, cx);
        type_over(window, "900", cx);
        click_row(window, "dpi-delete", 5, cx);
        leave_field(window, cx);
        let gone = MouseSetting::DpiStage {
            stage: 5,
            dpi: None,
        };
        assert_eq!(sent(&mut requests), [set("shooter", vec![gone])]);
    }

    /// A delete rewrites the stages below from the rows, so it waits for the rows to be current.
    #[gpui_kit::test]
    fn a_delete_waits_for_the_change_before_it(cx: &mut TestAppContext) {
        let (window, mut requests, daemon) = open(cx);
        focus_stage(window, 5, cx);
        type_over(window, "900", cx);
        press(window, "enter", cx);
        assert_eq!(sent(&mut requests).len(), 1);
        click_row(window, "dpi-delete", 1, cx);
        assert_eq!(sent(&mut requests), []);
        testing::answer_all(&daemon, 1, cx);
        assert_eq!(sent(&mut requests).len(), 1);
    }

    #[gpui_kit::test]
    fn a_dot_focuses_its_row(cx: &mut TestAppContext) {
        let (window, mut requests, _daemon) = open(cx);
        click_row(window, "dpi-dot", 4, cx);
        type_over(window, "7000", cx);
        press(window, "enter", cx);
        assert_eq!(sent(&mut requests), [set("shooter", vec![stage(4, 7000)])]);
    }

    #[gpui_kit::test]
    fn dragging_a_dot_sends_one_edit(cx: &mut TestAppContext) {
        let (window, mut requests, _daemon) = open(cx);
        // Stage 3 (3200) dropped on stage 4 (6400).
        cx.update_window(window, |_, window, cx| {
            window.drag_to(("dpi-dot", 3usize), ("dpi-dot", 4usize), cx)
        })
        .unwrap();
        cx.run_until_parked();
        assert_eq!(sent(&mut requests), [set("shooter", vec![stage(3, 6400)])]);
    }

    #[gpui_kit::test]
    fn an_inherited_rate_is_overridden_first(cx: &mut TestAppContext) {
        let (window, mut requests, _daemon) = open(cx);
        cx.update_window(window, |_, window, cx| window.click(segment("500"), cx))
            .unwrap();
        cx.run_until_parked();
        assert_eq!(sent(&mut requests), []);
        click(window, "rate-override", cx);
        let rate = |hz| MouseSetting::ReportRate(hz);
        assert_eq!(
            sent(&mut requests),
            [set("shooter", vec![rate(Some(1000))])]
        );
    }

    /// Games sets its own rate: a segment changes it, and the link gives it up.
    #[gpui_kit::test]
    fn a_rate_set_here_can_change_or_go(cx: &mut TestAppContext) {
        let (window, mut requests, daemon) = open(cx);
        switch_to("games", &daemon, cx);
        cx.update_window(window, |_, window, cx| window.click(segment("500"), cx))
            .unwrap();
        cx.run_until_parked();
        click(window, "rate-reset", cx);
        let rate = |hz| set("games", vec![MouseSetting::ReportRate(hz)]);
        assert_eq!(sent(&mut requests), [rate(Some(500)), rate(None)]);
    }

    #[gpui_kit::test]
    fn change_on_buttons_opens_that_page(cx: &mut TestAppContext) {
        let (window, _requests, _daemon) = open(cx);
        click(window, "change-on-buttons", cx);
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert!(window.try_find("page-Buttons").is_some());
        })
        .unwrap();
    }
}
