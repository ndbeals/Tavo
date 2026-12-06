//! The Settings page: a section list beside one scrolling form. Every control applies at once.

use std::path::PathBuf;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::header::{page_header, refuses_edits};
use super::profiles::section_label;
use super::settings_vm::{
    BATTERY_POLL_MINUTES, LOG_LEVELS, Number, Section, holds, marked_section, parse_bounded,
    sections, stamp,
};
use tavo_ipc::ConfigStatus;

use crate::assets::MONO_FONT;
use crate::dialogs::add_app::{self, AddTo};
use crate::dialogs::confirm as confirms;
use crate::model::{ProfileId, profile_labels};
use crate::protocol::{
    Backup, DeviceSwitcher, DpiOnSwitch, Edit, IconStyle, Profiles, Reply, Request, Settings,
};
use crate::session::Session;
use crate::theme::{ActivePalette as _, Palette};
use crate::widgets::{
    Button, ConfirmSpec, Icon, IconName, IndexPath, InputEvent, InputState, ListRow, NoticeKind,
    NumberField, Segmented, Select, SelectEvent, SelectState, SettingRow, Switch, confirm,
    mono_tooltip, notice,
};

/// Where the daemon writes its logs; the window sets it at start.
pub struct LogDir(pub PathBuf);

impl Global for LogDir {}

/// What a fake build or a test was asked to open: neither opens a real folder.
#[cfg(any(test, feature = "fake"))]
#[derive(Default)]
pub struct Opened(#[cfg_attr(not(test), allow(dead_code))] pub Vec<PathBuf>);

#[cfg(any(test, feature = "fake"))]
impl Global for Opened {}

#[cfg(not(any(test, feature = "fake")))]
pub fn open_folder(path: PathBuf, cx: &mut App) {
    cx.open_with_system(&path);
}

#[cfg(any(test, feature = "fake"))]
pub fn open_folder(path: PathBuf, cx: &mut App) {
    cx.default_global::<Opened>().0.push(path);
}

fn said(icon: IconName, what: &'static str, window: &mut Window, cx: &mut App) {
    notice(window, cx, NoticeKind::Info, icon, what, None);
}

/// A test's clipboard is the test platform's own.
#[cfg(any(test, not(feature = "fake")))]
fn copy_text(text: String, cx: &mut App) {
    cx.write_to_clipboard(ClipboardItem::new_string(text));
}

/// A fake build leaves the computer's clipboard alone: what it has is sample data.
#[cfg(all(feature = "fake", not(test)))]
fn copy_text(_: String, _: &mut App) {}

type PickerState = SelectState<Vec<SharedString>>;

/// The selects, in the order of `SettingsPage::selects`.
const THEME: usize = 0;
const POLL: usize = 1;
const LOG: usize = 2;
const LOCK: usize = 3;

const NO_LOCK: &str = "Off";

/// What a select was filled with.
#[derive(PartialEq)]
struct Rows {
    labels: Vec<SharedString>,
    picked: Option<usize>,
}

impl Rows {
    /// `labels` with `current` picked, added at the end if it isn't one of them: a value from a hand
    /// edit still shows.
    fn with(mut labels: Vec<SharedString>, current: SharedString) -> Rows {
        let found = labels.iter().position(|l| *l == current);
        let picked = found.unwrap_or_else(|| {
            labels.push(current);
            labels.len() - 1
        });
        Rows {
            labels,
            picked: Some(picked),
        }
    }
}

/// The lighting lock's rows after [`NO_LOCK`].
fn lock_labels(session: &Session) -> Vec<(ProfileId, SharedString)> {
    let Some(profiles) = &session.state().profiles else {
        return Vec::new();
    };
    profile_labels(&profiles.list)
        .into_iter()
        .map(|(id, label)| match label == NO_LOCK {
            true => (id.clone(), format!("{label} ({id})").into()),
            false => (id, label.into()),
        })
        .collect()
}

fn minutes(n: u16) -> SharedString {
    format!("{n} min").into()
}

pub struct SettingsPage {
    session: Entity<Session>,
    selects: [Entity<PickerState>; 4],
    /// `None` makes the next sync fill the selects again.
    rows: Option<[Rows; 4]>,
    /// In [`Number::ALL`]'s order.
    numbers: [Entity<InputState>; 4],
    /// What each number field was filled with.
    filled: [String; 4],
    /// The settings with the changes not yet answered, which the next change builds on: each one
    /// sends them all, so it would otherwise undo the one before it.
    pending: Option<Settings>,
    unanswered: usize,
    /// `None` until the list is answered.
    backups: Option<Result<Vec<Backup>, SharedString>>,
    /// While the page is open: the profiles and file status the list was asked for with. Saving a
    /// file makes a backup, so a change to either asks again.
    listed_for: Option<(Option<Profiles>, Option<ConfigStatus>)>,
    /// The section clicked last.
    section: Section,
    /// The form was scrolled by hand since the last click.
    scrolled: bool,
    scroll: ScrollHandle,
    _subscriptions: Vec<Subscription>,
}

impl SettingsPage {
    pub fn new(session: Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let selects: [Entity<PickerState>; 4] =
            std::array::from_fn(|_| cx.new(|cx| PickerState::new(Vec::new(), None, window, cx)));
        let numbers: [Entity<InputState>; 4] =
            std::array::from_fn(|_| cx.new(|cx| InputState::new(window, cx)));
        let mut subscriptions = vec![
            cx.observe_in(&session, window, |this, _, window, cx| {
                this.sync(window, cx);
                this.relist_after_save(cx);
                cx.notify();
            }),
            // A change to the themes folder sets the palette again.
            cx.observe_global_in::<Palette>(window, |this, window, cx| this.sync(window, cx)),
        ];
        for (ix, select) in selects.iter().enumerate() {
            let picked = move |this: &mut Self,
                               _: &Entity<PickerState>,
                               event: &SelectEvent<Vec<SharedString>>,
                               window: &mut Window,
                               cx: &mut Context<Self>| {
                if let SelectEvent::Confirm(Some(label)) = event {
                    this.picked(ix, label.clone(), window, cx);
                }
            };
            subscriptions.push(cx.subscribe_in(select, window, picked));
        }
        for (ix, input) in numbers.iter().enumerate() {
            // Typed values go out on Enter or blur, never per keystroke.
            let typed = move |this: &mut Self,
                              _: &Entity<InputState>,
                              event: &InputEvent,
                              window: &mut Window,
                              cx: &mut Context<Self>| {
                if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                    this.commit(ix, window, cx);
                }
            };
            subscriptions.push(cx.subscribe_in(input, window, typed));
        }
        let mut page = SettingsPage {
            session,
            selects,
            rows: None,
            numbers,
            filled: Default::default(),
            pending: None,
            unanswered: 0,
            backups: None,
            listed_for: None,
            section: Section::General,
            scrolled: false,
            scroll: ScrollHandle::new(),
            _subscriptions: subscriptions,
        };
        page.sync(window, cx);
        page
    }

    /// While the page is open, asks for the backups again if the profiles or the files' status
    /// changed. Their first report isn't a change.
    fn relist_after_save(&mut self, cx: &mut Context<Self>) {
        let now = self.files_now(cx);
        let Some(listed) = &mut self.listed_for else {
            return;
        };
        let changed =
            (listed.0.is_some() && listed.0 != now.0) || (listed.1.is_some() && listed.1 != now.1);
        match changed {
            true => self.opened(cx),
            false => *listed = now,
        }
    }

    /// What a backup follows: the profiles and the files' status.
    fn files_now(&self, cx: &App) -> (Option<Profiles>, Option<ConfigStatus>) {
        let state = self.session.read(cx).state();
        (state.profiles.clone(), state.config.clone())
    }

    /// Asks for the backups; the shell calls this each time the page is opened, and the page
    /// again while it's open whenever a file may have been saved.
    pub fn opened(&mut self, cx: &mut Context<Self>) {
        self.listed_for = Some(self.files_now(cx));
        let reply = self.session.update(cx, |session, cx| {
            session.request_quiet(Request::Backups, cx)
        });
        cx.spawn(async move |this, cx| {
            let list = match reply.await {
                Ok(Reply::Backups(list)) => Ok(list),
                Ok(_) => Err("unexpected reply".into()),
                Err(error) => Err(error.message.into()),
            };
            // The window is closing if the page is gone.
            let _ = this.update(cx, |this, cx| {
                this.backups = Some(list);
                cx.notify();
            });
        })
        .detach();
    }

    /// Sends what is typed; the shell calls this as the page is left.
    pub fn leave(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.listed_for = None;
        for ix in 0..Number::ALL.len() {
            self.commit(ix, window, cx);
        }
    }

    fn current(&self, cx: &App) -> Option<Settings> {
        let reported = || {
            let profiles = self.session.read(cx).state().profiles.as_ref();
            profiles.map(|p| p.settings.clone())
        };
        self.pending.clone().or_else(reported)
    }

    /// Fills the selects and fields, where what they should show has changed. A field being typed
    /// in is left alone.
    fn sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(settings) = self.current(cx) else {
            return;
        };
        let daemon = &settings.daemon;
        let themes = crate::theme::themes(cx).into_iter().map(Into::into);
        let polls = BATTERY_POLL_MINUTES.map(minutes);
        let levels = LOG_LEVELS.map(SharedString::from);
        let profiles = lock_labels(self.session.read(cx));
        let locked = (settings.app.lighting_lock.as_ref()).map_or_else(
            || NO_LOCK.into(),
            |id| {
                let found = profiles.iter().find(|(p, _)| p == id);
                found.map_or_else(|| id.to_string().into(), |(_, label)| label.clone())
            },
        );
        let locks = std::iter::once(NO_LOCK.into());
        let locks = locks.chain(profiles.iter().map(|(_, label)| label.clone()));
        let rows = [
            Rows::with(themes.collect(), settings.gui.theme.clone().into()),
            Rows::with(polls.to_vec(), minutes(daemon.battery_poll_minutes)),
            Rows::with(levels.to_vec(), daemon.log_level.clone().into()),
            Rows::with(locks.collect(), locked),
        ];
        if self.rows.as_ref() != Some(&rows) {
            for (select, rows) in self.selects.iter().zip(&rows) {
                select.update(cx, |select, cx| {
                    select.set_items(rows.labels.clone(), window, cx);
                    select.set_selected_index(rows.picked.map(IndexPath::new), window, cx);
                });
            }
            self.rows = Some(rows);
        }
        for (ix, number) in Number::ALL.into_iter().enumerate() {
            let text = number.get(&settings).to_string();
            if self.filled[ix] != text {
                let input = self.numbers[ix].read(cx);
                let typing = input.value() != self.filled[ix].as_str()
                    && input.focus_handle(cx).is_focused(window);
                if !typing {
                    self.set_number(ix, text, window, cx);
                }
            }
        }
    }

    fn set_number(&mut self, ix: usize, text: String, window: &mut Window, cx: &mut Context<Self>) {
        self.filled[ix] = text.clone();
        self.numbers[ix].update(cx, |input, cx| input.set_value(text, window, cx));
    }

    /// Sends what was typed, if it changed and is in bounds; otherwise puts the old text back.
    fn commit(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let typed = self.numbers[ix].read(cx).value();
        if typed == self.filled[ix].as_str() {
            return;
        }
        let number = Number::ALL[ix];
        let (min, max) = number.bounds();
        match parse_bounded(&typed, min, max) {
            Some(value) => {
                self.set_number(ix, value.to_string(), window, cx);
                self.change(|settings| number.set(settings, value), window, cx);
            }
            None => {
                let old = self.filled[ix].clone();
                self.set_number(ix, old, window, cx);
                self.sync(window, cx);
            }
        }
    }

    fn picked(
        &mut self,
        select: usize,
        label: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match select {
            THEME => self.change(|s| s.gui.theme = label.to_string(), window, cx),
            POLL => {
                let number = label.split(' ').next().and_then(|n| n.parse().ok());
                if let Some(minutes) = number {
                    self.change(|s| s.daemon.battery_poll_minutes = minutes, window, cx);
                }
            }
            LOG => self.change(|s| s.daemon.log_level = label.to_string(), window, cx),
            LOCK => {
                let found = lock_labels(self.session.read(cx));
                let profile = found.into_iter().find(|(_, l)| *l == label);
                self.lock(profile.map(|(id, _)| id), window, cx);
            }
            _ => {}
        }
    }

    fn change(
        &mut self,
        edit: impl FnOnce(&mut Settings),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(before) = self.current(cx) else {
            return;
        };
        let mut next = before.clone();
        edit(&mut next);
        if next != before {
            let change = Request::Edit(Edit::SetSettings {
                from: Box::new(before),
                settings: Box::new(next.clone()),
            });
            self.send_change(change, next, window, cx);
        }
    }

    fn lock(&mut self, profile: Option<ProfileId>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mut next) = self.current(cx) else {
            return;
        };
        if next.app.lighting_lock != profile {
            next.app.lighting_lock = profile.clone();
            let change = Request::Edit(Edit::SetLightingLock { profile });
            self.send_change(change, next, window, cx);
        }
    }

    /// `next` is what the settings are once `change` is made.
    fn send_change(
        &mut self,
        change: Request,
        next: Settings,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.pending = Some(next);
        self.unanswered += 1;
        let reply = self.send(change, cx);
        // A refused change leaves the controls showing what was tried, so fill again once all are
        // answered.
        cx.spawn_in(window, async move |this, cx| {
            let _ = reply.await;
            this.update_in(cx, |this, window, cx| {
                this.unanswered -= 1;
                if this.unanswered == 0 {
                    this.pending = None;
                    this.rows = None;
                    this.sync(window, cx);
                    cx.notify();
                }
            })
        })
        .detach();
    }

    fn send(
        &mut self,
        request: Request,
        cx: &mut Context<Self>,
    ) -> Task<Result<Reply, crate::protocol::RequestError>> {
        self.session
            .update(cx, |session, cx| session.request(request, cx))
    }

    fn quit_daemon(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let spec = ConfirmSpec {
            title: "Quit the tavo daemon?".into(),
            body: "The mouse returns to onboard mode.".into(),
            items: Vec::new(),
            confirm_label: "Quit daemon".into(),
            destructive: true,
            enter_needs_focus: false,
        };
        let answer = confirm(window, cx, spec);
        cx.spawn(async move |this, cx| {
            if answer.await {
                let _ = this.update(cx, |this, cx| {
                    this.send(Request::ShutdownDaemon, cx).detach();
                });
            }
        })
        .detach();
    }

    /// "+ Add app": the list holds file names, whatever folder the app was picked from.
    fn add_never_switch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(settings) = self.current(cx) else {
            return;
        };
        let to = AddTo {
            title: "Add an app that never switches profiles".into(),
            taken: settings.daemon.never_switch_apps,
            there: "already listed",
            folders: false,
            selected: None,
        };
        let added = add_app::open(&self.session, to, window, cx);
        cx.spawn_in(window, async move |this, cx| {
            let Some(link) = added.await else {
                return;
            };
            let name = link.rsplit('\\').next().unwrap_or(&link).to_owned();
            // The page is gone only with the window.
            let _ = this.update_in(cx, |this, window, cx| {
                // The file may have broken while the dialog was up.
                if refuses_edits(this.session.read(cx).state(), &["settings.toml"]) {
                    return;
                }
                let add = |s: &mut Settings| s.daemon.never_switch_apps.push(name);
                this.change(add, window, cx);
            });
        })
        .detach();
    }

    fn restore(&mut self, backup: Backup, window: &mut Window, cx: &mut Context<Self>) {
        let answer = confirms::restore(&stamp(backup.taken), window, cx);
        cx.spawn(async move |this, cx| {
            if !answer.await {
                return;
            }
            let restore = Request::RestoreBackup(backup.name);
            let Ok(reply) = this.update(cx, |this, cx| this.send(restore, cx)) else {
                return;
            };
            let _ = reply.await;
            // The restore made a backup of its own.
            let _ = this.update(cx, |this, cx| this.opened(cx));
        })
        .detach();
    }

    fn reset_battery(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let device = self.session.read(cx).selected_device();
        let Some(id) = device.map(|d| d.info.id.clone()) else {
            return;
        };
        let reply = self.send(Request::ResetBatteryHistory(id), cx);
        window
            .spawn(cx, async move |cx| {
                if reply.await.is_ok() {
                    // Fails only once the window is gone.
                    let _ = cx.update(|window, cx| {
                        said(IconName::RotateCcw, "Battery history reset", window, cx)
                    });
                }
            })
            .detach();
    }

    fn copy_report(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let reply = self.send(Request::Diagnostics, cx);
        window
            .spawn(cx, async move |cx| {
                if let Ok(Reply::Report(report)) = reply.await {
                    let _ = cx.update(|window, cx| {
                        copy_text(report, cx);
                        said(IconName::Copy, "Diagnostic report copied", window, cx);
                    });
                }
            })
            .detach();
    }

    fn show_section(&mut self, ix: usize, cx: &mut Context<Self>) {
        self.section = sections()[ix];
        self.scrolled = false;
        self.scroll.scroll_to_top_of_item(ix);
        cx.notify();
    }

    fn section_list(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette().clone();
        let max = self.scroll.max_offset().y;
        let at_end = max > px(0.) && self.scroll.offset().y <= -max + px(1.);
        let marked = marked_section(self.section, self.scrolled, self.scroll.top_item(), at_end);
        let rows = sections().into_iter().enumerate().map(|(ix, section)| {
            let current = section == marked;
            ListRow::new(("section-nav", ix))
                .selected(current)
                .solid()
                .rounded(px(4.))
                .text_color(if current { p.accent } else { p.list_text })
                .on_click(cx.listener(move |this, _, _, cx| this.show_section(ix, cx)))
                .child(section.title())
        });
        div()
            .w(px(160.))
            .flex_none()
            .p(px(8.))
            .flex()
            .flex_col()
            .gap(px(2.))
            .border_r_1()
            .border_color(p.border)
            .children(rows)
    }

    /// A switch for a setting.
    fn switch(
        &self,
        id: &'static str,
        name: &'static str,
        on: bool,
        read_only: bool,
        set: fn(&mut Settings, bool),
        cx: &mut Context<Self>,
    ) -> Switch {
        Switch::new(id, on)
            .name(name)
            .disabled(read_only)
            .on_change(cx.listener(move |this, &on: &bool, window, cx| {
                this.change(|settings| set(settings, on), window, cx)
            }))
    }

    /// A segmented control for a setting: `values` are what the labels set.
    fn segmented<T: Copy + PartialEq + 'static>(
        &self,
        id: &'static str,
        values: &'static [(&'static str, T)],
        current: T,
        read_only: bool,
        set: fn(&mut Settings, T),
        cx: &mut Context<Self>,
    ) -> Segmented {
        let labels: Vec<SharedString> = values.iter().map(|&(label, _)| label.into()).collect();
        let picked = values.iter().position(|&(_, value)| value == current);
        let page = cx.weak_entity();
        Segmented::new(id, &labels, picked.unwrap_or_default())
            .disabled(read_only)
            .on_change(move |ix, window, cx| {
                // The window is closing if the page is gone.
                let _ = page.update(cx, |page, cx| {
                    page.change(|settings| set(settings, values[ix].1), window, cx)
                });
            })
    }

    /// The select at `ix`, `width` wide.
    fn select(&self, id: &'static str, ix: usize, width: f32, read_only: bool) -> impl IntoElement {
        div()
            .id(id)
            .test_support()
            .w(px(width))
            .flex_none()
            .child(Select::new(&self.selects[ix]).disabled(read_only))
    }

    fn number(
        &self,
        id: &'static str,
        number: Number,
        unit: &'static str,
        width: f32,
        read_only: bool,
    ) -> impl IntoElement {
        let ix = Number::ALL.iter().position(|n| *n == number);
        let input = &self.numbers[ix.expect("every number is listed")];
        div()
            .id(id)
            .test_support()
            .w(px(width))
            .flex_none()
            .child(NumberField::new(input).unit(unit).disabled(read_only))
    }

    fn general(
        &self,
        settings: &Settings,
        read_only: bool,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let yellow = cx.palette().yellow;
        let session = self.session.read(cx);
        let autostart = session.state().autostart;
        let config = session.state().config.as_ref();
        let themes = config.map(|c| PathBuf::from(&c.config_dir).join("themes"));
        // The system's state, not a setting: it moves only when the daemon reports it.
        let start = Switch::new("autostart", autostart == Some(true))
            .name("Start with Windows")
            .disabled(autostart.is_none())
            .on_change(cx.listener(|this, &on: &bool, _, cx| {
                this.send(Request::SetAutostart(on), cx).detach();
            }));
        let shield = div()
            .id("uac-shield")
            .tooltip(mono_tooltip("Asks for administrator permission"))
            .child(Icon::new(IconName::Shield).color(yellow));
        let switcher = self.segmented(
            "switcher",
            &[
                ("Automatic", DeviceSwitcher::Automatic),
                ("Rail", DeviceSwitcher::Rail),
                ("Dropdown", DeviceSwitcher::Dropdown),
            ],
            settings.gui.device_switcher,
            read_only,
            |s, value| s.gui.device_switcher = value,
            cx,
        );
        let icons = self.segmented(
            "icons",
            &[
                ("Material", IconStyle::Material),
                ("Lucide", IconStyle::Lucide),
            ],
            settings.gui.icons,
            read_only,
            |s, value| s.gui.icons = value,
            cx,
        );
        let lights = self.switch(
            "lights-off",
            "Lights off when the PC is locked or asleep",
            settings.daemon.lights_off_on_lock,
            read_only,
            |s, on| s.daemon.lights_off_on_lock = on,
            cx,
        );
        let open_themes = Button::new("open-themes", "Open themes folder")
            .ghost()
            .disabled(themes.is_none())
            .on_click(move |_, _, cx| {
                if let Some(path) = &themes {
                    open_folder(path.clone(), cx);
                }
            });
        let quit = Button::new("quit-daemon", "Quit daemon")
            .danger_ghost()
            .on_click(cx.listener(|this, _, window, cx| this.quit_daemon(window, cx)));
        // What's wrong in the themes folder shows here, as nothing else reads that folder.
        let theme_row = match crate::theme::problems(cx).as_slice() {
            [] => SettingRow::new("Theme"),
            [only] => SettingRow::new("Theme").hint(only.clone()),
            [first, rest @ ..] => {
                SettingRow::new("Theme").hint(format!("{first} (and {} more)", rest.len()))
            }
        };
        vec![
            SettingRow::new("Start with Windows")
                .hint(match autostart {
                    Some(_) => "Asks for administrator permission once",
                    None => "Only the default instance starts with Windows",
                })
                .control(start)
                .control(shield)
                .into_any_element(),
            SettingRow::new("Device switcher")
                .hint("Rail when there are two or more devices")
                .control(switcher)
                .into_any_element(),
            theme_row
                .control(self.select("theme", THEME, 160., read_only))
                .control(open_themes)
                .into_any_element(),
            SettingRow::new("Icons").control(icons).into_any_element(),
            SettingRow::new("Lights off when the PC is locked or asleep")
                .hint("Restored after")
                .control(lights)
                .into_any_element(),
            SettingRow::new("Quit tavo daemon")
                .hint("The mouse returns to onboard mode")
                .control(quit)
                .into_any_element(),
        ]
    }

    fn profiles(
        &self,
        settings: &Settings,
        read_only: bool,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let p = cx.palette().clone();
        let auto = self.switch(
            "auto-switch",
            "Automatic switching",
            settings.app.auto_switch,
            read_only,
            |s, on| s.app.auto_switch = on,
            cx,
        );
        let notice = self.switch(
            "notice-switch",
            "Show a notice when the profile switches",
            settings.gui.notice_on_switch,
            read_only,
            |s, on| s.gui.notice_on_switch = on,
            cx,
        );
        let apps = settings.daemon.never_switch_apps.iter().enumerate();
        let apps: Vec<_> = apps
            .map(|(ix, app)| {
                let app = app.clone();
                let name = div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_family(MONO_FONT)
                    .text_size(px(12.))
                    .child(app.clone());
                let remove = Button::icon_only("remove", IconName::Close)
                    .compact()
                    .tooltip(format!("Remove {app}"))
                    .disabled(read_only)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let others =
                            |s: &mut Settings| s.daemon.never_switch_apps.retain(|a| *a != app);
                        this.change(others, window, cx);
                    }));
                div()
                    .when(ix > 0, |row| row.border_t_1().border_color(p.border))
                    .child(
                        ListRow::new(("never-app", ix))
                            .h(px(28.))
                            .pr(px(2.))
                            .child(name)
                            .child(div().id(("never-remove", ix)).test_support().child(remove)),
                    )
            })
            .collect();
        let add = Button::new("add-app", "+ Add app")
            .ghost()
            .disabled(read_only)
            .on_click(cx.listener(|this, _, window, cx| this.add_never_switch(window, cx)));
        let never = div()
            .w(px(360.))
            .flex()
            .flex_col()
            .items_start()
            .gap(px(4.))
            .when(!apps.is_empty(), |column| {
                column.child(boxed(&p).children(apps))
            })
            .child(add);
        let on_switch = self.segmented(
            "on-switch",
            &[
                ("Jump to default DPI stage", DpiOnSwitch::JumpToDefault),
                ("Keep current stage", DpiOnSwitch::KeepStage),
            ],
            settings.daemon.dpi_on_switch,
            read_only,
            |s, value| s.daemon.dpi_on_switch = value,
            cx,
        );
        vec![
            SettingRow::new("Automatic switching")
                .control(auto)
                .into_any_element(),
            SettingRow::new("Wait before switching")
                .control(self.number("wait", Number::Wait, "ms", 110., read_only))
                .into_any_element(),
            SettingRow::new("Show a notice when the profile switches")
                .control(notice)
                .into_any_element(),
            SettingRow::new("Apps that never switch profiles")
                .hint("Overlays, launchers, chat")
                .control(never)
                .into_any_element(),
            SettingRow::new("On a switch")
                .control(on_switch)
                .into_any_element(),
            SettingRow::new("Lighting lock")
                .control(self.select("lighting-lock", LOCK, 160., read_only))
                .into_any_element(),
        ]
    }

    fn devices(
        &self,
        settings: &Settings,
        read_only: bool,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let device = self.session.read(cx).selected_device();
        let has_battery = device.is_some_and(|d| d.battery.is_some());
        let ghub = self.switch(
            "quit-ghub",
            "Quit G HUB automatically when tavo starts",
            settings.daemon.quit_ghub_on_start,
            read_only,
            |s, on| s.daemon.quit_ghub_on_start = on,
            cx,
        );
        // Off limits until the hardware command is confirmed to write only RAM.
        let lights = Switch::new("dpi-lights", settings.daemon.dpi_lights)
            .name("Show the DPI level on the mouse's DPI lights after a change")
            .disabled(true);
        let lights = div()
            .id("dpi-lights-why")
            .test_support()
            .tooltip(mono_tooltip("Not available yet"))
            .child(lights);
        let reset = Button::new("reset-battery", "Reset battery history")
            .disabled(!has_battery)
            .on_click(cx.listener(|this, _, window, cx| this.reset_battery(window, cx)));
        vec![
            SettingRow::new("Warn when the battery is below")
                .control(self.number("battery-warn", Number::BatteryWarn, "%", 110., read_only))
                .into_any_element(),
            SettingRow::new("Check the battery every")
                .control(self.select("battery-poll", POLL, 110., read_only))
                .into_any_element(),
            SettingRow::new("Quit G HUB automatically when tavo starts")
                .control(ghub)
                .into_any_element(),
            SettingRow::new("Show the DPI level on the mouse's DPI lights after a change")
                .control(lights)
                .into_any_element(),
            SettingRow::new("Battery history")
                .hint("After a battery swap")
                .control(reset)
                .into_any_element(),
        ]
    }

    fn backup_list(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette().clone();
        let said = |id: &'static str, text: &'static str| {
            div()
                .id(id)
                .test_support()
                .text_color(p.muted_text)
                .child(text)
                .into_any_element()
        };
        let list = match &self.backups {
            // The answer is on its way.
            None => return div().into_any_element(),
            Some(Err(_)) => return said("backups-unavailable", "Backups aren't available."),
            Some(Ok(list)) if list.is_empty() => {
                return said("backups-empty", "No backups yet.");
            }
            Some(Ok(list)) => list,
        };
        let rows = list.iter().enumerate().map(|(ix, backup)| {
            let of = backup.clone();
            let restore = Button::new(("restore", ix), "Restore").ghost().on_click(
                cx.listener(move |this, _, window, cx| this.restore(of.clone(), window, cx)),
            );
            let taken = div()
                .font_family(MONO_FONT)
                .text_size(px(12.))
                .child(stamp(backup.taken));
            let what = div()
                .flex_1()
                .text_size(px(12.))
                .text_color(p.muted_text)
                .child(holds(backup.settings, backup.profiles));
            div()
                .when(ix > 0, |row| row.border_t_1().border_color(p.border))
                .child(
                    ListRow::new(("backup", ix))
                        .h(px(32.))
                        .pr_0()
                        .child(taken)
                        .child(what)
                        .child(restore),
                )
        });
        boxed(&p).w(px(360.)).children(rows).into_any_element()
    }

    fn files(&self, read_only: bool, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let config = self.session.read(cx).state().config.as_ref();
        let folder = config.map(|c| PathBuf::from(&c.config_dir));
        let open = Button::new("open-config", "Open config folder")
            .ghost()
            .disabled(folder.is_none())
            .on_click(move |_, _, cx| {
                if let Some(path) = &folder {
                    open_folder(path.clone(), cx);
                }
            });
        vec![
            SettingRow::new("Back up every")
                .control(self.number("backup-every", Number::BackupEvery, "min", 110., read_only))
                .into_any_element(),
            SettingRow::new("Keep the last")
                .control(self.number(
                    "backup-keep",
                    Number::BackupKeep,
                    "backups",
                    130.,
                    read_only,
                ))
                .into_any_element(),
            SettingRow::new("Backups")
                .control(self.backup_list(cx))
                .into_any_element(),
            SettingRow::new("Config folder")
                .control(open)
                .into_any_element(),
        ]
    }

    fn advanced(&self, read_only: bool, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let logs = cx.try_global::<LogDir>().map(|dir| dir.0.clone());
        let open = Button::new("open-logs", "Open log folder")
            .ghost()
            .disabled(logs.is_none())
            .on_click(move |_, _, cx| {
                if let Some(path) = &logs {
                    open_folder(path.clone(), cx);
                }
            });
        let copy = Button::new("copy-report", "Copy diagnostic report")
            .on_click(cx.listener(|this, _, window, cx| this.copy_report(window, cx)));
        vec![
            SettingRow::new("Log level")
                .control(self.select("log-level", LOG, 110., read_only))
                .control(open)
                .into_any_element(),
            SettingRow::new("Diagnostic report")
                .hint("Version, config problems, recent log lines; paths removed")
                .control(copy)
                .into_any_element(),
        ]
    }
}

/// The hairline box around a list.
fn boxed(p: &Palette) -> Div {
    div()
        .w_full()
        .border_1()
        .border_color(p.border)
        .rounded(px(6.))
}

impl Render for SettingsPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let header = page_header("Settings", None::<SharedString>, Vec::new(), cx);
        let state = self.session.read(cx).state();
        let read_only = refuses_edits(state, &["settings.toml"]);
        // What the daemon last reported: nothing moves ahead of it.
        let settings = state.profiles.as_ref().map(|p| p.settings.clone());
        let body = settings.map(|settings| {
            let p = cx.palette().clone();
            let last = sections().len() - 1;
            let form = sections().into_iter().enumerate().map(|(ix, section)| {
                let rows = match section {
                    Section::General => self.general(&settings, read_only, cx),
                    Section::Profiles => self.profiles(&settings, read_only, cx),
                    Section::Devices => self.devices(&settings, read_only, cx),
                    Section::Files => self.files(read_only, cx),
                    Section::Advanced => self.advanced(read_only, cx),
                };
                let title = section_label(section.title().to_uppercase(), cx).mb(px(8.));
                let name = SharedString::from(format!("section-{}", section.title()));
                div()
                    .id(name)
                    .test_support()
                    .flex_none()
                    .max_w(px(680.))
                    .px(px(16.))
                    .pt(px(16.))
                    .when(ix == last, |section| section.pb(px(16.)))
                    .child(
                        div()
                            .when(ix > 0, |inner| {
                                inner.pt(px(16.)).border_t_1().border_color(p.border)
                            })
                            .child(title)
                            .children(rows),
                    )
            });
            let form: Vec<_> = form.collect();
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .child(self.section_list(cx))
                .child(
                    div()
                        .id("settings-content")
                        .test_support()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .flex()
                        .flex_col()
                        .overflow_y_scroll()
                        .track_scroll(&self.scroll)
                        .on_scroll(cx.listener(|this, _, _, cx| {
                            this.scrolled = true;
                            cx.notify();
                        }))
                        .text_size(px(13.))
                        .children(form),
                )
        });
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(header)
            .children(body)
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::Arc;

    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{AnyWindowHandle, AppContext as _, ElementId, TestAppContext, px, size};
    use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};

    // Not `super::*`: the module's `gpui_kit::*` would shadow `#[test]`.
    use super::{LogDir, Opened};
    use crate::fake::FakeDaemon;
    use crate::model::{Opening, ProfileId, View};
    use crate::pages::testing::{self, leave_field, press, type_over};
    use crate::protocol::{
        DeviceSwitcher, DpiOnSwitch, Edit, Envelope, IconStyle, Inbound, Reply, Request,
        RequestError, Settings, Update,
    };
    use crate::theme::ActivePalette as _;

    struct Page {
        window: AnyWindowHandle,
        requests: UnboundedReceiver<Envelope>,
        replies: UnboundedSender<Inbound>,
        daemon: FakeDaemon,
    }

    /// Settings on `daemon`, in a window tall enough to show it all, the backups list answered.
    fn open_on(daemon: FakeDaemon, cx: &mut TestAppContext) -> Page {
        let opening = Opening {
            view: View::Settings,
            ..Opening::default()
        };
        let tall = Some(size(px(1280.), px(1700.)));
        let (window, requests, replies) = testing::open_on(&daemon, opening, tall, cx);
        let mut page = Page {
            window,
            requests,
            replies,
            daemon,
        };
        assert_eq!(page.answer(cx), [Request::Backups]);
        page
    }

    fn open(cx: &mut TestAppContext) -> Page {
        open_on(FakeDaemon::seeded(), cx)
    }

    impl Page {
        /// What has been asked for and not answered.
        fn sent(&mut self) -> Vec<Request> {
            testing::sent(&mut self.requests)
        }

        /// Answers everything asked for as the daemon would, and says what it was.
        fn answer(&mut self, cx: &mut TestAppContext) -> Vec<Request> {
            let mut asked = Vec::new();
            while let Ok(Envelope { id, request }) = self.requests.try_recv() {
                asked.push(request.clone());
                for mut message in self.daemon.handle(request) {
                    if let Inbound::Reply { id: to, .. } = &mut message {
                        *to = id;
                    }
                    self.replies.send(message).unwrap();
                }
                cx.run_until_parked();
            }
            asked
        }

        fn click(&self, id: impl Into<ElementId>, cx: &mut TestAppContext) {
            let id = id.into();
            cx.update_window(self.window, |_, window, cx| window.click(id, cx))
                .unwrap();
            cx.run_until_parked();
        }

        /// A segment of the segmented control `control`.
        fn segment(&self, control: &'static str, label: &'static str, cx: &mut TestAppContext) {
            let parent = Arc::new(ElementId::from(control));
            self.click(ElementId::NamedChild(parent, label.into()), cx);
        }

        /// Opens the select in `id` and takes the row `rows` below the picked one.
        fn pick(&self, id: &'static str, rows: i32, cx: &mut TestAppContext) {
            self.click(id, cx);
            let key = if rows < 0 { "up" } else { "down" };
            for _ in 0..rows.abs() {
                press(self.window, key, cx);
            }
            press(self.window, "enter", cx);
        }

        fn type_into(&self, id: &'static str, text: &str, cx: &mut TestAppContext) {
            self.click(id, cx);
            type_over(self.window, text, cx);
        }

        /// (disabled, checked) of an element, if shown.
        fn find(
            &self,
            id: impl Into<ElementId>,
            cx: &mut TestAppContext,
        ) -> Option<(Option<bool>, Option<bool>)> {
            let id = id.into();
            cx.update_window(self.window, |_, window, cx| {
                window.render_frame(cx);
                window.try_find(id).map(|f| (f.disabled(), f.checked()))
            })
            .unwrap()
        }

        fn shows(&self, id: impl Into<ElementId>, cx: &mut TestAppContext) -> bool {
            self.find(id, cx).is_some()
        }

        fn checked(&self, id: &'static str, cx: &mut TestAppContext) -> bool {
            let (_, checked) = self.find(id, cx).expect(id);
            checked.expect("a switch")
        }

        /// The text of the field in `id`.
        fn value(&self, id: &'static str, cx: &mut TestAppContext) -> String {
            cx.update_window(self.window, |_, window, cx| {
                window.render_frame(cx);
                let inside = window.within(id).elements();
                let value = inside.iter().find_map(|e| e.value().map(str::to_owned));
                value.expect("a field")
            })
            .unwrap()
        }

        fn top(&self, id: &'static str, cx: &mut TestAppContext) -> f32 {
            cx.update_window(self.window, |_, window, cx| {
                window.render_frame(cx);
                f32::from(window.find(id).bounds().origin.y)
            })
            .unwrap()
        }

        fn report(&self, update: Update, cx: &mut TestAppContext) {
            self.replies.send(Inbound::Update(update)).unwrap();
            cx.run_until_parked();
        }
    }

    fn set(from: &Settings, settings: &Settings) -> Request {
        Request::Edit(Edit::SetSettings {
            from: Box::new(from.clone()),
            settings: Box::new(settings.clone()),
        })
    }

    fn id(s: &str) -> ProfileId {
        ProfileId::new(s).unwrap()
    }

    /// Nothing answers, so each request also has to carry the changes before it.
    #[gpui_kit::test]
    fn each_control_sends_one_settings_change(cx: &mut TestAppContext) {
        let mut page = open(cx);
        let mut wanted = page.daemon.settings.clone();
        macro_rules! expect {
            ($change:expr) => {{
                let change: fn(&mut Settings) = $change;
                let from = wanted.clone();
                change(&mut wanted);
                assert_eq!(page.sent(), [set(&from, &wanted)]);
            }};
        }

        page.segment("switcher", "Rail", cx);
        expect!(|s| s.gui.device_switcher = DeviceSwitcher::Rail);
        page.segment("icons", "Lucide", cx);
        expect!(|s| s.gui.icons = IconStyle::Lucide);
        page.click("lights-off", cx);
        expect!(|s| s.daemon.lights_off_on_lock = false);
        page.click("auto-switch", cx);
        expect!(|s| s.app.auto_switch = false);
        page.type_into("wait", "300", cx);
        assert_eq!(page.sent(), [], "not per keystroke");
        press(page.window, "enter", cx);
        expect!(|s| s.daemon.switch_delay_ms = 300);
        page.click("notice-switch", cx);
        expect!(|s| s.gui.notice_on_switch = false);
        page.click(("never-remove", 0usize), cx);
        expect!(|s| s.daemon.never_switch_apps = vec!["ExampleLauncher.exe".into()]);
        page.segment("on-switch", "Keep current stage", cx);
        expect!(|s| s.daemon.dpi_on_switch = DpiOnSwitch::KeepStage);
        page.type_into("battery-warn", "20", cx);
        leave_field(page.window, cx);
        expect!(|s| s.daemon.battery_warn_percent = 20);
        page.pick("battery-poll", 1, cx);
        expect!(|s| s.daemon.battery_poll_minutes = 15);
        page.click("quit-ghub", cx);
        expect!(|s| s.daemon.quit_ghub_on_start = true);
        page.type_into("backup-every", "30", cx);
        press(page.window, "enter", cx);
        expect!(|s| s.daemon.backup_minutes = 30);
        page.type_into("backup-keep", "5", cx);
        press(page.window, "enter", cx);
        expect!(|s| s.daemon.backup_keep = 5);
        page.pick("log-level", 1, cx);
        expect!(|s| s.daemon.log_level = "debug".into());
    }

    /// Until the hardware command is known to write only RAM: shown, with the stored value, and
    /// not to be switched.
    #[gpui_kit::test]
    fn the_dpi_lights_switch_is_disabled(cx: &mut TestAppContext) {
        let mut daemon = FakeDaemon::seeded();
        daemon.settings.daemon.dpi_lights = true;
        let mut page = open_on(daemon, cx);
        assert_eq!(page.find("dpi-lights", cx), Some((Some(true), Some(true))));
        page.click("dpi-lights", cx);
        assert_eq!(page.sent(), []);
        cx.update_window(page.window, |_, window, cx| {
            window.hover("dpi-lights-why", cx)
        })
        .unwrap();
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(1));
        cx.run_until_parked();
        assert!(page.shows("tooltip", cx));
    }

    #[gpui_kit::test]
    fn a_typed_number_out_of_bounds_is_dropped(cx: &mut TestAppContext) {
        let mut page = open(cx);
        for bad in ["6000", "abc", ""] {
            page.type_into("wait", bad, cx);
            press(page.window, "enter", cx);
            assert_eq!(page.value("wait", cx), "200", "{bad:?}");
        }
        leave_field(page.window, cx);
        assert_eq!(page.sent(), []);
    }

    #[gpui_kit::test]
    fn leaving_the_page_sends_the_typed_value(cx: &mut TestAppContext) {
        let mut page = open(cx);
        let mut wanted = page.daemon.settings.clone();
        page.type_into("wait", "300", cx);
        page.click("nav-Buttons", cx);
        cx.update_window(page.window, |_, window, cx| window.render_frame(cx))
            .unwrap();
        cx.run_until_parked();
        wanted.daemon.switch_delay_ms = 300;
        assert_eq!(page.sent(), [set(&page.daemon.settings, &wanted)]);
    }

    #[gpui_kit::test]
    fn autostart_row_shows_the_system_state_not_the_click(cx: &mut TestAppContext) {
        let mut page = open(cx);
        assert!(page.checked("autostart", cx));
        page.click("autostart", cx);
        assert_eq!(page.sent(), [Request::SetAutostart(false)]);
        assert!(page.checked("autostart", cx), "moved on the click");
        page.report(Update::Autostart(Some(false)), cx);
        assert!(!page.checked("autostart", cx));
    }

    const MINE: &str = r##"{"themes":[
        {"name":"Mine","mode":"dark","colors":{"tavo.accent":"#000002"}}]}"##;

    /// Picking a theme is all it takes: it shows as soon as the daemon has it, with no save.
    #[gpui_kit::test]
    fn theme_select_applies_at_once(cx: &mut TestAppContext) {
        let mut page = open(cx);
        cx.update(|cx| crate::theme::add_for_test(MINE, cx));
        cx.run_until_parked();
        let accent = |cx: &mut TestAppContext| cx.update(|cx| cx.palette().accent);
        let built_in = accent(cx);

        page.pick("theme", 1, cx);
        let from = page.daemon.settings.clone();
        let mut wanted = from.clone();
        wanted.gui.theme = "Mine".into();
        assert_eq!(page.answer(cx), [set(&from, &wanted), Request::Backups]);
        assert_ne!(accent(cx), built_in);

        // Undo takes it back.
        let out = page.daemon.handle(Request::Undo);
        for message in out {
            if let Inbound::Update(update) = message {
                page.report(update, cx);
            }
        }
        assert_eq!(accent(cx), built_in);
    }

    #[gpui_kit::test]
    fn icon_style_applies_at_once(cx: &mut TestAppContext) {
        // Already Lucide in the first settings the window hears of.
        let mut daemon = FakeDaemon::seeded();
        daemon.settings.gui.icons = IconStyle::Lucide;
        let mut page = open_on(daemon, cx);
        let gauge = |cx: &mut TestAppContext| {
            cx.update(|cx| crate::widgets::icon_path("icons/gauge.svg", cx))
        };
        assert_eq!(gauge(cx).as_ref(), "icons/gauge.svg");

        page.segment("icons", "Material", cx);
        // the edit, then the backups again, as it saved the file
        assert_eq!(page.answer(cx).len(), 2);
        assert_eq!(gauge(cx).as_ref(), "icons/material/speed.svg");
    }

    #[gpui_kit::test]
    fn lighting_lock_row_sets_the_setting(cx: &mut TestAppContext) {
        let mut page = open(cx);
        let lock = |profile| Request::Edit(Edit::SetLightingLock { profile });
        // "Off", then the profiles by id: browser first.
        // each edit saves the file, so the backups are asked for again
        page.pick("lighting-lock", 1, cx);
        assert_eq!(
            page.answer(cx),
            [lock(Some(id("browser"))), Request::Backups]
        );
        page.pick("lighting-lock", -1, cx);
        assert_eq!(page.answer(cx), [lock(None), Request::Backups]);
    }

    #[gpui_kit::test]
    fn quit_daemon_asks_first(cx: &mut TestAppContext) {
        let mut page = open(cx);
        page.click("quit-daemon", cx);
        assert!(page.shows("dialog-confirm", cx));
        press(page.window, "enter", cx);
        assert_eq!(page.sent(), [], "Enter right away");
        page.click("dialog-cancel", cx);
        assert_eq!(page.sent(), []);

        page.click("quit-daemon", cx);
        page.click("dialog-confirm", cx);
        assert_eq!(page.sent(), [Request::ShutdownDaemon]);
    }

    #[gpui_kit::test]
    fn restore_asks_first_and_lists_the_backups_again(cx: &mut TestAppContext) {
        let mut page = open(cx);
        page.click(("restore", 1usize), cx);
        assert!(page.shows("dialog-confirm", cx));
        press(page.window, "enter", cx);
        assert_eq!(page.sent(), [], "Enter right away");
        page.click("dialog-cancel", cx);
        assert_eq!(page.sent(), []);

        page.click(("restore", 1usize), cx);
        page.click("dialog-confirm", cx);
        let restore = Request::RestoreBackup("backup-2".into());
        assert_eq!(page.answer(cx), [restore, Request::Backups]);
    }

    /// A saved file makes a backup, so a new file status asks for the list again while the page
    /// is open, and not once it's left.
    #[gpui_kit::test]
    fn a_save_while_open_lists_the_backups_again(cx: &mut TestAppContext) {
        let mut page = open(cx);
        let mut status = page.daemon.config.clone();
        status.problems.push("saved".into());
        page.report(Update::Config(status.clone()), cx);
        assert_eq!(page.answer(cx), [Request::Backups]);

        page.click("nav-Buttons", cx);
        status.problems.push("saved again".into());
        page.report(Update::Config(status), cx);
        assert_eq!(page.sent(), []);
    }

    /// Each time the page is opened it asks for the list, and says when there's none.
    #[gpui_kit::test]
    fn no_backups_and_no_list_are_said(cx: &mut TestAppContext) {
        let mut page = open(cx);
        assert!(page.shows(("restore", 0usize), cx));
        page.daemon.backups.clear();
        page.click("nav-Buttons", cx);
        page.click("settings", cx);
        assert_eq!(page.answer(cx), [Request::Backups]);
        assert!(page.shows("backups-empty", cx));
        assert!(!page.shows(("restore", 0usize), cx));

        page.click("nav-Buttons", cx);
        page.click("settings", cx);
        let asked = page.requests.try_recv().unwrap();
        let result = Err(RequestError {
            message: "not available yet".into(),
            code: None,
        });
        let reply = Inbound::Reply {
            id: asked.id,
            result: result as Result<Reply, _>,
        };
        page.replies.send(reply).unwrap();
        cx.run_until_parked();
        assert!(page.shows("backups-unavailable", cx));
        assert!(!page.shows("backups-empty", cx));
    }

    #[gpui_kit::test]
    fn folders_are_asked_for_and_never_opened_for_real(cx: &mut TestAppContext) {
        let mut page = open(cx);
        cx.update(|cx| cx.set_global(LogDir(PathBuf::from(r"D:\Example\tavo\logs"))));
        for button in ["open-themes", "open-config", "open-logs"] {
            page.click(button, cx);
        }
        let config = PathBuf::from(r"D:\Example\tavo\config");
        let asked = cx.update(|cx| cx.global::<Opened>().0.clone());
        let wanted = [
            config.join("themes"),
            config,
            r"D:\Example\tavo\logs".into(),
        ];
        assert_eq!(asked, wanted);
        assert_eq!(page.sent(), []);
    }

    /// The test platform's clipboard is its own, not the computer's.
    #[gpui_kit::test]
    fn copy_report_puts_it_on_the_clipboard(cx: &mut TestAppContext) {
        let mut page = open(cx);
        page.click("copy-report", cx);
        assert_eq!(page.answer(cx), [Request::Diagnostics]);
        let copied = cx.read_from_clipboard().and_then(|item| item.text());
        assert!(copied.unwrap().starts_with("tavo diagnostic report"));
    }

    #[gpui_kit::test]
    fn reset_battery_history_is_for_the_selected_device(cx: &mut TestAppContext) {
        let mut page = open(cx);
        page.click("reset-battery", cx);
        let mouse = page.daemon.devices[0].info.id.clone();
        assert_eq!(page.sent(), [Request::ResetBatteryHistory(mouse)]);
    }

    #[gpui_kit::test]
    fn add_app_asks_which_apps_are_running(cx: &mut TestAppContext) {
        let mut page = open(cx);
        page.click("add-app", cx);
        assert_eq!(page.sent(), [Request::RunningApps]);
        assert!(page.shows("dialog-confirm", cx));
    }

    #[gpui_kit::test]
    fn a_section_click_scrolls_to_it(cx: &mut TestAppContext) {
        let opening = Opening {
            view: View::Settings,
            ..Opening::default()
        };
        let daemon = FakeDaemon::seeded();
        let short = Some(size(px(1280.), px(760.)));
        let (window, requests, replies) = testing::open_on(&daemon, opening, short, cx);
        let page = Page {
            window,
            requests,
            replies,
            daemon,
        };
        let content = page.top("settings-content", cx);
        assert!(page.top("section-Profiles", cx) > content + 100.);
        page.click(("section-nav", 1usize), cx);
        let at = page.top("section-Profiles", cx);
        assert!((at - content).abs() < 2., "{at} against {content}");
    }

    #[gpui_kit::test]
    fn a_broken_settings_file_takes_no_edits(cx: &mut TestAppContext) {
        let mut daemon = FakeDaemon::seeded();
        let path = format!(r"{}\settings.toml", daemon.config.config_dir);
        daemon.config.files.push(tavo_ipc::ConfigFileStatus {
            path,
            diagnostics: Vec::new(),
            edits_refused: true,
            unsaved_changes: false,
        });
        let mut page = open_on(daemon, cx);
        page.click("auto-switch", cx);
        page.segment("switcher", "Rail", cx);
        page.click(("never-remove", 0usize), cx);
        assert_eq!(page.sent(), []);
        // Not a file setting.
        page.click("autostart", cx);
        assert_eq!(page.sent(), [Request::SetAutostart(false)]);
    }
}
