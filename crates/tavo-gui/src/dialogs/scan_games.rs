//! 22, 27: Scan for games. One dialog: looking, then what was found (or nothing). Creating the
//! ticked games' profiles is one change, and nothing is sent unless it is confirmed.

use std::collections::BTreeSet;
use std::rc::Rc;

use gpui_kit::*;

use crate::assets::MONO_FONT;
use crate::dialogs::new_profile::new_id;
use crate::model::ProfileId;
use crate::protocol::{Change, Game, NewProfile, Reply, Request, Store};
use crate::session::Session;
use crate::theme::ActivePalette as _;
use crate::widgets::{
    ButtonKind, Checkbox, DialogHandle, DialogNow, DialogSpec, Spinner, Tag, TagKind,
    dialog_is_open, open_dialog,
};

struct Scan {
    /// `None` until the daemon answers.
    found: Option<Result<Vec<Game>, SharedString>>,
    /// Rows of `found` the user unticked.
    unticked: BTreeSet<usize>,
}

impl Scan {
    fn games(&self) -> &[Game] {
        match &self.found {
            Some(Ok(games)) => games,
            _ => &[],
        }
    }

    /// The games a confirm makes profiles for.
    fn chosen(&self) -> Vec<Game> {
        (self.games().iter().enumerate())
            .filter(|(ix, game)| game.profile.is_none() && !self.unticked.contains(ix))
            .map(|(_, game)| game.clone())
            .collect()
    }

    fn now(&self) -> DialogNow {
        let looking = DialogNow {
            title: "Scanning for games".into(),
            confirm: None,
            enabled: false,
            alone: false,
        };
        let close = |title: &'static str| DialogNow {
            title: title.into(),
            confirm: Some("Close".into()),
            enabled: true,
            alone: true,
        };
        match &self.found {
            None => looking,
            Some(Err(_)) => close("Couldn't scan for games"),
            Some(Ok(games)) if games.is_empty() => close("No games found"),
            Some(Ok(games)) => {
                let new = self.chosen().len();
                DialogNow {
                    title: format!("Found {}", count(games.len(), "game")).into(),
                    confirm: Some(format!("Create {}", count(new, "profile")).into()),
                    enabled: new > 0,
                    alone: false,
                }
            }
        }
    }
}

fn count(n: usize, what: &str) -> String {
    let s = if n == 1 { "" } else { "s" };
    format!("{n} {what}{s}")
}

/// An install folder as a link keeps it: with its trailing `\`.
fn folder(game: &Game) -> Option<String> {
    let dir = game.dir.to_str()?.trim_end_matches('\\');
    Some(format!(r"{dir}\"))
}

/// The one change that gives each of `games` a profile under Games, creating that first if there
/// is none; `None` with no game to add.
fn create(mut existing: Vec<ProfileId>, games: &[Game]) -> Option<Change> {
    let parent = ProfileId::new("games").ok()?;
    let mut profiles = Vec::new();
    if !existing.contains(&parent) {
        existing.push(parent.clone());
        profiles.push(NewProfile {
            id: parent.clone(),
            name: "Games".into(),
            parent: ProfileId::default_id(),
            apps: Vec::new(),
        });
    }
    let under = profiles.len();
    for game in games {
        let (Some(id), Some(app)) = (new_id(&game.name, &existing), folder(game)) else {
            continue;
        };
        existing.push(id.clone());
        profiles.push(NewProfile {
            id,
            name: game.name.clone(),
            parent: parent.clone(),
            apps: vec![app],
        });
    }
    (profiles.len() > under).then_some(Change::CreateProfiles { profiles })
}

/// Asks for a scan, then offers a profile for each game found. `unticked` rows begin unticked.
pub fn open(
    session: &Entity<Session>,
    unticked: BTreeSet<usize>,
    window: &mut Window,
    cx: &mut App,
) {
    if dialog_is_open(window, cx) || session.read(cx).state().profiles.is_none() {
        return;
    }
    let scan = cx.new(|_| Scan {
        found: None,
        unticked,
    });
    let handle = DialogHandle::default();
    let (shown, asked, noted) = (scan.clone(), scan.clone(), scan.clone());
    let spec = DialogSpec {
        // `live` says what shows.
        title: SharedString::default(),
        body: Rc::new(move |_, cx| body(&shown, cx)),
        left: Some(Rc::new(move |_, cx| {
            let muted = cx.palette().muted_text;
            let found = !noted.read(cx).games().is_empty();
            let note = found.then_some("New profiles go under Games.");
            div()
                .text_size(px(12.))
                .text_color(muted)
                .children(note)
                .into_any_element()
        })),
        confirm: Some(("Close".into(), ButtonKind::Primary)),
        live: Some(Rc::new(move |cx| asked.read(cx).now())),
        on_confirm: None,
        handle: handle.clone(),
        enter_needs_focus: false,
        width: px(600.),
    };
    let answer = open_dialog(window, cx, spec);

    // Its own error shows in the dialog.
    let reply = session.update(cx, |s, cx| s.request_quiet(Request::ScanGames, cx));
    let waiting = scan.downgrade();
    window
        .spawn(cx, async move |cx| {
            let found = match reply.await {
                Ok(Reply::Games(games)) => Ok(games),
                Ok(_) => Err("The daemon didn't say what it found.".into()),
                Err(error) => Err(error.message.into()),
            };
            // A reply to a dialog that was left changes nothing.
            if !handle.is_open() {
                return;
            }
            let _ = waiting.update_in(cx, |scan, window, _| {
                scan.found = Some(found);
                window.refresh();
            });
        })
        .detach();

    let session = session.downgrade();
    cx.spawn(async move |cx| {
        if !answer.await {
            return;
        }
        let games = cx.update(|cx| scan.read(cx).chosen());
        // The session is gone only with the window.
        let _ = session.update(cx, |session, cx| {
            let Some(profiles) = &session.state().profiles else {
                return;
            };
            let existing = profiles.list.iter().map(|p| p.id.clone()).collect();
            if let Some(change) = create(existing, &games) {
                drop(session.request(Request::Change(change), cx));
            }
        });
    })
    .detach();
}

fn body(scan: &Entity<Scan>, cx: &mut App) -> AnyElement {
    let p = cx.palette().clone();
    let state = scan.read(cx);
    let note = |text: SharedString| div().text_color(p.muted_text).child(text);
    match &state.found {
        None => div()
            .py(px(8.))
            .flex()
            .items_center()
            .gap(px(8.))
            .child(Spinner::new())
            .child("Looking in Steam, Epic, GOG, Xbox…")
            .into_any_element(),
        Some(Err(error)) => note(error.clone()).into_any_element(),
        Some(Ok(games)) if games.is_empty() => {
            note("No games found in Steam, Epic, GOG or Xbox libraries.".into()).into_any_element()
        }
        Some(Ok(games)) => {
            let rows = games
                .iter()
                .enumerate()
                .map(|(ix, game)| row(scan, ix, game, cx));
            let rows: Vec<AnyElement> = rows.collect();
            div()
                .child(note(
                    "In Steam, Epic, GOG and Xbox libraries. Each checked game becomes a profile."
                        .into(),
                ))
                // The rows run from edge to edge, down to the footer.
                .child(div().mt(px(10.)).mx(px(-16.)).mb(px(-16.)).children(rows))
                .into_any_element()
        }
    }
}

fn row(scan: &Entity<Scan>, ix: usize, game: &Game, cx: &App) -> AnyElement {
    let p = cx.palette();
    let has = game.profile.is_some();
    let ticked = has || !scan.read(cx).unticked.contains(&ix);
    let store = match game.store {
        Store::Steam => "Steam",
        Store::Epic => "Epic",
        Store::Gog => "GOG",
        Store::Xbox => "Xbox",
    };
    let label = match has {
        true => format!("{}, has a profile", game.name),
        false => game.name.clone(),
    };
    let scan = scan.clone();
    // Not the whole row: the kit already fades a disabled box, and fading it twice loses its tick.
    let dim = if has { 0.5 } else { 1. };
    div()
        .id(("game-row", ix))
        .role(Role::ListItem)
        .aria_label(label)
        .test_support()
        .h(px(40.))
        .px(px(16.))
        .flex()
        .items_center()
        .gap(px(8.))
        .border_t_1()
        .border_color(p.border)
        .child(Checkbox::new(("game", ix), ticked).disabled(has).on_change(
            move |on, window, cx| {
                scan.update(cx, |scan, _| match on {
                    true => drop(scan.unticked.remove(&ix)),
                    false => drop(scan.unticked.insert(ix)),
                });
                window.refresh();
            },
        ))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .opacity(dim)
                .child(
                    div()
                        .line_height(px(16.))
                        .truncate()
                        .child(game.name.clone()),
                )
                .child(
                    div()
                        .font_family(MONO_FONT)
                        .text_size(px(11.))
                        .line_height(px(14.))
                        .text_color(p.muted_text)
                        .truncate()
                        .children(folder(game)),
                ),
        )
        .children(has.then(|| {
            div()
                .text_size(px(12.))
                .text_color(p.muted_text)
                .child("has a profile")
        }))
        .child(
            div()
                .opacity(dim)
                .child(Tag::new(TagKind::Neutral, store).mono()),
        )
        .into_any_element()
}
