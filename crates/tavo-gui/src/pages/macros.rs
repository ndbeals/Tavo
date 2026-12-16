//! The Macros page: every profile's macros, and the selected one's name, mode and steps.

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::header::{page_header, page_state, read_only_banner, read_only_body};
use super::macros_vm::{
    Kind, MacroRow, Part, edit_text, find_def, macro_list, media_keys, mouse_name, move_losses,
    move_targets, new_name, new_steps, parts, runs_on_mouse, step_label, step_value, steps_mut,
    typed_step, used_text, with_kind,
};
use crate::assets::MONO_FONT;
use crate::model::{MacroDef, MouseButton, ProfileId, Step, name_of, profile_labels};
use crate::protocol::{Edit, Profiles, Request};
use crate::session::Session;
use crate::theme::ActivePalette as _;
use crate::widgets::{
    Button, Choice, ConfirmSpec, Icon, IconName, IndexPath, InputEvent, InputState, ListRow, Menu,
    MenuAction, Segmented, Select, SelectEvent, SelectState, Tag, TagKind, TextInput, confirm,
    mono_tooltip,
};

const NOT_BUILT: &str = "Recording isn't built yet.";

/// A macro: the profile that defines it, and its name.
type Key = (ProfileId, String);

/// The macro as the editor shows it. Edits go to `key`, whatever else changes meanwhile.
#[derive(Clone, PartialEq)]
struct Card {
    key: Key,
    def: MacroDef,
}

/// The step whose value is open in the field.
struct Editing {
    part: Part,
    index: usize,
    /// As it was when it was opened.
    step: Step,
}

/// What the "In profile" select was filled with.
#[derive(PartialEq)]
struct Targets {
    key: Key,
    /// (profile, its label, whether the macro can move there).
    rows: Vec<(ProfileId, String, bool)>,
}

pub struct MacrosPage {
    session: Entity<Session>,
    selected: Option<Key>,
    /// What was selected before a rename, move or new macro the daemon hasn't reported yet:
    /// until it has, the editor stays as it is.
    pending: Option<Option<Key>>,
    card: Option<Card>,
    /// What the daemon last said of it. The editor runs ahead of that after an edit, and only
    /// news from the daemon takes it back.
    seen: Option<Card>,
    /// Changes sent and not yet answered: until then the daemon's news is older than the editor,
    /// and a change sends the whole macro.
    unanswered: u32,
    editing: Option<Editing>,
    name: Entity<InputState>,
    value: Entity<InputState>,
    into: Entity<SelectState<Vec<Choice>>>,
    targets: Option<Targets>,
    /// The "Delays" stub's one row.
    delays: Entity<SelectState<Vec<SharedString>>>,
    _subscriptions: [Subscription; 4],
}

impl MacrosPage {
    pub fn new(session: Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let name = cx.new(|cx| InputState::new(window, cx));
        let value = cx.new(|cx| InputState::new(window, cx));
        let into = cx.new(|cx| SelectState::new(Vec::<Choice>::new(), None, window, cx));
        let delays = cx.new(|cx| {
            let rows = vec![SharedString::from("Delays: as recorded")];
            SelectState::new(rows, Some(IndexPath::new(0)), window, cx)
        });
        let subscriptions = [
            cx.observe_in(&session, window, |this, _, window, cx| {
                this.sync(window, cx);
                cx.notify();
            }),
            // Typed values go out on Enter or blur, never per keystroke.
            cx.subscribe_in(&name, window, |this, _, event, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                    this.commit_name(window, cx);
                }
            }),
            cx.subscribe_in(&value, window, |this, value, event, window, cx| {
                // A blur can arrive after the field was reopened on another step.
                let left = matches!(event, InputEvent::Blur)
                    && !value.read(cx).focus_handle(cx).is_focused(window);
                if left || matches!(event, InputEvent::PressEnter { .. }) {
                    this.commit_step(window, cx);
                }
            }),
            cx.subscribe_in(&into, window, |this, _, event, window, cx| {
                if let SelectEvent::Confirm(Some(label)) = event {
                    this.move_to(label, window, cx);
                }
            }),
        ];
        let mut page = MacrosPage {
            session,
            selected: None,
            pending: None,
            card: None,
            seen: None,
            unanswered: 0,
            editing: None,
            name,
            value,
            into,
            targets: None,
            delays,
            _subscriptions: subscriptions,
        };
        page.sync(window, cx);
        page
    }

    fn profiles<'a>(&self, cx: &'a App) -> Option<&'a Profiles> {
        self.session.read(cx).state().profiles.as_ref()
    }

    /// The list's row of the macro in the editor.
    /// The open macro's row, under the editor's key. Until the daemon reports a rename or a
    /// move, the state still has it under the key it had before.
    fn row(&self, cx: &App) -> Option<MacroRow> {
        let (home, name) = &self.card.as_ref()?.key;
        let rows = macro_list(self.profiles(cx)?);
        let find = |(home, name): (&ProfileId, &String)| {
            let mut rows = rows.iter();
            rows.find(|row| row.home == *home && row.name == *name)
        };
        let before = || self.pending.as_ref()?.as_ref();
        let row = find((home, name)).or_else(|| find(before().map(|(h, n)| (h, n))?))?;
        Some(MacroRow {
            name: name.clone(),
            home: home.clone(),
            ..row.clone()
        })
    }

    /// Puts the editor on the selected macro, or on the first one.
    fn sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(profiles) = self.profiles(cx) else {
            return;
        };
        let found = (self.selected.as_ref())
            .and_then(|(home, name)| find_def(profiles, home, name))
            .is_some();
        if found {
            self.pending = None;
        } else if self.pending.is_some() {
            return;
        } else {
            let first = macro_list(profiles).into_iter().next();
            self.selected = first.map(|row| (row.home, row.name));
        }
        let news = self.selected.as_ref().and_then(|key| {
            let def = find_def(profiles, &key.0, &key.1)?.clone();
            Some(Card {
                key: key.clone(),
                def,
            })
        });
        let key = |card: &Option<Card>| card.as_ref().map(|c| c.key.clone());
        let ahead = self.unanswered > 0 && self.card.is_some() && key(&self.card) == key(&news);
        if !ahead && (news != self.seen || self.card.is_none()) {
            self.seen = news.clone();
            self.fill(news, window, cx);
        }
        self.sync_targets(window, cx);
    }

    /// Takes `card` as the base of further edits. What is being typed for the same macro stays,
    /// as long as the step it is typed into is still there unchanged.
    fn fill(&mut self, card: Option<Card>, window: &mut Window, cx: &mut Context<Self>) {
        let old = self.card.as_ref().map(|c| &c.key);
        let same = card.as_ref().map(|c| &c.key) == old;
        let typed = old.is_some_and(|(_, name)| self.name.read(cx).value() != name.as_str());
        if !(same && typed) {
            let name = card.as_ref().map_or_else(String::new, |c| c.key.1.clone());
            self.name
                .update(cx, |input, cx| input.set_value(name, window, cx));
        }
        self.card = card;
        let editing = self.editing.take().filter(|_| same);
        self.editing = editing.filter(|e| self.step(e.part, e.index).as_ref() == Some(&e.step));
    }

    fn sync_targets(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(row), Some(profiles)) = (self.row(cx), self.profiles(cx)) else {
            return;
        };
        let labels = profile_labels(&profiles.list);
        let rows = move_targets(&row, profiles).into_iter().map(|(id, free)| {
            let label = labels.iter().find(|(of, _)| *of == id);
            let label = label.map_or_else(|| id.to_string(), |(_, label)| label.clone());
            (id, label, free)
        });
        let wanted = Targets {
            rows: rows.collect(),
            key: (row.home, row.name),
        };
        if self.targets.as_ref() == Some(&wanted) {
            return;
        }
        let choices: Vec<Choice> = (wanted.rows.iter())
            .map(|(_, label, free)| Choice::new(label.clone(), !free))
            .collect();
        let home = wanted.rows.iter().position(|(id, ..)| *id == wanted.key.0);
        self.into.update(cx, |select, cx| {
            select.set_items(choices, window, cx);
            select.set_selected_index(home.map(IndexPath::new), window, cx);
        });
        self.targets = Some(wanted);
    }

    fn step(&self, part: Part, index: usize) -> Option<Step> {
        let card = self.card.as_ref()?;
        let (_, steps) = parts(&card.def).into_iter().find(|(p, _)| *p == part)?;
        steps.get(index).cloned()
    }

    /// Renames the macro to what was typed, if that is a name its profile can take; otherwise
    /// puts the old one back.
    fn commit_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(card) = self.card.clone() else {
            return;
        };
        let typed = self.name.read(cx).value();
        if typed == card.key.1.as_str() {
            return;
        }
        let to = typed.trim().to_owned();
        let (home, from) = card.key.clone();
        let free = !to.is_empty()
            && to != from
            && (self.profiles(cx)).is_some_and(|p| find_def(p, &home, &to).is_none());
        let name = if free { to.clone() } else { from.clone() };
        self.name
            .update(cx, |input, cx| input.set_value(name, window, cx));
        if !free {
            return;
        }
        let before = self.selected.clone();
        self.pending = Some(before.clone());
        self.selected = Some((home.clone(), to.clone()));
        self.card = Some(Card {
            key: (home.clone(), to.clone()),
            ..card
        });
        let change = Edit::RenameMacro {
            profile: home,
            from,
            to,
        };
        self.send(change, Some(before), window, cx);
    }

    /// Closes the open step, sending what was typed if it means something else.
    fn commit_step(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editing) = self.editing.take() else {
            return;
        };
        cx.notify();
        let typed = self.value.read(cx).value();
        let filled = edit_text(&editing.step).unwrap_or_default();
        if typed != filled.as_str()
            && let Some(new) = typed_step(&editing.step, &typed)
        {
            self.set_step(editing.part, editing.index, new, window, cx);
        }
    }

    /// Not every click moves the focus, so what was typed goes out before a click does its own.
    fn commit_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_name(window, cx);
        self.commit_step(window, cx);
    }

    /// Changes the steps or mode of the macro in the editor.
    fn change_def(
        &mut self,
        change: impl FnOnce(&mut MacroDef),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(card) = &mut self.card else {
            return;
        };
        let mut def = card.def.clone();
        change(&mut def);
        if def == card.def {
            return;
        }
        // The editor takes it now, so the next edit builds on it.
        card.def = def.clone();
        let (profile, name) = card.key.clone();
        let change = Edit::SetMacro {
            profile,
            name,
            def: Some(def),
        };
        self.send(change, None, window, cx);
        cx.notify();
    }

    fn set_step(
        &mut self,
        part: Part,
        index: usize,
        step: Step,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let set = |def: &mut MacroDef| {
            if let Some(old) = steps_mut(def, part).and_then(|s| s.get_mut(index)) {
                *old = step;
            }
        };
        self.change_def(set, window, cx);
    }

    fn edit_step(&mut self, part: Part, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_all(window, cx);
        let Some(step) = self.step(part, index) else {
            return;
        };
        let Some(text) = edit_text(&step) else {
            return;
        };
        self.value.update(cx, |input, cx| {
            input.set_value(text, window, cx);
            input.focus(window, cx);
            input.select_all(window, cx);
        });
        self.editing = Some(Editing { part, index, step });
        cx.notify();
    }

    fn add_step(&mut self, part: Part, step: Step, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_all(window, cx);
        let typed = edit_text(&step).is_some();
        let add = |def: &mut MacroDef| {
            if let Some(steps) = steps_mut(def, part) {
                steps.push(step);
            }
        };
        self.change_def(add, window, cx);
        // Straight into typing its value.
        let last = self.card.as_ref().and_then(|card| {
            let (_, steps) = parts(&card.def).into_iter().find(|(p, _)| *p == part)?;
            steps.len().checked_sub(1)
        });
        if let Some(last) = last.filter(|_| typed) {
            self.edit_step(part, last, window, cx);
        }
    }

    fn delete_step(
        &mut self,
        part: Part,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A value still being typed into it goes with it.
        if (self.editing.as_ref()).is_some_and(|e| e.part == part && e.index == index) {
            self.editing = None;
        }
        self.commit_all(window, cx);
        // An open step after it would move under its field.
        self.editing = None;
        let delete = |def: &mut MacroDef| {
            if let Some(steps) = steps_mut(def, part)
                && index < steps.len()
            {
                steps.remove(index);
            }
        };
        self.change_def(delete, window, cx);
    }

    fn pick_kind(&mut self, kind: Kind, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_all(window, cx);
        let new = self.card.as_ref().and_then(|c| with_kind(&c.def, kind));
        if let Some(new) = new {
            self.change_def(|def| *def = new, window, cx);
        }
    }

    fn select(&mut self, key: Key, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_all(window, cx);
        // The editor may be ahead of the daemon: don't fill it again for the same macro.
        if self.selected.as_ref() == Some(&key) {
            return;
        }
        self.selected = Some(key);
        self.pending = None;
        self.seen = None;
        self.card = None;
        self.editing = None;
        self.sync(window, cx);
        cx.notify();
    }

    /// An empty macro in `default`, where every profile can run it.
    fn new_macro(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_all(window, cx);
        let Some(name) = self.profiles(cx).map(new_name) else {
            return;
        };
        let before = self.selected.clone();
        let home = ProfileId::default_id();
        self.pending = Some(before.clone());
        self.selected = Some((home.clone(), name.clone()));
        let change = Edit::SetMacro {
            profile: home,
            name,
            def: Some(MacroDef::Once { steps: Vec::new() }),
        };
        self.send(change, Some(before), window, cx);
        cx.notify();
    }

    /// Deletes the macro, asking first if a button has it.
    fn delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_all(window, cx);
        let (Some(row), Some(profiles)) = (self.row(cx), self.profiles(cx)) else {
            return;
        };
        let items = used_text(&row.used_by, profiles);
        let change = Edit::SetMacro {
            profile: row.home,
            name: row.name.clone(),
            def: None,
        };
        if items.is_empty() {
            return self.send(change, None, window, cx);
        }
        let spec = ConfirmSpec {
            title: format!("Delete {}?", row.name).into(),
            body: "These buttons use it:".into(),
            items: items.into_iter().map(Into::into).collect(),
            confirm_label: "Delete".into(),
            destructive: true,
            enter_needs_focus: false,
        };
        let answer = confirm(window, cx, spec);
        cx.spawn_in(window, async move |this, cx| {
            if answer.await {
                // The window is closing if the page is gone.
                let _ = this.update_in(cx, |this, window, cx| {
                    this.send(change, None, window, cx);
                });
            }
        })
        .detach();
    }

    /// A pick in the "In profile" select, asking first if a button would lose the macro.
    fn move_to(&mut self, label: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_all(window, cx);
        let to = (self.targets.iter().flat_map(|t| &t.rows))
            .find(|(_, of, free)| of == label && *free)
            .map(|(id, ..)| id.clone());
        let (Some(to), Some(row), Some(profiles)) = (to, self.row(cx), self.profiles(cx)) else {
            return;
        };
        if to == row.home {
            return;
        }
        let lost = used_text(&move_losses(&row, &to, profiles), profiles);
        if lost.is_empty() {
            return self.send_move(row, to, window, cx);
        }
        let spec = ConfirmSpec {
            title: format!("Move {} to {}?", row.name, name_of(&profiles.list, &to)).into(),
            body: "These buttons can't use it from there:".into(),
            items: lost.into_iter().map(Into::into).collect(),
            confirm_label: "Move".into(),
            destructive: false,
            enter_needs_focus: false,
        };
        let answer = confirm(window, cx, spec);
        cx.spawn_in(window, async move |this, cx| {
            let yes = answer.await;
            // The window is closing if the page is gone.
            let _ = this.update_in(cx, |this, window, cx| match yes {
                true => this.send_move(row, to, window, cx),
                // The select still shows the pick.
                false => {
                    this.targets = None;
                    this.sync(window, cx);
                }
            });
        })
        .detach();
    }

    fn send_move(
        &mut self,
        row: MacroRow,
        to: ProfileId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let before = self.selected.clone();
        self.pending = Some(before.clone());
        self.selected = Some((to.clone(), row.name.clone()));
        if let Some(card) = &mut self.card {
            card.key.0 = to.clone();
        }
        let change = Edit::MoveMacro {
            name: row.name,
            from: row.home,
            to,
        };
        self.send(change, Some(before), window, cx);
    }

    /// `moved_from` is the selection to go back to if a change that moves it is refused.
    fn send(
        &mut self,
        change: Edit,
        moved_from: Option<Option<Key>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let reply = self
            .session
            .update(cx, |session, cx| session.request(Request::Edit(change), cx));
        self.unanswered += 1;
        // A refused change leaves the editor showing what was tried, so fill again once all are
        // answered.
        cx.spawn_in(window, async move |this, cx| {
            let refused = reply.await.is_err();
            this.update_in(cx, |this, window, cx| {
                this.unanswered -= 1;
                // Not if the user has picked another macro meanwhile.
                if refused
                    && this.pending.is_some()
                    && let Some(before) = moved_from
                {
                    this.selected = before;
                    this.pending = None;
                }
                this.seen = None;
                this.targets = None;
                this.sync(window, cx);
                cx.notify();
            })
        })
        .detach();
    }

    fn read_only(&self, home: &ProfileId, cx: &App) -> bool {
        let session = self.session.read(cx);
        page_state(session.state(), session.selected_device(), home).read_only
    }

    /// The list at the left: a 32 row per macro, the selected one with its buttons under it.
    fn list(&self, rows: &[MacroRow], cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let p = cx.palette().clone();
        let selected = self.card.as_ref().map(|c| c.key.clone());
        let profiles = self.profiles(cx);
        let items: Vec<AnyElement> = (rows.iter())
            .map(|row| {
                let key = (row.home.clone(), row.name.clone());
                let on = selected.as_ref() == Some(&key);
                let shared = rows.iter().filter(|r| r.name == row.name).count() > 1;
                // Two of a name say whose they are.
                let name = match profiles.filter(|_| shared) {
                    Some(all) => format!("{} ({})", row.name, name_of(&all.list, &row.home)),
                    None => row.name.clone(),
                };
                let used = profiles.filter(|_| on).and_then(|all| {
                    let used = used_text(&row.used_by, all);
                    (!used.is_empty()).then(|| used.join(", "))
                });
                let tag = match on {
                    true => TagKind::ListKindSelected,
                    false => TagKind::ListKind,
                };
                let top = div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .when(on, |name| name.text_color(p.accent))
                            .child(name),
                    )
                    .child(Tag::new(tag, row.kind.label()));
                let column = div()
                    .flex_1()
                    .min_w_0()
                    .child(top)
                    .children(used.map(|used| {
                        div()
                            .mt(px(2.))
                            .truncate()
                            .font_family(MONO_FONT)
                            .text_size(px(12.))
                            .line_height(px(16.))
                            .text_color(p.muted_text)
                            .child(used)
                    }));
                let id = SharedString::from(format!("macro-{}-{}", row.home, row.name));
                ListRow::new(id)
                    .selected(on)
                    .solid()
                    .h_auto()
                    .min_h(px(32.))
                    .pl(px(if on { 18. } else { 16. }))
                    .pr(px(16.))
                    .when(on, |item| item.py(px(6.)))
                    .on_click(cx.listener(move |page, _, window, cx| {
                        page.select(key.clone(), window, cx);
                    }))
                    .child(column)
                    .into_any_element()
            })
            .collect();
        div()
            .id("macro-list")
            .w(px(260.))
            .flex_none()
            .h_full()
            .overflow_y_scroll()
            .border_r_1()
            .border_color(p.border)
            .py(px(4.))
            .children(items)
    }

    /// One step: its number, what it does, its value and delete.
    fn step_row(
        &self,
        part: Part,
        index: usize,
        step: &Step,
        read_only: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = cx.palette().clone();
        let (icon, tint) = match step {
            Step::Down(_) => (IconName::ArrowDown, p.accent),
            Step::Up(_) => (IconName::ArrowUp, p.accent),
            Step::Tap(_) => (IconName::Keyboard, p.accent),
            Step::Wait(_) => (IconName::Clock, p.yellow),
            Step::Click(_) => (IconName::Mouse, p.cyan),
            Step::Text(_) => (IconName::Keyboard, p.green),
            Step::Media(_) => (IconName::Headphones, p.cyan),
        };
        let id = SharedString::from(format!("step-{}-{index}", part.key()));
        let open = (self.editing.as_ref()).is_some_and(|e| e.part == part && e.index == index);
        let value = match step {
            _ if open => div()
                .id("step-value")
                .test_support()
                .w(px(200.))
                .child(TextInput::new(&self.value).disabled(read_only))
                .into_any_element(),
            Step::Click(_) | Step::Media(_) => {
                let page = cx.weak_entity();
                let item = |label: String, new: Step| {
                    let page = page.clone();
                    let action: MenuAction = std::rc::Rc::new(move |window, cx| {
                        // The window is closing if the page is gone.
                        let _ = page.update(cx, |page, cx| {
                            page.commit_all(window, cx);
                            page.set_step(part, index, new.clone(), window, cx);
                        });
                    });
                    (SharedString::from(label), action)
                };
                let items = match step {
                    Step::Click(_) => (1..=5)
                        .filter_map(MouseButton::from_number)
                        .map(|b| item(mouse_name(b).into(), Step::Click(b)))
                        .collect(),
                    _ => (media_keys().into_iter())
                        .map(|m| item(step_value(&Step::Media(m)), Step::Media(m)))
                        .collect(),
                };
                Menu::button(id, step_value(step), items)
                    .chip()
                    .disabled(read_only)
                    .into_any_element()
            }
            _ => {
                let button = Button::new(id, step_value(step)).disabled(read_only);
                let button = match step {
                    // A delay is plain text, as screen 15 has it.
                    Step::Wait(_) => button.plain_chip(),
                    _ => button.chip(),
                };
                button
                    .on_click(cx.listener(move |page, _, window, cx| {
                        page.edit_step(part, index, window, cx);
                    }))
                    .into_any_element()
            }
        };
        let delete = SharedString::from(format!("step-delete-{}-{index}", part.key()));
        let delete = Button::icon_only(delete, IconName::Trash)
            .tooltip("Delete step")
            .disabled(read_only)
            .on_click(cx.listener(move |page, _, window, cx| {
                page.delete_step(part, index, window, cx);
            }));
        div()
            .h(px(if index == 0 { 29. } else { 30. }))
            .flex()
            .items_center()
            .when(index > 0, |row| row.border_t_1().border_color(p.border))
            .pr(px(4.))
            .font_family(MONO_FONT)
            .text_size(px(12.))
            .line_height(px(16.))
            .child(
                div()
                    .w(px(44.))
                    .flex_none()
                    .pl(px(8.))
                    .text_color(p.muted_text)
                    .child((index + 1).to_string()),
            )
            .child(Icon::new(icon).size(px(14.)).color(tint))
            .child(
                div()
                    .w(px(100.))
                    .flex_none()
                    .pl(px(8.))
                    .child(step_label(step)),
            )
            .child(div().flex_1().min_w_0().flex().child(value))
            .child(delete)
            .into_any_element()
    }

    fn add_menu(&self, part: Part, read_only: bool, cx: &mut Context<Self>) -> Menu {
        let page = cx.weak_entity();
        let items = new_steps().into_iter().map(|(label, step)| {
            let page = page.clone();
            let action: MenuAction = std::rc::Rc::new(move |window, cx| {
                // The window is closing if the page is gone.
                let _ = page.update(cx, |page, cx| {
                    page.add_step(part, step.clone(), window, cx);
                });
            });
            (SharedString::from(label), action)
        });
        let id = SharedString::from(format!("add-step-{}", part.key()));
        Menu::button(id, "+ Add step", items.collect()).disabled(read_only)
    }

    /// The boxes of steps: one, or a sequence's three, each with its own "+ Add step".
    fn steps(&self, card: &Card, read_only: bool, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let p = cx.palette().clone();
        let sequence = matches!(card.def, MacroDef::Sequence { .. });
        let boxes = parts(&card.def).into_iter().map(|(part, steps)| {
            let rows: Vec<AnyElement> = (steps.iter().enumerate())
                .map(|(index, step)| self.step_row(part, index, step, read_only, cx))
                .collect();
            let heading = div()
                .text_size(px(11.))
                .line_height(px(14.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.muted_text)
                .child(part.heading());
            let heading = div()
                .flex()
                .items_center()
                .justify_between()
                .child(heading)
                .when(sequence, |row| {
                    row.child(self.add_menu(part, read_only, cx))
                });
            let empty = rows.is_empty().then(|| {
                div()
                    .h(px(29.))
                    .px(px(8.))
                    .flex()
                    .items_center()
                    .text_size(px(13.))
                    .text_color(p.muted_text)
                    .child("No steps")
            });
            div()
                .flex_none()
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(heading)
                .child(
                    div()
                        .border_1()
                        .border_color(p.border)
                        .rounded(px(6.))
                        .bg(p.frame)
                        .overflow_hidden()
                        .children(empty)
                        .children(rows),
                )
                .into_any_element()
        });
        boxes.collect()
    }

    fn editor(&self, row: &MacroRow, cx: &mut Context<Self>) -> Option<AnyElement> {
        let card = self.card.clone()?;
        let profiles = self.profiles(cx)?;
        let p = cx.palette().clone();
        let read_only = self.read_only(&card.key.0, cx);
        let native = runs_on_mouse(row, profiles);
        let used = used_text(&row.used_by, profiles);
        let kind = Kind::of(&card.def);

        let muted = |text: &'static str| {
            div()
                .text_size(px(13.))
                .line_height(px(18.))
                .text_color(p.muted_text)
                .child(text)
        };
        let name = div()
            .id("macro-name")
            .test_support()
            .w(px(190.))
            .child(TextInput::new(&self.name).sunken().disabled(read_only));
        let into = div()
            .flex()
            .items_center()
            .gap(px(6.))
            .child(muted("In profile"))
            .child(
                div()
                    .id("macro-into")
                    .test_support()
                    .w(px(116.))
                    .child(Select::new(&self.into).disabled(read_only)),
            );
        let labels: Vec<SharedString> = Kind::ALL.map(|k| k.label().into()).into();
        let selected = Kind::ALL.iter().position(|k| *k == kind);
        let page = cx.weak_entity();
        let segmented = Segmented::new("macro-kind", &labels, selected.unwrap_or(usize::MAX))
            .small()
            .disabled(read_only)
            .on_change(move |ix, window, cx| {
                if let Some(&kind) = Kind::ALL.get(ix) {
                    // The window is closing if the page is gone.
                    let _ = page.update(cx, |page, cx| page.pick_kind(kind, window, cx));
                }
            });

        // Nothing to say of a macro no button runs.
        let status = (!row.used_by.is_empty()).then(|| {
            let (tag, text, line) = match native {
                true => (
                    TagKind::OnMouse,
                    "Runs on the mouse",
                    concat!("Works without ", tavo_core::product_name!(), " running."),
                ),
                false => (
                    TagKind::InSoftware,
                    concat!("Runs in ", tavo_core::product_name!()),
                    concat!("Needs ", tavo_core::product_name!(), " running."),
                ),
            };
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(Tag::new(tag, text))
                .child(muted(line))
        });

        let flat = !matches!(card.def, MacroDef::Sequence { .. });
        let steps = self.steps(&card, read_only, cx);
        let note = kind.note().map(|note| {
            div()
                .mt(px(-8.))
                .pl(px(4.))
                .font_family(MONO_FONT)
                .text_size(px(12.))
                .line_height(px(16.))
                .text_color(p.muted_text)
                .child(note)
        });
        let record = Button::new("record", "Record")
            .dot(p.red)
            .tooltip(NOT_BUILT)
            .disabled(true);
        let delays = div()
            .id("delays")
            .test_support()
            .w(px(176.))
            .tooltip(mono_tooltip(NOT_BUILT))
            .child(Select::new(&self.delays).disabled(true));
        let tools = div()
            .flex_none()
            // 8 under the note, as screen 15 has it.
            .when(note.is_some(), |tools| tools.mt(px(-4.)))
            .flex()
            .items_center()
            .gap(px(8.))
            .child(record)
            .when(flat, |tools| {
                tools.child(self.add_menu(Part::Steps, read_only, cx))
            })
            .child(div().flex_1())
            .child(delays);

        let chips = used.into_iter().map(|used| Tag::new(TagKind::UsedBy, used));
        let used = match row.used_by.is_empty() {
            true => vec![muted("Used by no button").into_any_element()],
            false => std::iter::once(muted("Used by").into_any_element())
                .chain(chips.map(IntoElement::into_any_element))
                .collect(),
        };
        let delete = Button::new("delete-macro", "Delete macro")
            .danger_ghost()
            .disabled(read_only)
            .on_click(cx.listener(|page, _, window, cx| page.delete(window, cx)));

        let banner = read_only_banner(self.session.read(cx).state(), &card.key.0)
            .map(|banner| div().flex_none().mb(px(16.)).child(banner));
        let body = div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex_none()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.))
                    .child(name)
                    .child(into)
                    .child(segmented),
            )
            .child(div().flex_none().mt(px(8.)).h(px(20.)).children(status))
            .child(
                div()
                    .id("macro-steps")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .mt(px(20.))
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .children(steps)
                    .children(note)
                    .child(tools),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .pt(px(16.))
                    .border_t_1()
                    .border_color(p.border)
                    .child(
                        div()
                            .min_w_0()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(px(8.))
                            .children(used),
                    )
                    .child(delete),
            );
        let editor = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .p(px(16.))
            .children(banner)
            .child(read_only_body(body, read_only));
        Some(editor.into_any_element())
    }
}

impl Render for MacrosPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let read_only = self.read_only(&ProfileId::default_id(), cx);
        let new = Button::new("new-macro", "+ New macro")
            .primary()
            .disabled(read_only || self.profiles(cx).is_none())
            .on_click(cx.listener(|page, _, window, cx| page.new_macro(window, cx)));
        let line = Some("Shared by all profiles".to_owned());
        let header = page_header("Macros", line, vec![new.into_any_element()], cx);
        let rows = self.profiles(cx).map(macro_list).unwrap_or_default();
        let row = self.row(cx);
        let empty = self.profiles(cx).is_some() && rows.is_empty();
        let body = match empty {
            true => div()
                .flex_1()
                .p(px(16.))
                .text_size(px(13.))
                .text_color(cx.palette().muted_text)
                .child("No macros yet.")
                .into_any_element(),
            false => div()
                .flex_1()
                .min_h_0()
                .flex()
                .child(self.list(&rows, cx))
                .children(row.and_then(|row| self.editor(&row, cx)))
                .into_any_element(),
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(header)
            .child(body)
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: the module's `gpui_kit::*` would shadow `#[test]`.
    use std::time::Duration;

    use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
    use gpui_kit::{AnyWindowHandle, AppContext as _, Role, TestAppContext};
    use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};

    use crate::fake::FakeDaemon;
    use crate::model::{MacroDef, MouseButton, Opening, ProfileId, Step, View, parse_combo};
    use crate::pages::testing::{self, click, leave_field, press, sent, type_over};
    use crate::protocol::{Edit, Envelope, Inbound, Request};

    type Requests = UnboundedReceiver<Envelope>;
    type Daemon = UnboundedSender<Inbound>;

    fn open(cx: &mut TestAppContext) -> (AnyWindowHandle, Requests, Daemon) {
        let opening = Opening {
            view: View::Macros,
            ..Opening::default()
        };
        testing::open(opening, cx)
    }

    fn id(id: &str) -> ProfileId {
        ProfileId::new(id).unwrap()
    }

    /// The seeded "Reload burst", with `steps` changed by `with`.
    fn reload(with: impl FnOnce(&mut Vec<Step>)) -> Request {
        let r = parse_combo("r").unwrap();
        let mut steps = vec![
            Step::Down(r),
            Step::Wait(40),
            Step::Up(r),
            Step::Wait(40),
            Step::Click(MouseButton::Left),
        ];
        with(&mut steps);
        set_macro("Reload burst", Some(MacroDef::WhileHeld { steps }))
    }

    fn set_macro(name: &str, def: Option<MacroDef>) -> Request {
        Request::Edit(Edit::SetMacro {
            profile: id("default"),
            name: name.into(),
            def,
        })
    }

    fn snapshot(
        window: AnyWindowHandle,
        id: &'static str,
        cx: &mut TestAppContext,
    ) -> Option<Option<bool>> {
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.try_find(id).map(|found| found.disabled())
        })
        .unwrap()
    }

    fn shows(window: AnyWindowHandle, id: &'static str, cx: &mut TestAppContext) -> bool {
        snapshot(window, id, cx).is_some()
    }

    /// Whether the open dialog lists `item`.
    fn listed(window: AnyWindowHandle, item: &str, cx: &mut TestAppContext) -> bool {
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.try_find_by_label(item).is_some()
        })
        .unwrap()
    }

    /// Whether the "Delays" select has its list open.
    fn delays_open(window: AnyWindowHandle, cx: &mut TestAppContext) -> bool {
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            let inside = window.within("delays").elements();
            let combo = inside.iter().find(|e| e.role() == Some(Role::ComboBox));
            combo.expect("the select").expanded() == Some(true)
        })
        .unwrap()
    }

    /// The text of the tooltip that hovering `id` brings up.
    fn tooltip(window: AnyWindowHandle, id: &'static str, cx: &mut TestAppContext) -> bool {
        cx.update_window(window, |_, window, cx| window.hover(id, cx))
            .unwrap();
        cx.executor().advance_clock(Duration::from_secs(1));
        cx.run_until_parked();
        shows(window, "tooltip", cx)
    }

    /// What the daemon would report after `requests`.
    fn report(requests: &[Request], daemon: &Daemon, cx: &mut TestAppContext) {
        let mut other = FakeDaemon::seeded();
        for request in requests {
            for message in other.handle(request.clone()) {
                if let Inbound::Update(_) = message {
                    daemon.send(message).unwrap();
                }
            }
        }
        cx.run_until_parked();
    }

    #[gpui_kit::test]
    fn record_and_delays_are_disabled(cx: &mut TestAppContext) {
        let (window, mut requests, _daemon) = open(cx);
        assert_eq!(snapshot(window, "record", cx), Some(Some(true)));
        click(window, "record", cx);
        click(window, "delays", cx);
        assert!(!delays_open(window, cx));
        assert_eq!(sent(&mut requests), []);
        assert!(tooltip(window, "delays", cx));
    }

    #[gpui_kit::test]
    fn new_macro_goes_to_default(cx: &mut TestAppContext) {
        let (window, mut requests, daemon) = open(cx);
        click(window, "new-macro", cx);
        let empty = MacroDef::Once { steps: Vec::new() };
        let new = set_macro("New macro", Some(empty));
        assert_eq!(sent(&mut requests), std::slice::from_ref(&new));
        // Once the daemon has it, it is the one on show.
        report(&[new], &daemon, cx);
        assert!(shows(window, "macro-default-New macro", cx));
        assert!(!shows(window, "step-steps-0", cx));
    }

    #[gpui_kit::test]
    fn delete_in_use_asks_first(cx: &mut TestAppContext) {
        let (window, mut requests, _daemon) = open(cx);
        click(window, "delete-macro", cx);
        assert_eq!(sent(&mut requests), []);
        assert!(listed(window, "G9 in Shooter", cx));
        click(window, "dialog-cancel", cx);
        assert_eq!(sent(&mut requests), []);
        click(window, "delete-macro", cx);
        click(window, "dialog-confirm", cx);
        assert_eq!(sent(&mut requests), [set_macro("Reload burst", None)]);
        // One nothing runs goes at once.
        click(window, "macro-default-Signature", cx);
        click(window, "delete-macro", cx);
        assert_eq!(sent(&mut requests), [set_macro("Signature", None)]);
    }

    #[gpui_kit::test]
    fn a_step_is_sent_on_enter_or_leaving_not_per_key(cx: &mut TestAppContext) {
        let (window, mut requests, daemon) = open(cx);
        click(window, "step-steps-1", cx);
        type_over(window, "55", cx);
        assert_eq!(sent(&mut requests), []);
        press(window, "enter", cx);
        let first = reload(|steps| steps[1] = Step::Wait(55));
        assert_eq!(sent(&mut requests), std::slice::from_ref(&first));
        report(&[first], &daemon, cx);

        click(window, "step-steps-3", cx);
        type_over(window, "9", cx);
        leave_field(window, cx);
        let second = reload(|steps| {
            steps[1] = Step::Wait(55);
            steps[3] = Step::Wait(9);
        });
        assert_eq!(sent(&mut requests), [second]);

        // Nonsense is dropped.
        click(window, "step-steps-0", cx);
        type_over(window, "nonsense", cx);
        press(window, "enter", cx);
        assert_eq!(sent(&mut requests), []);
    }

    #[gpui_kit::test]
    fn an_added_step_is_open_for_typing(cx: &mut TestAppContext) {
        let (window, mut requests, _daemon) = open(cx);
        click(window, "add-step-steps", cx);
        click(window, "menu-item-Delay", cx);
        let added = reload(|steps| steps.push(Step::Wait(50)));
        assert_eq!(sent(&mut requests), [added]);
        type_over(window, "7", cx);
        press(window, "enter", cx);
        // Built on the step just added, though the daemon hasn't reported it.
        let typed = reload(|steps| steps.push(Step::Wait(7)));
        assert_eq!(sent(&mut requests), [typed]);
    }

    #[gpui_kit::test]
    fn deleting_a_step_takes_its_typed_value_with_it(cx: &mut TestAppContext) {
        let (window, mut requests, _daemon) = open(cx);
        click(window, "step-steps-1", cx);
        type_over(window, "55", cx);
        click(window, "step-delete-steps-1", cx);
        assert_eq!(
            sent(&mut requests),
            [reload(|steps| {
                steps.remove(1);
            })]
        );
    }

    #[gpui_kit::test]
    fn a_typed_value_stays_with_its_macro(cx: &mut TestAppContext) {
        let (window, mut requests, daemon) = open(cx);
        click(window, "step-steps-1", cx);
        type_over(window, "55", cx);
        // Someone else changes the macro while it is typed in: the typed value stays, and goes
        // on top of their change.
        report(&[reload(|steps| steps[4] = Step::Wait(1))], &daemon, cx);
        assert_eq!(sent(&mut requests), []);
        click(window, "macro-default-Hold sprint", cx);
        let both = reload(|steps| {
            steps[1] = Step::Wait(55);
            steps[4] = Step::Wait(1);
        });
        assert_eq!(sent(&mut requests), [both]);
    }

    #[gpui_kit::test]
    fn a_new_name_renames_on_leaving(cx: &mut TestAppContext) {
        let (window, mut requests, daemon) = open(cx);
        click(window, "macro-name", cx);
        type_over(window, "  Burst ", cx);
        assert_eq!(sent(&mut requests), []);
        leave_field(window, cx);
        let rename = Request::Edit(Edit::RenameMacro {
            profile: id("default"),
            from: "Reload burst".into(),
            to: "Burst".into(),
        });
        assert_eq!(sent(&mut requests), std::slice::from_ref(&rename));
        report(&[rename], &daemon, cx);
        assert!(shows(window, "macro-default-Burst", cx));
        assert!(shows(window, "step-steps-4", cx));

        // A name its profile already has is put back.
        click(window, "macro-name", cx);
        type_over(window, "Signature", cx);
        press(window, "enter", cx);
        assert_eq!(sent(&mut requests), []);
    }

    fn rename(from: &str, to: &str) -> Request {
        Request::Edit(Edit::RenameMacro {
            profile: id("default"),
            from: from.into(),
            to: to.into(),
        })
    }

    /// Buttons take no focus, so the name is still uncommitted when one is clicked.
    #[gpui_kit::test]
    fn delete_right_after_a_new_name_still_deletes(cx: &mut TestAppContext) {
        let (window, mut requests, daemon) = open(cx);
        click(window, "macro-name", cx);
        type_over(window, "Burst", cx);
        click(window, "delete-macro", cx);
        assert_eq!(sent(&mut requests), [rename("Reload burst", "Burst")]);
        assert!(listed(window, "G9 in Shooter", cx));
        click(window, "dialog-confirm", cx);
        assert_eq!(sent(&mut requests), [set_macro("Burst", None)]);

        // One nothing runs: both go at once, and the editor moves on once they are reported.
        report(
            &[rename("Reload burst", "Burst"), set_macro("Burst", None)],
            &daemon,
            cx,
        );
        click(window, "macro-default-Signature", cx);
        click(window, "macro-name", cx);
        type_over(window, "Sig", cx);
        click(window, "delete-macro", cx);
        let both = [rename("Signature", "Sig"), set_macro("Sig", None)];
        assert_eq!(sent(&mut requests), both);
        let mut all = vec![rename("Reload burst", "Burst"), set_macro("Burst", None)];
        all.extend(both);
        report(&all, &daemon, cx);
        // The first one left is on show: Delete acts on it.
        click(window, "delete-macro", cx);
        assert_eq!(sent(&mut requests), [set_macro("Craft stack", None)]);
    }

    #[gpui_kit::test]
    fn a_move_right_after_a_new_name_still_moves(cx: &mut TestAppContext) {
        let (window, mut requests, _daemon) = open(cx);
        click(window, "macro-name", cx);
        type_over(window, "Burst", cx);
        click(window, "macro-into", cx);
        for _ in 0..3 {
            press(window, "down", cx);
        }
        press(window, "enter", cx);
        assert_eq!(sent(&mut requests), [rename("Reload burst", "Burst")]);
        click(window, "dialog-confirm", cx);
        let moved = Edit::MoveMacro {
            name: "Burst".into(),
            from: id("default"),
            to: id("racing"),
        };
        assert_eq!(sent(&mut requests), [Request::Edit(moved)]);
    }

    #[gpui_kit::test]
    fn the_kind_segments_change_only_what_they_can(cx: &mut TestAppContext) {
        let (window, mut requests, _daemon) = open(cx);
        let segment = |label: &'static str| {
            let kind = std::sync::Arc::new("macro-kind".into());
            gpui_kit::ElementId::NamedChild(kind, label.into())
        };
        let mut tap = |label| {
            cx.update_window(window, |_, window, cx| window.click(segment(label), cx))
                .unwrap();
            cx.run_until_parked();
            sent(&mut requests)
        };
        assert_eq!(tap("Text"), []);
        assert_eq!(tap("Repeat while held"), []);
        let Request::Edit(Edit::SetMacro { def, .. }) = reload(|_| {}) else {
            unreachable!();
        };
        let Some(MacroDef::WhileHeld { steps }) = def else {
            unreachable!();
        };
        let toggle = set_macro("Reload burst", Some(MacroDef::Toggle { steps }));
        assert_eq!(tap("Toggle"), [toggle]);
    }

    #[gpui_kit::test]
    fn moving_it_away_from_its_button_asks_first(cx: &mut TestAppContext) {
        let (window, mut requests, _daemon) = open(cx);
        // The rows are the profiles by id: browser, default, desktop, games, racing, ...
        let pick = |steps: usize, cx: &mut TestAppContext| {
            click(window, "macro-into", cx);
            for _ in 0..steps {
                press(window, "down", cx);
            }
            press(window, "enter", cx);
        };
        pick(3, cx);
        assert_eq!(sent(&mut requests), []);
        assert!(shows(window, "dialog-confirm", cx));
        assert!(listed(window, "G9 in Shooter", cx));
        click(window, "dialog-confirm", cx);
        let moved = Edit::MoveMacro {
            name: "Reload burst".into(),
            from: id("default"),
            to: id("racing"),
        };
        assert_eq!(sent(&mut requests), [Request::Edit(moved)]);
    }
}
