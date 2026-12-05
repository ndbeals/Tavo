//! 26: Delete profile.

use gpui_kit::*;

use crate::model::{ProfileId, name_of};
use crate::pages::header::refuses_edits;
use crate::protocol::{Change, Request};
use crate::session::{Session, State};
use crate::widgets::{ConfirmSpec, confirm, dialog_is_open};

/// What deleting `profile` does to its `children`, who move up to `parent`.
pub fn delete_message(profile: &str, children: &[String], parent: &str) -> String {
    let what = match children {
        [] => format!("{profile} is removed."),
        [one] => format!("Its child {one} moves up to {parent}."),
        [rest @ .., last] => {
            let rest = rest.join(", ");
            format!("Its children {rest} and {last} move up to {parent}.")
        }
    };
    format!("{what} You can undo this.")
}

/// Whether `id` is there to delete: not `default`, and its file takes edits.
fn deletable(state: &State, id: &ProfileId) -> bool {
    let listed = (state.profiles.as_ref()).is_some_and(|p| p.details.contains_key(id));
    let file = format!("{id}.toml");
    listed && *id != ProfileId::default_id() && !refuses_edits(state, &["profiles", &file])
}

/// Asks, then deletes `id`.
pub fn open(session: &Entity<Session>, id: ProfileId, window: &mut Window, cx: &mut App) {
    if dialog_is_open(window, cx) {
        return;
    }
    let state = session.read(cx).state();
    let Some(profiles) = &state.profiles else {
        return;
    };
    if !deletable(state, &id) {
        return;
    }
    let name = name_of(&profiles.list, &id);
    let mut children: Vec<String> = (profiles.list.iter())
        .filter(|p| p.parent.as_ref() == Some(&id))
        .map(|p| p.name.clone())
        .collect();
    // The tree's order.
    children.sort();
    let parent = (profiles.list.iter())
        .find(|p| p.id == id)
        .and_then(|p| p.parent.clone())
        .unwrap_or_else(ProfileId::default_id);
    let parent = name_of(&profiles.list, &parent);
    let spec = ConfirmSpec {
        title: format!("Delete {name}?").into(),
        body: delete_message(&name, &children, &parent).into(),
        items: Vec::new(),
        confirm_label: "Delete".into(),
        destructive: true,
        enter_needs_focus: true,
    };
    let answer = confirm(window, cx, spec);
    let session = session.downgrade();
    cx.spawn(async move |cx| {
        if !answer.await {
            return;
        }
        // The session is gone only with the window.
        let _ = session.update(cx, |session, cx| {
            if deletable(session.state(), &id) {
                let change = Change::DeleteProfile { profile: id };
                // Sent at once. shortcut: a refused one says nothing until notices (Task 22).
                drop(session.request(Request::Change(change), cx));
            }
        });
    })
    .detach();
}
