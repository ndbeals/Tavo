//! 26: New profile.

use std::rc::Rc;

use gpui_kit::*;

use crate::model::{Edit, ProfileId, profile_labels};
use crate::protocol::Request;
use crate::session::Session;
use crate::theme::ActivePalette as _;
use crate::widgets::{
    ButtonKind, DialogHandle, DialogNow, DialogSpec, IndexPath, InputState, Select, SelectState,
    TextInput, dialog_is_open, open_dialog,
};

/// The id a profile called `name` gets, none of `existing`; `None` for a blank name.
pub fn new_id(name: &str, existing: &[ProfileId]) -> Option<ProfileId> {
    if name.trim().is_empty() {
        return None;
    }
    let words = name.to_ascii_lowercase();
    let words = words.split(|c: char| !c.is_ascii_alphanumeric() && c != '_');
    let mut slug = words
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    // Leaves room for a number. All ASCII, so any cut is a whole character.
    slug.truncate(56);
    let slug = match slug.trim_end_matches('-') {
        "" => "profile",
        slug => slug,
    };
    let numbered = (2..).map(|n| format!("{slug}-{n}"));
    std::iter::once(slug.to_owned())
        .chain(numbered)
        // A Windows device name is no id.
        .filter_map(|id| ProfileId::new(id).ok())
        .find(|id| !existing.contains(id))
}

/// The id `name` would get now.
fn free_id(session: &Entity<Session>, name: &str, cx: &App) -> Option<ProfileId> {
    let profiles = session.read(cx).state().profiles.as_ref()?;
    let existing: Vec<ProfileId> = profiles.list.iter().map(|p| p.id.clone()).collect();
    new_id(name, &existing)
}

/// Asks for a name and a parent, `parent` to begin with, then creates the profile. `name` fills
/// the field.
pub fn open(
    session: &Entity<Session>,
    parent: ProfileId,
    name: &str,
    window: &mut Window,
    cx: &mut App,
) {
    if dialog_is_open(window, cx) {
        return;
    }
    let Some(profiles) = &session.read(cx).state().profiles else {
        return;
    };
    let rows = profile_labels(&profiles.list);
    let at = rows.iter().position(|(id, _)| *id == parent);
    let labels: Vec<SharedString> = rows.iter().map(|(_, l)| l.clone().into()).collect();
    let name = name.to_owned();
    let field = cx.new(|cx| {
        let mut field = InputState::new(window, cx);
        field.set_value(name, window, cx);
        field
    });
    let parents = cx.new(|cx| SelectState::new(labels, at.map(IndexPath::new), window, cx));
    let (typed, picked) = (field.clone(), parents.clone());
    let (asked, named) = (session.clone(), field.clone());
    let spec = DialogSpec {
        title: "New profile".into(),
        body: Rc::new(move |_, cx| {
            let muted = cx.palette().muted_text;
            let row = |label: &'static str, id: &'static str, control: AnyElement| {
                div()
                    .h(px(36.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(div().w(px(110.)).text_color(muted).child(label))
                    .child(div().id(id).test_support().w(px(260.)).child(control))
            };
            let name = TextInput::new(&typed).into_any_element();
            let parent = Select::new(&picked).into_any_element();
            div()
                .child(row("Name", "new-name", name))
                .child(row("Inherits from", "new-parent", parent))
                .into_any_element()
        }),
        left: None,
        confirm: Some(("Create".into(), ButtonKind::Primary)),
        live: Some(Rc::new(move |cx| DialogNow {
            title: "New profile".into(),
            confirm: Some("Create".into()),
            enabled: free_id(&asked, &named.read(cx).value(), cx).is_some(),
            alone: false,
        })),
        on_confirm: None,
        handle: DialogHandle::default(),
        enter_needs_focus: false,
        width: px(420.),
    };
    let answer = open_dialog(window, cx, spec);
    field.update(cx, |field, cx| field.focus(window, cx));
    let session = session.clone();
    cx.spawn(async move |cx| {
        if !answer.await {
            return;
        }
        cx.update(|cx| {
            let name = field.read(cx).value().trim().to_owned();
            let Some(id) = free_id(&session, &name, cx) else {
                return;
            };
            let picked = parents.read(cx).selected_index(cx);
            let parent = picked
                .and_then(|at| rows.get(at.row))
                .map(|(id, _)| id.clone());
            let edit = Edit::CreateProfile {
                id,
                name: Some(name),
                // No parent is `default`.
                parent: parent.filter(|parent| *parent != ProfileId::default_id()),
            };
            // Sent at once. shortcut: a refused one says nothing until notices (Task 22).
            drop(session.update(cx, |s, cx| s.request(Request::Edit(edit), cx)));
        });
    })
    .detach();
}
