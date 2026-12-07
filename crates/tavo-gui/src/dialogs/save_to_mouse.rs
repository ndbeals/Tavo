//! 26: Save to mouse, the one thing in the window that writes flash. A confirm sends one
//! `profile.save` at most: the session lets one save run at a time, whatever dialogs come and go,
//! and nothing is ever sent again on its own.

use std::rc::Rc;
use std::time::SystemTime;

use gpui_kit::*;

use crate::assets::MONO_FONT;
use crate::model::{ProfileId, name_of};
use crate::pages::header::page_state;
use crate::pages::profiles::section_label;
use crate::pages::profiles_vm::changes;
use crate::protocol::{DeviceKind, Edit, LinkStatus, Profiles, Reply, Request};
use crate::session::Session;
use crate::session::notices::Notice;
use crate::theme::ActivePalette as _;
use crate::widgets::{
    ButtonKind, Choice, DialogHandle, DialogNow, DialogSpec, Icon, IconName, IndexPath,
    OnboardDiffList, Select, SelectState, dialog_is_open, open_dialog,
};

/// The first slot a profile other than `default` can take.
const FIRST_SLOT: u8 = 2;

/// The slots `id` can be offered, each with the other profile that is using it.
pub fn slot_choices(profiles: &Profiles, id: &ProfileId) -> Vec<(u8, Option<String>)> {
    (FIRST_SLOT..=5)
        .map(|slot| {
            let mut others = profiles.list.iter().filter(|p| p.id != *id);
            let user = others.find(|p| p.onboard.is_some_and(|on| on.slot == slot));
            (slot, user.map(|p| p.name.clone()))
        })
        .collect()
}

/// Whether `id` can be written to the mouse now.
fn may_save(session: &Session, id: &ProfileId) -> bool {
    let listed = (session.state().profiles.as_ref()).is_some_and(|p| p.details.contains_key(id));
    let mouse = (session.selected_device()).filter(|d| d.kind == DeviceKind::Mouse);
    *session.link() == LinkStatus::Connected
        && listed
        && page_state(session.state(), mouse, id).can_save
}

/// How a save ended.
enum Done {
    Saved,
    /// Saved, but not everything went to the mouse as set.
    Warnings(Vec<String>),
    Failed(String),
    /// Sent and never answered: the mouse may or may not have been written.
    Unknown(String),
}

struct Save {
    session: Entity<Session>,
    id: ProfileId,
    name: String,
    /// The slot select; `default` has none, its slot is 1.
    slots: Option<Entity<SelectState<Vec<Choice>>>>,
    handle: DialogHandle,
    /// Once set, this dialog saves nothing more.
    done: Option<Done>,
}

impl Save {
    /// The slot picked.
    fn slot(&self, cx: &App) -> Option<u8> {
        let Some(slots) = &self.slots else {
            return Some(1);
        };
        let at = slots.read(cx).selected_index(cx)?;
        u8::try_from(at.row).ok().map(|row| row + FIRST_SLOT)
    }

    /// The slot a confirm would save to now; `None` while it can't save.
    fn ready(&self, cx: &App) -> Option<u8> {
        let session = self.session.read(cx);
        if self.done.is_some() || session.saving() || !may_save(session, &self.id) {
            return None;
        }
        let slot = self.slot(cx)?;
        let profiles = session.state().profiles.as_ref()?;
        // Another profile may have taken it since the dialog opened.
        let taken = (slot_choices(profiles, &self.id).into_iter())
            .any(|(other, user)| other == slot && user.is_some());
        (!taken).then_some(slot)
    }

    fn now(&self, cx: &App) -> DialogNow {
        let name = &self.name;
        let (title, confirm) = match &self.done {
            None => {
                let saving = self.session.read(cx).saving();
                let confirm = if saving { "Saving…" } else { "Save" };
                (format!("Save {name} to the mouse?"), confirm)
            }
            Some(Done::Saved) => (format!("Saved {name}"), "Close"),
            Some(Done::Warnings(_)) => (format!("Saved {name}, with warnings"), "Close"),
            Some(Done::Failed(_)) => (format!("Couldn't save {name}"), "Close"),
            Some(Done::Unknown(_)) => (format!("{name} may not have been saved"), "Close"),
        };
        DialogNow {
            title: title.into(),
            confirm: Some(confirm.into()),
            enabled: self.done.is_some() || self.ready(cx).is_some(),
            alone: self.done.is_some(),
        }
    }
}

/// The confirm: `true` closes the dialog, which only the Close after a save does.
fn confirm(save: &Entity<Save>, window: &mut Window, cx: &mut App) -> bool {
    let this = save.read(cx);
    if this.done.is_some() {
        return true;
    }
    let Some(slot) = this.ready(cx) else {
        return false;
    };
    let (session, id, handle) = (this.session.clone(), this.id.clone(), this.handle.clone());
    let name = this.name.clone();
    let current = (session.read(cx).state().profiles.as_ref())
        .and_then(|p| p.details.get(&id))
        .and_then(|d| d.reply.onboard)
        .map(|on| on.slot);
    // `default` has its slot already.
    let change = (this.slots.is_some() && current != Some(slot)).then(|| Edit::SetOnboardSlot {
        profile: id.clone(),
        slot: Some(slot),
    });
    if !session.update(cx, |session, cx| session.claim_save(cx)) {
        return false;
    }
    let save = save.clone();
    // Detached: closing the dialog must not leave the claim taken.
    window
        .spawn(cx, async move |cx| {
            let done = write(&session, id, change, &handle, cx).await;
            // Fails only if the window is gone.
            let _ = cx.update(|window, cx| {
                let saved = matches!(done, Some(Done::Saved));
                // The dialog says how it went; once left, only a notice can.
                let unseen = (!handle.is_open()).then(|| left(&name, done.as_ref()));
                // Set before the claim is given back, so that this dialog can't take it again.
                save.update(cx, |save, _| save.done = done);
                session.update(cx, |session, cx| {
                    session.release_save(cx);
                    if let Some(why) = unseen.flatten() {
                        cx.emit(Notice::WriteFailed(why));
                    }
                });
                if saved {
                    handle.close(window, cx);
                }
                window.refresh();
            });
        })
        .detach();
    false
}

/// What to say of a save whose dialog was left, unless it went well.
fn left(name: &str, done: Option<&Done>) -> Option<String> {
    match done? {
        Done::Saved => None,
        Done::Warnings(warnings) => Some(format!(
            "Saved {name}, with warnings: {}",
            warnings.join("; ")
        )),
        Done::Failed(why) => Some(format!("Couldn't save {name}: {why}")),
        Done::Unknown(why) => Some(format!("{name} may or may not have been saved: {why}")),
    }
}

/// Sets the slot if it is to change, then saves: the save goes only after the slot's reply says it
/// was set. `None`: the dialog was left in between, so nothing was written.
async fn write(
    session: &Entity<Session>,
    id: ProfileId,
    change: Option<Edit>,
    handle: &DialogHandle,
    cx: &mut AsyncWindowContext,
) -> Option<Done> {
    if let Some(change) = change {
        let set = session.update(cx, |s, cx| s.request_quiet(Request::Edit(change), cx));
        if let Err(error) = set.await {
            let why = format!(
                "The slot wasn't set, so nothing was written: {}",
                error.message
            );
            return Some(Done::Failed(why));
        }
        if !handle.is_open() {
            return None;
        }
        if !session.read_with(cx, |s, _| may_save(s, &id)) {
            let why = "The mouse can't be saved to any more, so nothing was written.";
            return Some(Done::Failed(why.into()));
        }
    }
    let saved = session.update(cx, |s, cx| s.request_quiet(Request::SaveToMouse(id), cx));
    Some(match saved.await {
        Ok(Reply::Saved(reply)) if reply.warnings.is_empty() => Done::Saved,
        Ok(Reply::Saved(reply)) => Done::Warnings(reply.warnings),
        Ok(_) => Done::Unknown("The daemon didn't say whether it saved.".into()),
        Err(error) if error.code.is_none() => Done::Unknown(format!(
            "{}. The write may have happened: check the slot before saving again.",
            error.message
        )),
        Err(error) => Done::Failed(error.message),
    })
}

/// Asks, then saves `id` to the mouse.
pub fn open(session: &Entity<Session>, id: ProfileId, window: &mut Window, cx: &mut App) {
    if dialog_is_open(window, cx) {
        return;
    }
    let state = session.read(cx);
    if !may_save(state, &id) {
        return;
    }
    let Some(profiles) = &state.state().profiles else {
        return;
    };
    let name = name_of(&profiles.list, &id);
    let current = (profiles.details.get(&id))
        .and_then(|d| d.reply.onboard)
        .map(|on| on.slot);
    let choices = slot_choices(profiles, &id);
    let slots = (id != ProfileId::default_id()).then(|| {
        // Its own slot, else the first free one.
        let free = choices.iter().find(|(_, user)| user.is_none());
        let wanted = current.or(free.map(|(slot, _)| *slot));
        let at = wanted.and_then(|wanted| choices.iter().position(|(s, _)| *s == wanted));
        let rows: Vec<Choice> = (choices.iter())
            .map(|(slot, user)| match user {
                Some(user) => Choice::new(format!("Slot {slot} · {user}"), true),
                None => Choice::new(format!("Slot {slot}"), false),
            })
            .collect();
        cx.new(|cx| SelectState::new(rows, at.map(IndexPath::new), window, cx))
    });
    let handle = DialogHandle::default();
    let save = cx.new(|_| Save {
        session: session.clone(),
        id,
        name,
        slots,
        handle: handle.clone(),
        done: None,
    });
    let (shown, asked, confirmed) = (save.clone(), save.clone(), save.clone());
    let spec = DialogSpec {
        // `live` says what shows.
        title: SharedString::default(),
        body: Rc::new(move |_, cx| body(&shown, cx)),
        left: None,
        confirm: Some(("Save".into(), ButtonKind::Primary)),
        live: Some(Rc::new(move |cx| asked.read(cx).now(cx))),
        on_confirm: Some(Rc::new(move |window, cx| confirm(&confirmed, window, cx))),
        handle,
        enter_needs_focus: true,
        width: px(500.),
    };
    // The dialog says all it has to itself.
    open_dialog(window, cx, spec).detach();
}

/// A box of rows, 12 mono, hairline between them.
fn rows(lines: Vec<String>, cx: &App) -> Div {
    let border = cx.palette().border;
    let rows = lines.into_iter().enumerate().map(move |(ix, line)| {
        let row = div()
            .id(("save-line", ix))
            .role(Role::ListItem)
            .aria_label(SharedString::from(line.clone()))
            .test_support()
            .min_h(px(28.))
            .px(px(8.))
            .py(px(5.))
            .child(line);
        match ix {
            0 => row,
            _ => row.border_t_1().border_color(border),
        }
    });
    div()
        .border_1()
        .border_color(border)
        .rounded(px(6.))
        .font_family(MONO_FONT)
        .text_size(px(12.))
        .line_height(px(17.))
        .children(rows)
}

fn body(save: &Entity<Save>, cx: &mut App) -> AnyElement {
    let p = cx.palette().clone();
    let save = save.read(cx);
    let note = |text: SharedString| {
        div()
            .id("save-note")
            .role(Role::Label)
            .aria_label(text.clone())
            .test_support()
            .child(text)
    };
    match &save.done {
        Some(Done::Saved) => return note("The mouse has it.".into()).into_any_element(),
        Some(Done::Failed(why) | Done::Unknown(why)) => {
            return note(why.clone().into())
                .text_color(p.red)
                .into_any_element();
        }
        Some(Done::Warnings(warnings)) => {
            return div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(
                    note("Not everything went to the mouse as set:".into())
                        .text_color(p.muted_text),
                )
                .child(rows(warnings.clone(), cx))
                .into_any_element();
        }
        None => {}
    }
    let session = save.session.read(cx);
    let profiles = session.state().profiles.as_ref();
    let detail = profiles.and_then(|p| p.details.get(&save.id));
    let lines: Vec<String> = (detail.map(changes).unwrap_or_default().into_iter())
        .map(|row| match row.value.is_empty() {
            true => row.label,
            false => format!("{} · {}", row.label, row.value),
        })
        .collect();
    // Why Save is dim, when it isn't because a save is running.
    let why = if session.saving() {
        None
    } else if !may_save(session, &save.id) {
        Some("The mouse can't be saved to right now.")
    } else if save.ready(cx).is_none() {
        Some("Pick a free slot. If none is free, another profile has to give one up.")
    } else {
        None
    };
    let slot = match &save.slots {
        Some(slots) => div()
            .w(px(120.))
            .child(Select::new(slots).placeholder("None free"))
            .into_any_element(),
        None => div().child("Slot 1").into_any_element(),
    };
    // What the slot holds against what this save writes: only for the slot the profile has now.
    let current = detail.and_then(|d| d.reply.onboard).map(|on| on.slot);
    let picked = save.slot(cx);
    let diff = detail.and_then(|d| d.reply.onboard_diff.as_ref());
    let compared = diff.filter(|_| current.is_some() && current == picked);
    let moved = diff.is_some() && !compared.is_some();
    let list = match (compared, lines.is_empty()) {
        (Some(diff), _) => div()
            .id("save-diff")
            .test_support()
            .child(OnboardDiffList::new(diff, SystemTime::now()))
            .into_any_element(),
        (None, true) => div()
            .text_color(p.muted_text)
            .child("Nothing of its own.")
            .into_any_element(),
        (None, false) => rows(lines, cx).into_any_element(),
    };
    div()
        .flex()
        .flex_col()
        .child(
            div()
                .h(px(36.))
                .flex()
                .items_center()
                .gap(px(8.))
                .child(
                    div()
                        .w(px(110.))
                        .text_color(p.muted_text)
                        .child("On-board slot"),
                )
                .child(div().id("save-slot").test_support().child(slot)),
        )
        .child(
            section_label("WHAT CHANGES ON THE MOUSE", cx)
                .mt(px(6.))
                .mb(px(6.)),
        )
        .child(list)
        .children(moved.then(|| {
            let text = "Another slot is written over without being compared: what it holds now isn't known here.";
            note(text.into())
                .id("save-moved")
                .mt(px(6.))
                .text_size(px(12.))
                .text_color(p.muted_text)
        }))
        .child(
            div()
                .mt(px(8.))
                .flex()
                .items_center()
                .gap(px(6.))
                .text_size(px(12.))
                .text_color(p.yellow)
                .child(Icon::new(IconName::Cpu).size(px(15.)))
                .child("Writes to the mouse's flash memory"),
        )
        .children(why.map(|why| {
            note(why.into())
                .mt(px(8.))
                .text_size(px(12.))
                .text_color(p.muted_text)
        }))
        .into_any_element()
}
