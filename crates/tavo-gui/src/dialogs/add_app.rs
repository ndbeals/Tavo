//! 26: Add app or folder: a running one, or one picked in the file dialog.

use std::path::Path;
use std::rc::Rc;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::assets::MONO_FONT;
use crate::pages::profiles::section_label;
use crate::protocol::{Reply, Request, RunningApp};
use crate::session::Session;
use crate::theme::ActivePalette as _;
use crate::widgets::{
    Button, ButtonKind, DialogHandle, DialogNow, DialogSpec, Icon, IconName, ListRow,
    dialog_is_open, open_dialog,
};

/// What the dialog is adding to.
pub struct AddTo {
    pub title: SharedString,
    /// What is there already: paths, or bare file names that stand for any path to that file.
    pub taken: Vec<String>,
    /// What a row that is there already says.
    pub there: &'static str,
    /// Whether a whole folder can be added.
    pub folders: bool,
    /// The running app selected to begin with.
    pub selected: Option<String>,
}

/// The link a pick in the file dialog makes: a folder, which keeps its trailing `\`, when one was
/// asked for, else an `.exe`. The file dialog has no type filter, so this checks.
pub fn picked(path: &Path, folder: bool) -> Option<String> {
    let text = path.to_str()?;
    if folder {
        let text = text.trim_end_matches('\\');
        return path.is_dir().then(|| format!(r"{text}\"));
    }
    let exe = path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("exe"));
    (exe && !path.is_dir()).then(|| text.to_owned())
}

fn listed(link: &str, taken: &[String]) -> bool {
    let link = link.to_lowercase();
    let file = link.rsplit('\\').next();
    let mut taken = taken.iter().map(|t| t.to_lowercase());
    taken.any(|t| t == link || Some(t.as_str()) == file)
}

struct Apps {
    to: AddTo,
    /// `None` until the daemon answers.
    running: Option<Result<Vec<RunningApp>, SharedString>>,
    /// Picked in the file dialog, newest first.
    browsed: Vec<String>,
    selected: Option<String>,
    /// Why the last pick wasn't taken.
    refused: Option<&'static str>,
}

impl Apps {
    /// The selection, if it can be added.
    fn addable(&self) -> Option<&String> {
        let selected = self.selected.as_ref();
        selected.filter(|link| !listed(link, &self.to.taken))
    }

    /// Each row's name and link: the picked ones, then the running ones.
    fn rows(&self) -> Vec<(String, String)> {
        let name = |link: &str| {
            let last = link.trim_end_matches('\\').rsplit('\\').next();
            last.unwrap_or(link).to_owned()
        };
        let browsed = self.browsed.iter().map(|link| (name(link), link.clone()));
        let running = self.running.iter().flatten().flatten();
        let running = running
            .map(|app| (app.name.clone(), app.path.display().to_string()))
            .filter(|(_, link)| !self.browsed.contains(link));
        browsed.chain(running).collect()
    }

    fn take(&mut self, path: Option<&Path>, folder: bool) {
        let Some(link) = path.and_then(|path| picked(path, folder)) else {
            self.refused = Some(match folder {
                true => "That isn't a folder.",
                false => "Pick an .exe file.",
            });
            return;
        };
        self.refused = None;
        self.browsed.retain(|had| *had != link);
        self.browsed.insert(0, link.clone());
        self.selected = (!listed(&link, &self.to.taken)).then_some(link);
    }
}

fn browse(apps: &Entity<Apps>, folder: bool, window: &mut Window, cx: &mut App) {
    let paths = cx.prompt_for_paths(PathPromptOptions {
        files: !folder,
        directories: folder,
        multiple: false,
        prompt: Some("Add".into()),
    });
    // Weak: the dialog may be gone by the time the file dialog answers.
    let apps = apps.downgrade();
    window
        .spawn(cx, async move |cx| {
            // Cancelled, or no file dialog to be had.
            let Ok(Ok(Some(paths))) = paths.await else {
                return;
            };
            let _ = apps.update_in(cx, |apps, window, _| {
                apps.take(paths.first().map(|p| p.as_path()), folder);
                window.refresh();
            });
        })
        .detach();
}

/// Resolves with the link to add, or `None` if the dialog was left.
pub fn open(
    session: &Entity<Session>,
    to: AddTo,
    window: &mut Window,
    cx: &mut App,
) -> Task<Option<String>> {
    if dialog_is_open(window, cx) {
        return Task::ready(None);
    }
    let (title, folders) = (to.title.clone(), to.folders);
    let apps = cx.new(|_| Apps {
        selected: to.selected.clone(),
        to,
        running: None,
        browsed: Vec::new(),
        refused: None,
    });
    let asked = session.update(cx, |s, cx| s.request_quiet(Request::RunningApps, cx));
    let waiting = apps.downgrade();
    window
        .spawn(cx, async move |cx| {
            let running = match asked.await {
                Ok(Reply::Apps(apps)) => Ok(apps),
                Ok(_) => Err("The daemon didn't list the running apps.".into()),
                Err(error) => Err(error.message.into()),
            };
            let _ = waiting.update_in(cx, |apps, window, _| {
                apps.running = Some(running);
                window.refresh();
            });
        })
        .detach();

    let (shown, asking, left) = (apps.clone(), apps.clone(), apps.clone());
    let spec = DialogSpec {
        title: title.clone(),
        body: Rc::new(move |_, cx| body(&shown, cx)),
        left: Some(Rc::new(move |_, _| {
            let button = |id: &'static str, label: &'static str, folder| {
                let apps = left.clone();
                Button::new(id, label)
                    .on_click(move |_, window, cx| browse(&apps, folder, window, cx))
            };
            div()
                .flex()
                .gap(px(8.))
                .child(button("browse-app", "Browse for app…", false))
                .children(folders.then(|| button("browse-folder", "Browse for folder…", true)))
                .into_any_element()
        })),
        confirm: Some(("Add".into(), ButtonKind::Primary)),
        live: Some(Rc::new(move |cx| DialogNow {
            title: title.clone(),
            confirm: Some("Add".into()),
            enabled: asking.read(cx).addable().is_some(),
            alone: false,
        })),
        on_confirm: None,
        handle: DialogHandle::default(),
        enter_needs_focus: false,
        width: px(560.),
    };
    let answer = open_dialog(window, cx, spec);
    window.spawn(cx, async move |cx| {
        if !answer.await {
            return None;
        }
        let added = cx.update(|_, cx| apps.read(cx).addable().cloned());
        added.ok().flatten()
    })
}

fn body(apps: &Entity<Apps>, cx: &mut App) -> AnyElement {
    let p = cx.palette().clone();
    let state = apps.read(cx);
    let note = |text: SharedString| div().text_color(p.muted_text).child(text);
    let status = match &state.running {
        None => Some(note("Looking for running apps…".into())),
        Some(Err(error)) => Some(note(error.clone())),
        Some(Ok(running)) => running.is_empty().then(|| note("No running apps.".into())),
    };
    let rows: Vec<AnyElement> = (state.rows().into_iter().enumerate())
        .map(|(ix, (name, link))| {
            let there = listed(&link, &state.to.taken);
            let selected = state.selected.as_ref() == Some(&link);
            let apps = apps.clone();
            let picked = link.clone();
            ListRow::new(("app", ix))
                .h(px(40.))
                .selected(selected)
                .disabled(there)
                .when(there, |row| row.opacity(0.5))
                .when(ix > 0, |row| row.border_t_1().border_color(p.border))
                .on_click(move |_, window, cx| {
                    apps.update(cx, |apps, _| apps.selected = Some(picked.clone()));
                    window.refresh();
                })
                .child(
                    Icon::new(IconName::AppWindow)
                        .size(px(16.))
                        .color(p.muted_text),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .line_height(px(16.))
                                .text_color(p.text)
                                .truncate()
                                .child(name),
                        )
                        .child(
                            div()
                                .font_family(MONO_FONT)
                                .text_size(px(11.))
                                .line_height(px(14.))
                                .text_color(p.muted_text)
                                .truncate()
                                .child(link),
                        ),
                )
                .children(there.then(|| {
                    div()
                        .id(("app-there", ix))
                        .test_support()
                        .text_size(px(12.))
                        .text_color(p.muted_text)
                        .child(state.to.there)
                }))
                .into_any_element()
        })
        .collect();
    let list = (!rows.is_empty()).then(|| {
        div()
            .border_1()
            .border_color(p.border)
            .rounded(px(6.))
            .overflow_hidden()
            .children(rows)
    });
    div()
        .flex()
        .flex_col()
        .gap(px(6.))
        .child(section_label("RUNNING NOW", cx))
        .children(list)
        .children(status)
        .children(state.refused.map(|why| {
            div()
                .id("app-refused")
                .test_support()
                .text_color(p.yellow)
                .child(why)
        }))
        .into_any_element()
}
