//! The app shell: title bar, device rail, sidebar and the page area. It draws what the session
//! mirrors; its controls only send requests.

pub mod problems;
mod rail;
mod sidebar;
mod states;
pub(crate) mod switcher;
#[cfg(test)]
mod tests;
mod titlebar;

use problems::Problem;
use states::Blocked;
use switcher::{Switcher, switcher_mode};
use tavo_core::PRODUCT_NAME;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::model::{
    ActiveReason, DeviceId, Edit, HistoryStatus, Opening, Overlay, ProfileId, View, profile_labels,
};
use crate::pages::buttons::{ButtonsPage, OpenTester};
use crate::pages::dpi::{DpiPage, OpenButtons};
use crate::pages::lighting::LightingPage;
use crate::pages::macros::MacrosPage;
use crate::pages::profiles::ProfilesPage;
use crate::pages::settings::SettingsPage;
use crate::pages::tester::{self, TesterPage};
use crate::protocol::{DeviceSwitcher, IconStyle, LinkStatus, Reply, Request};
use crate::session::notices::Notice;
use crate::session::{Connection, Session};
use crate::theme::ActivePalette as _;
use crate::widgets::{
    IconName, IndexPath, NoticeKind, SelectEvent, SelectState, close_dialogs, notice,
    set_material_icons,
};

/// Where a test looks to see what Tab reaches inside the page.
#[cfg(test)]
pub struct PageFocus(pub FocusHandle);

#[cfg(test)]
impl Global for PageFocus {}

actions!(shell, [Undo, Redo, OpenSettings]);

/// The key context the shortcuts live in. A focused text input's own Ctrl+Z wins over it.
const CONTEXT: &str = "Shell";

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("ctrl-z", Undo, Some(CONTEXT)),
        KeyBinding::new("ctrl-y", Redo, Some(CONTEXT)),
        KeyBinding::new("ctrl-shift-z", Redo, Some(CONTEXT)),
        KeyBinding::new("ctrl-,", OpenSettings, Some(CONTEXT)),
    ]);
}

/// Opens the window. An elevated one only says so: `connect` is never called for it.
pub fn open_root(
    options: WindowOptions,
    elevated: bool,
    connect: impl FnOnce(&mut App) -> (Connection, Opening),
    cx: &mut App,
) -> Task<gpui_kit::Result<AnyWindowHandle>> {
    // The window opens asynchronously, so the handle comes with the task.
    if elevated {
        let opened = gpui_kit::open_window(options, cx, |_, cx| cx.new(|_| states::Elevated));
        cx.spawn(async move |_| Ok(opened.await?.0))
    } else {
        let (connection, opening) = connect(cx);
        let session = cx.new(|cx| Session::new(connection, cx));
        let opened = gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| Shell::open(opening, session, window, cx))
        });
        cx.spawn(async move |_| Ok(opened.await?.0))
    }
}

/// 27: draws `what` as its notice.
pub(crate) fn show_notice(what: &Notice, window: &mut Window, cx: &mut App) {
    use NoticeKind::{Error, Info, Warning};
    let (kind, icon, title, detail) = match what {
        Notice::Switched { profile, app } => (
            Info,
            IconName::ArrowLeftRight,
            format!("Switched to {profile}"),
            app.as_ref().map(|app| format!("{app} in focus")),
        ),
        Notice::BatteryLow { device, percent } => (
            Warning,
            IconName::BatteryLow,
            format!("Battery low: {percent}%"),
            Some(device.clone()),
        ),
        Notice::BatteryCritical { device, percent } => (
            Error,
            IconName::BatteryWarning,
            percent.map_or_else(
                || "Battery critical".into(),
                |percent| format!("Battery critical: {percent}%"),
            ),
            Some(format!("{device} · charge it soon")),
        ),
        Notice::WriteFailed(message) => (Error, IconName::CircleAlert, message.clone(), None),
        Notice::OutOfDate {
            profile,
            base: true,
        } => (
            Warning,
            IconName::RefreshCwOff,
            format!("{profile}'s saved copy on the mouse is out of date"),
            Some(
                format!("Used for settings it leaves unset, and when {PRODUCT_NAME} isn't running")
                    .to_owned(),
            ),
        ),
        Notice::OutOfDate {
            profile,
            base: false,
        } => (
            Warning,
            IconName::RefreshCwOff,
            format!("{profile} is out of date on the mouse"),
            Some("The mouse runs the saved copy: Save to mouse to update it".to_owned()),
        ),
    };
    notice(window, cx, kind, icon, title, detail.map(Into::into));
}

/// What undo or redo says with no step to take.
fn nothing_left(redo: bool, window: &mut Window, cx: &mut App) {
    let (icon, what) = match redo {
        true => (IconName::Redo2, "Nothing to redo"),
        false => (IconName::Undo2, "Nothing to undo"),
    };
    notice(window, cx, NoticeKind::Info, icon, what, None);
}

type PickerState = SelectState<Vec<SharedString>>;

/// What the profile picker shows: its rows in order, and the active one.
#[derive(PartialEq)]
struct Picker {
    rows: Vec<(ProfileId, SharedString)>,
    active: Option<usize>,
}

pub struct Shell {
    session: Entity<Session>,
    view: View,
    was_blocked: bool,
    /// The theme and icon set last applied from the settings.
    look: Option<(String, IconStyle)>,
    dropdown_open: bool,
    /// Only a dev screen opens the battery tooltip without a hover.
    tooltip_open: bool,
    problems_open: bool,
    /// A dev screen's dialog or notices, until there is enough to open them on.
    #[cfg(any(test, feature = "fake"))]
    dialog: Option<&'static str>,
    /// Taken by the problems popover as it opens, so that Tab goes on into it.
    problems_focus: FocusHandle,
    picker: Entity<PickerState>,
    buttons: Entity<ButtonsPage>,
    dpi: Entity<DpiPage>,
    lighting: Entity<LightingPage>,
    macros: Entity<MacrosPage>,
    profiles: Entity<ProfilesPage>,
    settings: Entity<SettingsPage>,
    tester: Entity<TesterPage>,
    /// `None` makes the next sync set the picker again.
    shown: Option<Picker>,
    focus: FocusHandle,
    #[cfg(test)]
    page_focus: FocusHandle,
    /// The `widgets` dev screen's page, when the window opened on it.
    #[cfg(any(test, feature = "fake"))]
    gallery: Option<Entity<crate::fake::Gallery>>,
    _subscriptions: [Subscription; 7],
}

impl Shell {
    pub fn open(
        opening: Opening,
        session: Entity<Session>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let picker = cx.new(|cx| PickerState::new(Vec::new(), None, window, cx));
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let buttons = cx.new(|cx| ButtonsPage::new(session.clone(), window, cx));
        let dpi = cx.new(|cx| DpiPage::new(session.clone(), window, cx));
        let lighting = cx.new(|cx| LightingPage::new(session.clone(), window, cx));
        let macros = cx.new(|cx| MacrosPage::new(session.clone(), window, cx));
        let profiles = cx.new(|cx| ProfilesPage::new(session.clone(), window, cx));
        let settings = cx.new(|cx| SettingsPage::new(session.clone(), window, cx));
        let tester = cx.new(|cx| TesterPage::new(session.clone(), cx));
        // Closing the window leaves the tester too.
        let closing = tester.downgrade();
        window.on_window_should_close(cx, move |_, cx| {
            // The window is closing anyway if the page is gone.
            let _ = closing.update(cx, |page, cx| page.leave(cx));
            true
        });
        let subscriptions = [
            cx.subscribe_in(&session, window, |_, _, what: &Notice, window, cx| {
                show_notice(what, window, cx)
            }),
            cx.subscribe_in(&buttons, window, |this, _, _: &OpenTester, window, cx| {
                this.show(View::Tester, window, cx)
            }),
            cx.subscribe_in(&tester, window, |this, _, _: &tester::Done, window, cx| {
                this.show(View::Buttons, window, cx)
            }),
            cx.subscribe_in(&dpi, window, |this, _, _: &OpenButtons, window, cx| {
                this.show(View::Buttons, window, cx)
            }),
            cx.observe_in(&session, window, |this, _, window, cx| {
                // All fixed: it doesn't come back by itself with the next problem. Not before
                // the first report, which a dev screen opens ahead of.
                let heard = this.session.read(cx).state().config.is_some();
                if heard && this.problem_list(cx).is_empty() {
                    this.problems_open = false;
                }
                this.apply_look(cx);
                this.sync_picker(window, cx);
                #[cfg(any(test, feature = "fake"))]
                this.open_screen_dialog(window, cx);
                // The tester has nothing to test once the pages are blocked. Only as that starts:
                // until the first reports are in, the window reads as blocked too.
                let blocked = this.blocked(cx).is_some();
                if blocked && !this.was_blocked && this.view == View::Tester {
                    this.show(View::Buttons, window, cx);
                }
                this.was_blocked = blocked;
                cx.notify();
            }),
            cx.subscribe_in(&picker, window, |this, _, event, window, cx| {
                let SelectEvent::Confirm(Some(label)) = event else {
                    return;
                };
                this.pick(label, window, cx);
            }),
            // Key dispatch starts at the focused element: with nothing focused, it would start
            // above the shortcuts.
            cx.on_focus_lost(window, |this, window, cx| window.focus(&this.focus, cx)),
        ];
        #[cfg(any(test, feature = "fake"))]
        let gallery = (opening.view == View::Widgets)
            .then(|| cx.new(|cx| crate::fake::Gallery::new(window, cx)));
        let mut shell = Shell {
            session,
            view: opening.view,
            was_blocked: true,
            look: None,
            dropdown_open: opening.overlay == Overlay::DeviceDropdown,
            tooltip_open: opening.overlay == Overlay::BatteryTooltip,
            problems_open: opening.overlay == Overlay::Problems,
            #[cfg(any(test, feature = "fake"))]
            dialog: match opening.overlay {
                Overlay::Dialog(id) | Overlay::Notices(id) => Some(id),
                _ => None,
            },
            problems_focus: cx.focus_handle(),
            picker,
            buttons,
            dpi,
            lighting,
            macros,
            profiles,
            settings,
            tester,
            shown: None,
            focus,
            #[cfg(test)]
            page_focus: {
                let handle = cx.focus_handle();
                cx.set_global(PageFocus(handle.clone()));
                handle
            },
            #[cfg(any(test, feature = "fake"))]
            gallery,
            _subscriptions: subscriptions,
        };
        if let Some(id) = opening.device {
            shell.select_device(id, cx);
        }
        shell.apply_look(cx);
        shell.sync_picker(window, cx);
        // The window opens a tick after its session, which may have heard the first reports.
        shell.was_blocked = shell.blocked(cx).is_some();
        // A dialog needs the window's root, which exists once this returns.
        #[cfg(any(test, feature = "fake"))]
        cx.defer_in(window, |this, window, cx| {
            this.open_screen_dialog(window, cx)
        });
        if shell.view == View::Settings {
            shell.settings.update(cx, |page, cx| page.opened(cx));
        }
        if shell.view == View::Tester {
            shell.tester.update(cx, |page, cx| page.enter(cx));
        }
        shell
    }

    fn show(&mut self, view: View, window: &mut Window, cx: &mut Context<Self>) {
        if view != self.view {
            // A dialog belongs to the view it was opened on.
            close_dialogs(window, cx);
            self.settings.update(cx, |page, cx| match view {
                View::Settings => page.opened(cx),
                _ => page.leave(window, cx),
            });
            self.tester.update(cx, |page, cx| match view {
                View::Tester => page.enter(cx),
                _ => page.leave(cx),
            });
        }
        self.view = view;
        self.problems_open = false;
        cx.notify();
    }

    /// Once the profiles and the device are in, which every dialog needs.
    #[cfg(any(test, feature = "fake"))]
    fn open_screen_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let session = self.session.read(cx);
        let state = session.state();
        let heard = state.profiles.is_some() && state.config.is_some();
        if !heard || session.selected_device().is_none() {
            return;
        }
        if let Some(id) = self.dialog.take() {
            let profiles = &self.profiles;
            crate::fake::screens::open_dialog(id, &self.session, profiles, window, cx);
        }
    }

    /// What's wrong with the config files, as a daemon that is still there last said.
    fn problem_list(&self, cx: &App) -> Vec<Problem> {
        if self.blocked(cx).is_some_and(|b| b.daemon_absent()) {
            return Vec::new();
        }
        let config = self.session.read(cx).state().config.as_ref();
        config.map(problems::problems).unwrap_or_default()
    }

    fn open_problems(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.problems_open = true;
        window.focus(&self.problems_focus, cx);
        cx.notify();
    }

    fn close_problems(&mut self, cx: &mut Context<Self>) {
        self.problems_open = false;
        cx.notify();
    }

    /// 21: the popover beside the sidebar, over a backdrop that closes it.
    fn problems_overlay(
        &self,
        switcher: Switcher,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let list = self.problems_open.then(|| self.problem_list(cx))?;
        if list.is_empty() {
            return None;
        }
        let shell = cx.weak_entity();
        let close = move |_: &mut Window, cx: &mut App| {
            // The window is closing if the shell is gone.
            let _ = shell.update(cx, |shell, cx| shell.close_problems(cx));
        };
        // 8 right of the rail and the sidebar.
        let left = match switcher {
            Switcher::Rail => 248.,
            Switcher::Dropdown => 208.,
        };
        let popover = div()
            .absolute()
            .left(px(left))
            .top(px(62.))
            .occlude()
            .track_focus(&self.problems_focus)
            .child(problems::panel(list, close, cx));
        Some(
            div()
                .id("problems-backdrop")
                .absolute()
                .inset_0()
                .occlude()
                .on_click(cx.listener(|this, _, _, cx| this.close_problems(cx)))
                .child(popover),
        )
    }

    /// Applies the theme and icon set the settings name, when they change: on the first settings
    /// heard, a pick on the Settings page, an undo or a hand edit.
    fn apply_look(&mut self, cx: &mut Context<Self>) {
        let Some(profiles) = &self.session.read(cx).state().profiles else {
            return;
        };
        let gui = &profiles.settings.gui;
        let wanted = (gui.theme.clone(), gui.icons);
        if self.look.as_ref() == Some(&wanted) {
            return;
        }
        crate::theme::select(&wanted.0, cx);
        set_material_icons(wanted.1 == IconStyle::Material, cx);
        self.look = Some(wanted);
    }

    fn select_device(&mut self, id: DeviceId, cx: &mut Context<Self>) {
        self.session
            .update(cx, |session, cx| session.select_device(id, cx));
    }

    /// Puts the picker on the active profile, if what it should show has changed.
    fn sync_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(profiles) = &self.session.read(cx).state().profiles else {
            return;
        };
        let rows: Vec<(ProfileId, SharedString)> = profile_labels(&profiles.list)
            .into_iter()
            .map(|(id, label)| (id, label.into()))
            .collect();
        let active = rows.iter().position(|(id, _)| *id == profiles.active.id);
        let wanted = Picker { rows, active };
        if self.shown.as_ref() == Some(&wanted) {
            return;
        }
        let labels = wanted.rows.iter().map(|(_, label)| label.clone()).collect();
        self.picker.update(cx, |picker, cx| {
            picker.set_items(labels, window, cx);
            picker.set_selected_index(active.map(IndexPath::new), window, cx);
        });
        self.shown = Some(wanted);
    }

    /// Whether the daemon is staying on the active profile because it is pinned.
    fn pinned(&self, cx: &App) -> bool {
        let profiles = self.session.read(cx).state().profiles.as_ref();
        profiles.is_some_and(|p| p.active.reason == ActiveReason::Pinned)
    }

    /// A pick in the picker: it activates the profile, or moves the pin while pinned (a plain
    /// activation does nothing then).
    fn pick(&mut self, label: &SharedString, window: &mut Window, cx: &mut Context<Self>) {
        let mut rows = self.shown.iter().flat_map(|shown| &shown.rows);
        let Some(id) = rows.find(|(_, l)| l == label).map(|(id, _)| id.clone()) else {
            return;
        };
        let request = match self.pinned(cx) {
            true => Request::Edit(Edit::Pin { profile: Some(id) }),
            false => Request::UseProfile(id),
        };
        self.send(request, window, cx);
    }

    fn toggle_pin(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(profiles) = &self.session.read(cx).state().profiles else {
            return;
        };
        let profile = (!self.pinned(cx)).then(|| profiles.active.id.clone());
        self.send(Request::Edit(Edit::Pin { profile }), window, cx);
    }

    /// What undo and redo can do now: nothing without the daemon whose history it is.
    fn history(&self, cx: &App) -> HistoryStatus {
        let session = self.session.read(cx);
        match session.link() {
            LinkStatus::Connected => session.state().history,
            _ => HistoryStatus::default(),
        }
    }

    /// The gear and Ctrl+, . Neither does anything without a daemon; while blocked the page list
    /// is off, so a second press leads back.
    fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let view = match self.blocked(cx) {
            Some(blocked) if !blocked.settings_reachable() => return,
            Some(_) if self.view == View::Settings => View::Buttons,
            _ => View::Settings,
        };
        self.show(view, window, cx);
    }

    fn undo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.history(cx).can_undo {
            true => self.send(Request::Undo, window, cx),
            false => self.no_step(false, window, cx),
        }
    }

    fn redo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.history(cx).can_redo {
            true => self.send(Request::Redo, window, cx),
            false => self.no_step(true, window, cx),
        }
    }

    /// The shortcut with nothing to do. Without a daemon nobody knows whether there is.
    fn no_step(&self, redo: bool, window: &mut Window, cx: &mut App) {
        if *self.session.read(cx).link() == LinkStatus::Connected {
            nothing_left(redo, window, cx);
        }
    }

    fn send(&mut self, request: Request, window: &mut Window, cx: &mut Context<Self>) {
        let redo = request == Request::Redo;
        let reply = self
            .session
            .update(cx, |session, cx| session.request(request, cx));
        // The select shows a pick before the daemon has taken it, so set it again after the reply.
        cx.spawn_in(window, async move |this, cx| {
            // The daemon had no step after all.
            let nothing = reply.await == Ok(Reply::Stepped(None));
            this.update_in(cx, |this, window, cx| {
                if nothing {
                    nothing_left(redo, window, cx);
                }
                this.shown = None;
                this.sync_picker(window, cx);
            })
        })
        .detach();
    }

    fn switcher(&self, cx: &App) -> Switcher {
        // A lost daemon's list is old, so it offers no switching.
        if self.blocked(cx).is_some_and(|b| b.daemon_absent()) {
            return Switcher::Dropdown;
        }
        let state = self.session.read(cx).state();
        let setting = state
            .profiles
            .as_ref()
            .map_or(DeviceSwitcher::Automatic, |p| {
                p.settings.gui.device_switcher
            });
        switcher_mode(setting, state.devices.len())
    }

    /// The page area.
    fn page(&self, cx: &mut Context<Self>) -> AnyElement {
        if let Some(blocked) = self.blocked(cx)
            && !(self.view == View::Settings && blocked.settings_reachable())
        {
            return self.blocked_page(&blocked, cx);
        }
        let (id, page) = match self.view {
            View::Buttons => ("page-Buttons", AnyView::from(self.buttons.clone())),
            View::Dpi => ("page-DPI & Report rate", self.dpi.clone().into()),
            View::Lighting => ("page-Lighting", self.lighting.clone().into()),
            View::Macros => ("page-Macros", self.macros.clone().into()),
            View::Profiles => ("page-Profiles", self.profiles.clone().into()),
            View::Settings => ("page-Settings", self.settings.clone().into()),
            View::Tester => ("page-Tester", self.tester.clone().into()),
            #[cfg(any(test, feature = "fake"))]
            View::Widgets => {
                return div()
                    .flex_1()
                    .min_w_0()
                    .children(self.gallery.clone())
                    .into_any_element();
            }
        };
        let area = div().id(id).test_support().flex_1().min_w_0();
        #[cfg(test)]
        let area = area.track_focus(&self.page_focus);
        area.child(page).into_any_element()
    }
}

impl Render for Shell {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let switcher = self.switcher(cx);
        let page = self.page(cx);
        let problems = self.problems_overlay(switcher, cx);
        let p = cx.palette();
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(p.background)
            .text_color(p.text)
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &Undo, window, cx| this.undo(window, cx)))
            .on_action(cx.listener(|this, _: &Redo, window, cx| this.redo(window, cx)))
            .on_action(
                cx.listener(|this, _: &OpenSettings, window, cx| this.open_settings(window, cx)),
            )
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                if this.problems_open && event.keystroke.key == "escape" {
                    this.close_problems(cx);
                }
            }))
            .child(self.title_bar(cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .relative()
                    .flex()
                    .when(switcher == Switcher::Rail, |row| row.child(self.rail(cx)))
                    .child(self.sidebar(switcher, cx))
                    .child(page)
                    .children(problems),
            )
    }
}
