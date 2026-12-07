//! The Profiles page: the profile tree and its search, and the selected profile's name, parent,
//! links, switches, changes and on-board slot.

use std::collections::BTreeSet;
use std::time::SystemTime;

use std::rc::Rc;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::header::{
    page_header, page_state, read_only_banner, read_only_body, refuses_edits, save_button,
};
use super::profiles_vm::{
    ChangeRow, Node, active_reason, lighting_off_setting, links, matches, parent_choices, pruned,
    rows, slot_line, tree,
};
use crate::assets::MONO_FONT;
use crate::dialogs::add_app::{self, AddTo};
use crate::dialogs::{delete_profile, new_profile, scan_games};
use crate::model::{
    Edit, OnboardState, ProfileId, ProfileSummary, model_key, name_of, profile_labels,
};
use crate::protocol::{DeviceKind, LinkWhen, ProfileDetail, Profiles, Request};
use crate::session::Session;
use crate::theme::ActivePalette as _;
use crate::widgets::{
    Button, Checkbox, IconName, IndexPath, InputEvent, InputState, OnboardDiffList, ProfileRow,
    ProfileTree, RowAction, Select, SelectEvent, SelectState, Switch, Tag, TagKind, TextInput,
    TreeEvent, TreeItem, TreeState, split,
};

/// The link select's rows, in this order.
const WHEN: [(LinkWhen, &str); 2] = [
    (LinkWhen::Focus, "in focus"),
    (LinkWhen::Running, "while running"),
];

/// A window narrower than this lists the changes in one column: two would cut them short.
const ONE_COLUMN_BELOW: f32 = 1100.;

type Rows = SelectState<Vec<SharedString>>;

/// An app link's row.
struct Link {
    app: String,
    when: LinkWhen,
    select: Entity<Rows>,
    _picked: Subscription,
}

/// What the "Inherits from" select was filled with.
#[derive(PartialEq)]
struct Parents {
    rows: Vec<(ProfileId, String)>,
    current: Option<usize>,
}

/// What the tree was filled with: each node's depth, id and name, and whether a search shaped it.
type Shape = (bool, Vec<(usize, ProfileId, String)>);

pub struct ProfilesPage {
    session: Entity<Session>,
    /// The profile the detail shows: the tree's selection.
    selected: Option<ProfileId>,
    tree: Entity<TreeState>,
    shape: Option<Shape>,
    /// The folded profiles: the tree forgets them when its items are set.
    collapsed: BTreeSet<SharedString>,
    search: Entity<InputState>,
    name: Entity<InputState>,
    /// The profile the name field is on, and the name it was filled with or last sent: a typed
    /// name goes to this profile, whatever is selected by then.
    named: Option<(ProfileId, String)>,
    /// What the daemon last said of it. Only news from the daemon fills the field again.
    seen: Option<(ProfileId, String)>,
    parent: Entity<Rows>,
    parents: Option<Parents>,
    links: Vec<Link>,
    /// The profile whose links those are.
    linked: Option<ProfileId>,
    /// "Show inherited settings too".
    inherited: bool,
    _subscriptions: [Subscription; 6],
}

impl ProfilesPage {
    pub fn new(session: Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let tree = cx.new(|cx| TreeState::new(cx));
        let search =
            cx.new(|cx| InputState::new(window, cx).placeholder("Search profiles or apps"));
        let name = cx.new(|cx| InputState::new(window, cx));
        let parent = cx.new(|cx| Rows::new(Vec::new(), None, window, cx));
        let subscriptions = [
            cx.observe_in(&session, window, |this, _, window, cx| {
                this.sync(window, cx);
                cx.notify();
            }),
            // The tree has no selection event.
            cx.observe_in(&tree, window, |this, tree, window, cx| {
                let selected = tree.read(cx).selected_item().map(|item| item.id.clone());
                if let Some(id) = selected.and_then(|id| ProfileId::new(&*id).ok()) {
                    this.select(id, window, cx);
                }
            }),
            cx.subscribe(&tree, |this, _, event, _| {
                // A search opens everything, and that isn't the user's folding.
                if this.shape.as_ref().is_some_and(|(searching, _)| *searching) {
                    return;
                }
                match event {
                    TreeEvent::Expanded(id) => this.collapsed.remove(id),
                    TreeEvent::Collapsed(id) => this.collapsed.insert(id.clone()),
                };
            }),
            cx.subscribe_in(&search, window, |this, _, event, window, cx| {
                if matches!(event, InputEvent::Change) {
                    this.sync(window, cx);
                    cx.notify();
                }
            }),
            // The name goes out on Enter or blur, never per keystroke.
            cx.subscribe_in(&name, window, |this, _, event, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                    this.commit_name(window, cx);
                }
            }),
            cx.subscribe_in(&parent, window, |this, _, event, window, cx| {
                if let SelectEvent::Confirm(Some(label)) = event {
                    this.pick_parent(label, window, cx);
                }
            }),
        ];
        let mut page = ProfilesPage {
            session,
            selected: None,
            tree,
            shape: None,
            collapsed: BTreeSet::new(),
            search,
            name,
            named: None,
            seen: None,
            parent,
            parents: None,
            links: Vec::new(),
            linked: None,
            inherited: false,
            _subscriptions: subscriptions,
        };
        page.sync(window, cx);
        page
    }

    fn profiles<'a>(&self, cx: &'a App) -> Option<&'a Profiles> {
        self.session.read(cx).state().profiles.as_ref()
    }

    /// The selected profile's summary and details.
    fn shown<'a>(&self, cx: &'a App) -> Option<(&'a ProfileSummary, &'a ProfileDetail)> {
        let profiles = self.profiles(cx)?;
        let id = self.selected.as_ref()?;
        let summary = profiles.list.iter().find(|p| p.id == *id)?;
        Some((summary, profiles.details.get(id)?))
    }

    /// The model key of the selected device if it's a mouse, else of the first mouse.
    fn mouse(&self, cx: &App) -> Option<String> {
        let session = self.session.read(cx);
        let is_mouse = |d: &&crate::protocol::DeviceState| d.kind == DeviceKind::Mouse;
        let device = session.selected_device().filter(is_mouse);
        let device = device.or_else(|| session.state().devices.iter().find(is_mouse));
        device.map(|d| model_key(&d.info.name))
    }

    /// Keeps the selection on a profile that exists, and the tree and fields on the daemon.
    fn sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(profiles) = self.profiles(cx) else {
            return;
        };
        let listed = |id: &ProfileId| profiles.details.contains_key(id);
        if !self.selected.as_ref().is_some_and(listed) {
            self.selected = Some(profiles.active.id.clone());
        }
        self.sync_tree(cx);
        self.sync_name(window, cx);
        self.sync_parent(window, cx);
        self.sync_links(window, cx);
    }

    /// The tree's nodes, as the search leaves them.
    fn nodes(&self, cx: &App) -> Vec<Node> {
        let Some(profiles) = self.profiles(cx) else {
            return Vec::new();
        };
        let nodes = tree(profiles);
        let query = self.search.read(cx).value();
        if query.trim().is_empty() {
            return nodes;
        }
        pruned(nodes, &|id| {
            let summary = profiles.list.iter().find(|p| p.id == *id);
            let both = summary.zip(profiles.details.get(id));
            both.is_some_and(|(summary, detail)| matches(&query, summary, detail))
        })
    }

    fn sync_tree(&mut self, cx: &mut Context<Self>) {
        fn flat(nodes: &[Node], depth: usize, out: &mut Vec<(usize, ProfileId, String)>) {
            for node in nodes {
                out.push((depth, node.id.clone(), node.name.clone()));
                flat(&node.children, depth + 1, out);
            }
        }
        fn item(node: &Node, folded: &dyn Fn(&str) -> bool) -> TreeItem {
            let id = SharedString::from(node.id.to_string());
            TreeItem::new(id.clone(), node.name.clone())
                .expanded(!folded(&id))
                .children(node.children.iter().map(|child| item(child, folded)))
        }
        let nodes = self.nodes(cx);
        let searching = !self.search.read(cx).value().trim().is_empty();
        let mut shape = (searching, Vec::new());
        flat(&nodes, 0, &mut shape.1);
        if self.shape.as_ref() == Some(&shape) {
            return;
        }
        let collapsed = &self.collapsed;
        let folded = |id: &str| !searching && collapsed.contains(id);
        let items: Vec<TreeItem> = nodes.iter().map(|node| item(node, &folded)).collect();
        let selected = self.selected.as_ref().filter(|id| {
            let mut shown = shape.1.iter();
            shown.any(|(_, shown, _)| shown == *id)
        });
        let selected = selected.map(|id| TreeItem::new(id.to_string(), ""));
        self.shape = Some(shape);
        self.tree.update(cx, |tree, cx| {
            tree.set_items(items, cx);
            tree.set_selected_item(selected.as_ref(), cx);
        });
    }

    fn sync_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((summary, _)) = self.shown(cx) else {
            return;
        };
        let news = (summary.id.clone(), summary.name.clone());
        if self.seen.as_ref() == Some(&news) {
            return;
        }
        let name = news.1.clone();
        self.name
            .update(cx, |input, cx| input.set_value(name, window, cx));
        self.named = Some(news.clone());
        self.seen = Some(news);
    }

    fn sync_parent(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(profiles), Some((_, detail))) = (self.profiles(cx), self.shown(cx)) else {
            return;
        };
        let id = &detail.reply.resolved.profile;
        let choices = parent_choices(profiles, id);
        let mut rows = profile_labels(&profiles.list);
        rows.retain(|(id, _)| choices.contains(id));
        let parent = detail.reply.resolved.chain.get(1);
        let current = rows.iter().position(|(id, _)| Some(id) == parent);
        let wanted = Parents { rows, current };
        if self.parents.as_ref() == Some(&wanted) {
            return;
        }
        let labels: Vec<SharedString> = (wanted.rows.iter())
            .map(|(_, label)| label.clone().into())
            .collect();
        self.parent.update(cx, |select, cx| {
            select.set_items(labels, window, cx);
            select.set_selected_index(current.map(IndexPath::new), window, cx);
        });
        self.parents = Some(wanted);
    }

    fn sync_links(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((summary, detail)) = self.shown(cx) else {
            return;
        };
        let id = summary.id.clone();
        let wanted = links(summary, detail);
        let held = self.links.iter().map(|l| (&l.app, l.when));
        if self.linked.as_ref() == Some(&id) && held.eq(wanted.iter().map(|(a, w)| (a, *w))) {
            return;
        }
        self.links = (wanted.into_iter())
            .map(|(app, when)| {
                let labels: Vec<SharedString> = WHEN.map(|(_, label)| label.into()).into();
                let at = WHEN.iter().position(|(w, _)| *w == when);
                let select = cx.new(|cx| Rows::new(labels, at.map(IndexPath::new), window, cx));
                let (profile, linked) = (id.clone(), app.clone());
                let picked = cx.subscribe_in(&select, window, move |this, _, event, window, cx| {
                    let SelectEvent::Confirm(Some(label)) = event else {
                        return;
                    };
                    let picked = WHEN.iter().find(|(_, l)| *l == label.as_ref());
                    if let Some(&(new, _)) = picked.filter(|(new, _)| *new != when) {
                        this.commit_name(window, cx);
                        let change = Edit::SetLinkWhen {
                            profile: profile.clone(),
                            app: linked.clone(),
                            when: new,
                        };
                        this.send(Request::Edit(change), window, cx);
                    }
                });
                Link {
                    app,
                    when,
                    select,
                    _picked: picked,
                }
            })
            .collect();
        self.linked = Some(id);
    }

    /// For a dev screen: [`Self::select`] without the click that moves the tree's highlight.
    #[cfg(any(test, feature = "fake"))]
    pub(crate) fn show_profile(
        &mut self,
        id: ProfileId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.shape = None;
        self.select(id, window, cx);
    }

    fn select(&mut self, id: ProfileId, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected.as_ref() == Some(&id) {
            return;
        }
        // A name still being typed goes to the profile it was typed for.
        self.commit_name(window, cx);
        self.selected = Some(id);
        self.sync(window, cx);
        cx.notify();
    }

    /// Sends the typed name, or puts the old one back if it is empty or unchanged.
    fn commit_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((profile, was)) = self.named.clone() else {
            return;
        };
        let typed = self.name.read(cx).value();
        if typed == was.as_str() {
            return;
        }
        let new = typed.trim().to_owned();
        let name = if new.is_empty() { was.clone() } else { new };
        let filled = name.clone();
        self.name
            .update(cx, |input, cx| input.set_value(filled, window, cx));
        if name != was {
            self.named = Some((profile.clone(), name.clone()));
            let change = Edit::RenameProfile { profile, name };
            self.send(Request::Edit(change), window, cx);
        }
    }

    fn pick_parent(&mut self, label: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_name(window, cx);
        let Some(parents) = &self.parents else {
            return;
        };
        let picked = parents.rows.iter().position(|(_, l)| l == label);
        let (Some(at), Some(profile)) = (picked, self.selected.clone()) else {
            return;
        };
        if Some(at) != parents.current {
            let parent = parents.rows[at].0.clone();
            let change = Edit::SetParent { profile, parent };
            self.send(Request::Edit(change), window, cx);
        }
    }

    /// Sends a request about the selected profile, after any name still being typed.
    fn act(
        &mut self,
        request: impl FnOnce(&Self, ProfileId, &App) -> Option<Request>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.commit_name(window, cx);
        let profile = self.selected.clone();
        if let Some(request) = profile.and_then(|profile| request(self, profile, cx)) {
            self.send(request, window, cx);
        }
    }

    fn reset(&mut self, row: &ChangeRow, window: &mut Window, cx: &mut Context<Self>) {
        let (mouse, settings) = (row.mouse.clone(), row.reset.clone());
        let request = |this: &Self, profile, cx: &App| {
            let mouse = mouse.or_else(|| this.mouse(cx))?;
            Some(Request::Edit(Edit::SetMouse {
                profile,
                mouse,
                settings,
            }))
        };
        self.act(request, window, cx);
    }

    fn disable_lighting(&mut self, off: bool, window: &mut Window, cx: &mut Context<Self>) {
        let request = |this: &Self, profile: ProfileId, cx: &App| {
            let setting = lighting_off_setting(this.profiles(cx)?, &profile, off);
            Some(Request::Edit(Edit::SetMouse {
                mouse: this.mouse(cx)?,
                profile,
                settings: vec![setting],
            }))
        };
        self.act(request, window, cx);
    }

    fn send(&mut self, request: Request, window: &mut Window, cx: &mut Context<Self>) {
        let reply = self
            .session
            .update(cx, |session, cx| session.request(request, cx));
        // A refused request leaves the controls showing what was tried, so fill them again.
        cx.spawn_in(window, async move |this, cx| {
            if reply.await.is_err() {
                let _ = this.update_in(cx, |this, window, cx| {
                    this.seen = None;
                    this.parents = None;
                    this.linked = None;
                    this.sync(window, cx);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// The search, the tree and its note.
    fn tree_column(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        fn index(nodes: &[Node], out: &mut Vec<(String, ProfileRow)>) {
            for node in nodes {
                let row = ProfileRow {
                    set: node.set_count,
                    fallback: node.id == ProfileId::default_id(),
                    active: node.active,
                };
                out.push((node.id.to_string(), row));
                index(&node.children, out);
            }
        }
        let p = cx.palette();
        let mut facts = Vec::new();
        index(&self.nodes(cx), &mut facts);
        let page = cx.entity();
        let act = Rc::new(
            move |action, id: ProfileId, window: &mut Window, cx: &mut App| {
                page.update(cx, |page, cx| match action {
                    RowAction::NewChild => page.new_profile(Some(id), window, cx),
                    RowAction::Unparent => page.unparent(id, window, cx),
                });
            },
        );
        // The panel's edge is the resize handle's hairline.
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .id("profile-search")
                    .test_support()
                    .p(px(8.))
                    .border_b_1()
                    .border_color(p.border)
                    .child(
                        TextInput::new(&self.search)
                            .sunken()
                            .prefix_icon(IconName::Search),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .py(px(7.))
                    .px(px(4.))
                    .child(ProfileTree::new(
                        &self.tree,
                        move |entry, _, _| {
                            let id = &entry.item().id;
                            let found = facts.iter().find(|(of, _)| of == id.as_ref());
                            found.map_or_else(ProfileRow::default, |(_, row)| *row)
                        },
                        act,
                    )),
            )
            .child(
                div()
                    // No right padding: gpui would wrap a word earlier than screen 16.
                    .pl(px(8.))
                    .py(px(10.))
                    .border_t_1()
                    .border_color(p.border)
                    .font_family(MONO_FONT)
                    .text_size(px(12.))
                    .line_height(px(15.))
                    .text_color(p.muted_text)
                    .child("G-Shift layers are shown inside each profile"),
            )
    }

    /// The New profile dialog, under `parent` (none: under `default`).
    fn new_profile(
        &mut self,
        parent: Option<ProfileId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.commit_name(window, cx);
        let parent = parent.unwrap_or_else(ProfileId::default_id);
        new_profile::open(&self.session, parent, "", window, cx);
    }

    /// Inherits from nothing, not even `default`.
    fn unparent(&mut self, profile: ProfileId, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_name(window, cx);
        self.send(Request::Edit(Edit::MakeStandalone { profile }), window, cx);
    }

    fn scan_games(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_name(window, cx);
        scan_games::open(&self.session, Default::default(), window, cx);
    }

    fn delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_name(window, cx);
        if let Some(id) = self.selected.clone() {
            delete_profile::open(&self.session, id, window, cx);
        }
    }

    /// "+ Add app or folder", for the selected profile.
    fn add_app(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_name(window, cx);
        let Some((summary, detail)) = self.shown(cx) else {
            return;
        };
        let profile = summary.id.clone();
        let to = AddTo {
            title: format!("Add app or folder to {}", summary.name).into(),
            // Either kind of link.
            taken: (summary.apps.iter())
                .chain(&detail.running_apps)
                .cloned()
                .collect(),
            there: "already linked",
            folders: true,
            selected: None,
        };
        let added = add_app::open(&self.session, to, window, cx);
        cx.spawn_in(window, async move |this, cx| {
            let Some(app) = added.await else {
                return;
            };
            // The page is gone only with the window. A new link is "in focus".
            let _ = this.update_in(cx, |this, window, cx| {
                // The file may have broken while the dialog was up.
                if page_state(this.session.read(cx).state(), None, &profile).read_only {
                    return;
                }
                let when = LinkWhen::Focus;
                let link = Edit::LinkApp { profile, app, when };
                this.send(Request::Edit(link), window, cx);
            });
        })
        .detach();
    }

    /// Name, "Inherits from" and Delete.
    fn title_row(&self, read_only: bool, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let p = cx.palette().clone();
        let root = self.selected.as_ref() == Some(&ProfileId::default_id());
        let muted = |text: &'static str| div().text_color(p.muted_text).child(text);
        let name = div()
            .id("profile-name")
            .test_support()
            .w(px(180.))
            .child(TextInput::new(&self.name).sunken().disabled(read_only));
        let parent = div().id("profile-parent").test_support().w(px(96.)).child(
            Select::new(&self.parent)
                .sunken()
                .placeholder("None")
                .disabled(read_only || root),
        );
        let delete = Button::new("profile-delete", "Delete")
            .danger_ghost()
            .disabled(read_only || root)
            .on_click(cx.listener(|page, _, window, cx| page.delete(window, cx)));
        let field = |label, control: AnyElement| {
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(muted(label))
                .child(control)
        };
        div()
            .flex_none()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(16.))
            .pb(px(16.))
            .border_b_1()
            .border_color(p.border)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(16.))
                    .child(field("Name", name.into_any_element()))
                    .child(field("Inherits from", parent.into_any_element())),
            )
            .child(delete)
    }

    /// "Switch to this profile when": the links and the four switches.
    fn switching(
        &self,
        summary: &ProfileSummary,
        detail: &ProfileDetail,
        read_only: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let p = cx.palette().clone();
        let rows: Vec<AnyElement> = (self.links.iter().enumerate())
            .map(|(i, link)| {
                let group = SharedString::from(format!("link-{i}"));
                let app = link.app.clone();
                let remove = Button::icon_only(("link-remove", i), IconName::Close)
                    .compact()
                    .tooltip("Remove")
                    .disabled(read_only)
                    .on_click(cx.listener(move |page, _, window, cx| {
                        let app = app.clone();
                        let unlink = |_: &Self, profile, _: &App| {
                            Some(Request::Edit(Edit::UnlinkApp { profile, app }))
                        };
                        page.act(unlink, window, cx);
                    }));
                div()
                    .group(group.clone())
                    .h(px(if i == 0 { 30. } else { 31. }))
                    .when(i > 0, |row| row.border_t_1().border_color(p.border))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .px(px(10.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_family(MONO_FONT)
                            .text_size(px(12.))
                            .line_height(px(16.))
                            .child(link.app.clone()),
                    )
                    .child(
                        div()
                            .invisible()
                            .group_hover(group, |remove| remove.visible())
                            .child(remove),
                    )
                    .child(
                        div()
                            .id(("link-when", i))
                            .test_support()
                            .w(px(128.))
                            .flex_none()
                            .child(Select::new(&link.select).mini().disabled(read_only)),
                    )
                    .into_any_element()
            })
            .collect();
        let table = (!rows.is_empty()).then(|| {
            div()
                .border_1()
                .border_color(p.border)
                .rounded(px(4.))
                .bg(p.frame)
                .children(rows)
        });
        let add = Button::new("add-app", "+ Add app or folder")
            .accent_ghost()
            .disabled(read_only)
            .on_click(cx.listener(|page, _, window, cx| page.add_app(window, cx)));

        let id = &summary.id;
        let app = self.profiles(cx).map(|profiles| &profiles.settings.app);
        let holds =
            |held: Option<&Option<ProfileId>>| held.is_some_and(|held| held.as_ref() == Some(id));
        let pinned = holds(app.map(|app| &app.pinned));
        let locked = holds(app.map(|app| &app.lighting_lock));
        let off = detail.lighting_off.as_ref().is_some_and(|off| off.value);
        // The pin and the lock are settings, not the profile's.
        let settings_refused = refuses_edits(self.session.read(cx).state(), &["settings.toml"]);
        let never = Switch::new("never-switch", !summary.auto_switch)
            .label("Never switch to this profile automatically")
            .disabled(read_only)
            .on_change(cx.listener(|page, &on: &bool, window, cx| {
                let change = |_: &Self, profile, _: &App| {
                    Some(Request::Edit(Edit::SetAutoSwitch {
                        profile,
                        enabled: !on,
                    }))
                };
                page.act(change, window, cx);
            }));
        let pin = Switch::new("pin-profile", pinned)
            .label("Pin this profile (turn off automatic switching)")
            .disabled(read_only || settings_refused)
            .on_change(cx.listener(|page, &on: &bool, window, cx| {
                let change = |_: &Self, id, _: &App| {
                    let profile = on.then_some(id);
                    Some(Request::Edit(Edit::Pin { profile }))
                };
                page.act(change, window, cx);
            }));
        let lock = Switch::new("lock-lighting", locked)
            .label("Use this profile's lighting everywhere")
            .disabled(read_only || settings_refused)
            .on_change(cx.listener(|page, &on: &bool, window, cx| {
                let change = |_: &Self, id, _: &App| {
                    let profile = on.then_some(id);
                    Some(Request::Edit(Edit::SetLightingLock { profile }))
                };
                page.act(change, window, cx);
            }));
        let disable = Switch::new("disable-lighting", off)
            .label("Disable lighting in this profile")
            .disabled(read_only || self.mouse(cx).is_none())
            .on_change(cx.listener(|page, &on: &bool, window, cx| {
                page.disable_lighting(on, window, cx);
            }));
        div()
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(section_label("SWITCH TO THIS PROFILE WHEN", cx))
            .children(table)
            .child(div().flex().child(add))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap(px(8.))
                    .pt(px(4.))
                    .child(never)
                    .child(pin)
                    .child(lock)
                    .child(disable),
            )
    }

    /// "What X changes": a row per setting, and the inherited ones if asked.
    fn what_changes(
        &self,
        summary: &ProfileSummary,
        detail: &ProfileDetail,
        read_only: bool,
        columns: u16,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let p = cx.palette().clone();
        let all = rows(detail);
        let own = all.iter().filter(|row| row.from == summary.id).count();
        let count = format!("{own} of {} settings", all.len());
        let list = self.profiles(cx).map(|profiles| profiles.list.as_slice());
        let shown = all
            .into_iter()
            .filter(|row| self.inherited || row.from == summary.id);
        let cells: Vec<AnyElement> = shown
            .enumerate()
            .map(|(i, row)| {
                let here = row.from == summary.id;
                let text = match row.value.is_empty() {
                    true => row.label.clone(),
                    false => format!("{} · {}", row.label, row.value),
                };
                let end = match here {
                    true => {
                        let row = row.clone();
                        Button::new(("reset", i), "reset")
                            .quiet()
                            .mono()
                            .disabled(read_only)
                            .on_click(cx.listener(move |page, _, window, cx| {
                                page.reset(&row, window, cx);
                            }))
                            .into_any_element()
                    }
                    false => {
                        let from = list.map(|list| name_of(list, &row.from));
                        div()
                            .flex_none()
                            .font_family(MONO_FONT)
                            .text_size(px(12.))
                            .text_color(p.muted_text)
                            .child(format!("from {}", from.unwrap_or_default()))
                            .into_any_element()
                    }
                };
                div()
                    .h(px(28.))
                    .min_w_0()
                    .px(px(10.))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .border_1()
                    .border_color(p.border)
                    .rounded(px(4.))
                    .bg(p.frame)
                    .child(
                        div()
                            .id(("change", i))
                            .test_support()
                            .role(Role::Label)
                            .aria_label(SharedString::from(text))
                            .flex()
                            .flex_1()
                            .min_w_0()
                            .items_center()
                            .gap(px(4.))
                            .when(!here, |text| text.text_color(p.muted_text))
                            .child(div().flex_none().child(row.label))
                            .child(div().flex_none().child("·"))
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .font_family(MONO_FONT)
                                    .text_size(px(12.))
                                    .when(here, |value| value.text_color(p.list_text))
                                    .child(row.value),
                            ),
                    )
                    .child(end)
                    .into_any_element()
            })
            .collect();
        let nothing = cells
            .is_empty()
            .then(|| div().text_color(p.muted_text).child("Nothing of its own."));
        let chip = div()
            .px(px(6.))
            .py(px(2.))
            .rounded(px(4.))
            .bg(p.panel)
            .font_family(MONO_FONT)
            .text_size(px(12.))
            .line_height(px(16.))
            .text_color(p.muted_text)
            .child(count);
        let heading = format!("WHAT {} CHANGES", summary.name.to_uppercase());
        let inherited = Checkbox::new("show-inherited", self.inherited)
            .label("Show inherited settings too")
            .disabled(read_only)
            .on_change(cx.listener(|page, &on: &bool, _, cx| {
                page.inherited = on;
                cx.notify();
            }));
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
                    .items_center()
                    .gap(px(8.))
                    .child(section_label(heading, cx))
                    .child(chip),
            )
            .child(
                div()
                    .grid()
                    .grid_cols(columns)
                    .gap_x(px(20.))
                    .gap_y(px(6.))
                    .children(cells),
            )
            .children(nothing)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(12.))
                    .pt(px(4.))
                    .child(inherited)
                    .child(
                        div()
                            // So that it wraps in a narrow window.
                            .min_w_0()
                            .font_family(MONO_FONT)
                            .text_size(px(12.))
                            .line_height(px(16.))
                            .text_color(p.muted_text)
                            .child(
                                "Inherited settings appear dimmed with the profile they come from.",
                            ),
                    ),
            )
    }

    /// "On the mouse": the slot, whether it's out of date, and "Save to mouse".
    fn on_the_mouse(&self, detail: &ProfileDetail, cx: &App) -> impl IntoElement + use<> {
        let p = cx.palette();
        let session = self.session.read(cx);
        let id = &detail.reply.resolved.profile;
        let state = page_state(session.state(), session.selected_device(), id);
        let stale = detail
            .reply
            .onboard
            .is_some_and(|slot| slot.state == OnboardState::OutOfDate);
        let mono = || {
            div()
                .font_family(MONO_FONT)
                .text_size(px(12.))
                .line_height(px(16.))
        };
        let slot = div()
            .flex()
            .flex_col()
            .items_start()
            .gap(px(4.))
            .child(
                mono()
                    .text_color(p.list_text)
                    .child(slot_line(detail, SystemTime::now())),
            )
            .children(stale.then(|| {
                div().id("out-of-date").test_support().child(
                    Tag::new(TagKind::Warning, "out of date on mouse").icon(IconName::RefreshCwOff),
                )
            }));
        div()
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(8.))
            .pt(px(12.))
            .border_t_1()
            .border_color(p.border)
            .child(section_label("ON THE MOUSE", cx))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .child(slot)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(12.))
                            .child(
                                mono()
                                    .text_color(p.muted_text)
                                    .child("Writes to the mouse's flash memory"),
                            )
                            .child(save_button(state, &self.session, id)),
                    ),
            )
            .children(
                (detail.reply.onboard_diff.as_ref())
                    .map(|diff| OnboardDiffList::new(diff, SystemTime::now())),
            )
    }

    fn detail(&self, columns: u16, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let (summary, detail) = self.shown(cx)?;
        let (summary, detail) = (summary.clone(), detail.clone());
        let session = self.session.read(cx);
        let read_only = page_state(session.state(), None, &summary.id).read_only;
        let banner = read_only_banner(session.state(), &summary.id);
        let title = self.title_row(read_only, cx);
        let switching = self.switching(&summary, &detail, read_only, cx);
        let what = self.what_changes(&summary, &detail, read_only, columns, cx);
        let mouse = self.on_the_mouse(&detail, cx);
        Some(
            div()
                .id("profile-detail")
                .flex_1()
                .min_w_0()
                .h_full()
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .gap(px(20.))
                .p(px(20.))
                .children(banner)
                .child(read_only_body(
                    div()
                        .flex_none()
                        .flex()
                        .flex_col()
                        .gap(px(20.))
                        .child(title)
                        .child(switching)
                        .child(what)
                        .child(mouse),
                    read_only,
                )),
        )
    }

    /// "● Active now: Shooter (ExampleShooter.exe in focus)".
    fn active_line(&self, cx: &App) -> Option<impl IntoElement + use<>> {
        let p = cx.palette();
        let profiles = self.profiles(cx)?;
        let (app, why) = active_reason(profiles);
        let name = name_of(&profiles.list, &profiles.active.id);
        Some(
            div()
                .flex()
                .items_center()
                .child(
                    div()
                        .size(px(8.))
                        .mr(px(8.))
                        .flex_none()
                        .rounded_full()
                        .bg(p.green),
                )
                .child(div().mr(px(4.)).child("Active now:"))
                .child(div().mr(px(4.)).text_color(p.text).child(name))
                .child("(")
                .children(app.map(|app| div().font_family(MONO_FONT).text_size(px(12.)).child(app)))
                .child(format!("{why})")),
        )
    }
}

/// An 11/600 `muted_text` section label.
pub(crate) fn section_label(label: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .text_size(px(11.))
        .line_height(px(14.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(cx.palette().muted_text)
        .child(label.into())
}

impl Render for ProfilesPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let actions = vec![
            Button::new("scan-games", "Scan for games")
                .on_click(cx.listener(|page, _, window, cx| page.scan_games(window, cx)))
                .into_any_element(),
            Button::new("new-child-profile", "+ New child profile")
                .disabled(self.selected.is_none())
                .on_click(cx.listener(|page, _, window, cx| {
                    page.new_profile(page.selected.clone(), window, cx)
                }))
                .into_any_element(),
            Button::new("new-profile", "+ New profile")
                .primary()
                .on_click(cx.listener(|page, _, window, cx| page.new_profile(None, window, cx)))
                .into_any_element(),
        ];
        let line = self.active_line(cx);
        let header = page_header("Profiles", line, actions, cx);
        let narrow = window.viewport_size().width < px(ONE_COLUMN_BELOW);
        let detail = self.detail(if narrow { 1 } else { 2 }, cx);
        div()
            .size_full()
            .flex()
            .flex_col()
            .text_size(px(13.))
            .line_height(px(18.))
            .child(header)
            .child(div().flex_1().min_h_0().child(split(
                "profiles-split",
                px(280.),
                px(200.)..px(520.),
                self.tree_column(cx),
                div().size_full().flex().children(detail),
            )))
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: the module's `gpui_kit::*` would shadow `#[test]`.
    use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
    use gpui_kit::{AnyWindowHandle, AppContext as _, Role, TestAppContext};
    use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};

    use crate::fake::FakeDaemon;
    use crate::model::{Edit, Opening, ProfileId, View};
    use crate::pages::testing::{self, click, leave_field, press, sent, type_over};
    use crate::protocol::{Envelope, Inbound, LinkWhen, MouseSetting, Request};

    /// Clicks a row's control, whose id is its name and index.
    fn click_row(window: AnyWindowHandle, row: (&'static str, usize), cx: &mut TestAppContext) {
        cx.update_window(window, |_, window, cx| window.click(row, cx))
            .unwrap();
        cx.run_until_parked();
    }

    type Requests = UnboundedReceiver<Envelope>;

    const SHOOTER_EXE: &str = r"D:\Games\ExampleShooter\ExampleShooter.exe";

    /// The page, and a daemon that answers when `report` is called.
    struct Page {
        window: AnyWindowHandle,
        requests: Requests,
        replies: UnboundedSender<Inbound>,
        daemon: FakeDaemon,
    }

    fn open(cx: &mut TestAppContext) -> Page {
        let opening = Opening {
            view: View::Profiles,
            ..Opening::default()
        };
        let (window, requests, replies) = testing::open(opening, cx);
        Page {
            window,
            requests,
            replies,
            daemon: FakeDaemon::seeded(),
        }
    }

    fn id(id: &str) -> ProfileId {
        ProfileId::new(id).unwrap()
    }

    fn change(change: Edit) -> Request {
        Request::Edit(change)
    }

    fn mouse(profile: &str, setting: MouseSetting) -> Request {
        change(Edit::SetMouse {
            profile: id(profile),
            mouse: "g502-lightspeed".into(),
            settings: vec![setting],
        })
    }

    impl Page {
        fn click(&self, element: &'static str, cx: &mut TestAppContext) {
            click(self.window, element, cx);
        }

        fn sent(&mut self) -> Vec<Request> {
            sent(&mut self.requests)
        }

        /// Reports what the daemon would after `request`.
        fn report(&mut self, request: Request, cx: &mut TestAppContext) {
            for message in self.daemon.handle(request) {
                if let Inbound::Update(_) = message {
                    self.replies.send(message).unwrap();
                }
            }
            cx.run_until_parked();
        }

        /// (shown, disabled, checked) of an element.
        fn find(
            &self,
            element: &'static str,
            cx: &mut TestAppContext,
        ) -> Option<(Option<bool>, Option<bool>)> {
            cx.update_window(self.window, |_, window, cx| {
                window.render_frame(cx);
                let found = window.try_find(element);
                found.map(|f| (f.disabled(), f.checked()))
            })
            .unwrap()
        }

        fn shows(&self, element: &'static str, cx: &mut TestAppContext) -> bool {
            self.find(element, cx).is_some()
        }

        fn checked(&self, element: &'static str, cx: &mut TestAppContext) -> bool {
            let (_, checked) = self.find(element, cx).expect(element);
            checked.expect("a switch")
        }

        fn labelled(&self, label: &str, cx: &mut TestAppContext) -> bool {
            cx.update_window(self.window, |_, window, cx| {
                window.render_frame(cx);
                window.try_find_by_label(label).is_some()
            })
            .unwrap()
        }

        /// Whether a click opens the select inside `element`.
        fn opens(&self, element: &'static str, cx: &mut TestAppContext) -> bool {
            self.click(element, cx);
            let open = cx
                .update_window(self.window, |_, window, cx| {
                    window.render_frame(cx);
                    let inside = window.within(element).elements();
                    let combo = inside.iter().find(|e| e.role() == Some(Role::ComboBox));
                    combo.expect("the select").expanded() == Some(true)
                })
                .unwrap();
            if open {
                press(self.window, "escape", cx);
            }
            open
        }

        /// Opens the select in `element` and takes the row `key` moves to.
        fn pick(&self, element: &'static str, key: &str, cx: &mut TestAppContext) {
            self.click(element, cx);
            press(self.window, key, cx);
            press(self.window, "enter", cx);
        }
    }

    #[gpui_kit::test]
    fn changing_when_sends_set_link_when(cx: &mut TestAppContext) {
        let mut page = open(cx);
        click_row(page.window, ("link-when", 0usize), cx);
        press(page.window, "down", cx);
        press(page.window, "enter", cx);
        let when = change(Edit::SetLinkWhen {
            profile: id("shooter"),
            app: SHOOTER_EXE.into(),
            when: LinkWhen::Running,
        });
        assert_eq!(page.sent(), [when]);
    }

    #[gpui_kit::test]
    fn removing_a_link_sends_unlink(cx: &mut TestAppContext) {
        let mut page = open(cx);
        // The × shows under the pointer.
        cx.update_window(page.window, |_, window, cx| {
            window.hover(("link-when", 1usize), cx)
        })
        .unwrap();
        click_row(page.window, ("link-remove", 1usize), cx);
        let unlink = Edit::UnlinkApp {
            profile: id("shooter"),
            app: r"D:\Games\Arena\".into(),
        };
        assert_eq!(page.sent(), [Request::Edit(unlink)]);
    }

    #[gpui_kit::test]
    fn use_everywhere_sets_and_clears_the_lock(cx: &mut TestAppContext) {
        let mut page = open(cx);
        assert!(!page.checked("lock-lighting", cx));
        page.click("lock-lighting", cx);
        let lock = |profile| change(Edit::SetLightingLock { profile });
        assert_eq!(page.sent(), [lock(Some(id("shooter")))]);
        page.report(lock(Some(id("shooter"))), cx);
        assert!(page.checked("lock-lighting", cx));
        // Only the holder's switch is on.
        page.click("profile-racing", cx);
        assert!(!page.checked("lock-lighting", cx));
        page.click("profile-shooter", cx);
        page.click("lock-lighting", cx);
        assert_eq!(page.sent(), [lock(None)]);
    }

    #[gpui_kit::test]
    fn disable_lighting_is_one_inherited_setting(cx: &mut TestAppContext) {
        let mut page = open(cx);
        assert!(page.labelled("Lighting · on", cx));
        page.click("disable-lighting", cx);
        let off = mouse("shooter", MouseSetting::LightingOff(Some(true)));
        assert_eq!(page.sent(), std::slice::from_ref(&off));
        page.report(off, cx);
        assert!(page.labelled("Lighting · off", cx));
        // It is the sixth row; its reset inherits again.
        click_row(page.window, ("reset", 5usize), cx);
        assert_eq!(
            page.sent(),
            [mouse("shooter", MouseSetting::LightingOff(None))]
        );
    }

    #[gpui_kit::test]
    fn default_cannot_be_deleted_or_reparented(cx: &mut TestAppContext) {
        let mut page = open(cx);
        let disabled = |page: &Page, cx: &mut TestAppContext| {
            page.find("profile-delete", cx).expect("delete").0 == Some(true)
        };
        assert!(!disabled(&page, cx));
        assert!(page.opens("profile-parent", cx));
        page.click("profile-default", cx);
        assert!(disabled(&page, cx));
        assert!(!page.opens("profile-parent", cx));
        assert_eq!(page.sent(), []);
    }

    #[gpui_kit::test]
    fn picking_a_parent_sends_set_parent(cx: &mut TestAppContext) {
        let mut page = open(cx);
        // The rows are Browser, Default, Desktop, Games, Racing, Strategy; Games is picked.
        page.pick("profile-parent", "up", cx);
        let parent = Edit::SetParent {
            profile: id("shooter"),
            parent: id("desktop"),
        };
        assert_eq!(page.sent(), [change(parent)]);
    }

    #[gpui_kit::test]
    fn the_switches_send_never_switch_and_pin(cx: &mut TestAppContext) {
        let mut page = open(cx);
        page.click("never-switch", cx);
        let never = Edit::SetAutoSwitch {
            profile: id("shooter"),
            enabled: false,
        };
        assert_eq!(page.sent(), [change(never)]);
        page.click("pin-profile", cx);
        let pin = Edit::Pin {
            profile: Some(id("shooter")),
        };
        assert_eq!(page.sent(), [Request::Edit(pin)]);
    }

    #[gpui_kit::test]
    fn a_name_goes_once_to_the_profile_it_was_typed_for(cx: &mut TestAppContext) {
        let mut page = open(cx);
        let rename = |name: &str| {
            change(Edit::RenameProfile {
                profile: id("shooter"),
                name: name.into(),
            })
        };
        page.click("profile-name", cx);
        type_over(page.window, "Arena", cx);
        assert_eq!(page.sent(), [], "nothing per key");
        press(page.window, "enter", cx);
        leave_field(page.window, cx);
        assert_eq!(page.sent(), [rename("Arena")]);

        // Picking another profile with a name half typed.
        page.click("profile-name", cx);
        type_over(page.window, "Duel", cx);
        page.click("profile-racing", cx);
        leave_field(page.window, cx);
        assert_eq!(page.sent(), [rename("Duel")]);

        // An empty one is dropped.
        page.click("profile-name", cx);
        type_over(page.window, " ", cx);
        press(page.window, "enter", cx);
        assert_eq!(page.sent(), []);
    }

    #[gpui_kit::test]
    fn the_tree_keeps_its_selection_and_folds(cx: &mut TestAppContext) {
        let mut page = open(cx);
        page.click("profile-browser", cx);
        page.click("chevron-desktop", cx);
        assert!(!page.shows("profile-browser", cx));
        // A change that refills the tree.
        let create = Request::Edit(Edit::CreateProfile {
            id: id("flight"),
            name: Some("Flight".into()),
            parent: Some(id("games")),
        });
        page.report(create, cx);
        assert!(page.shows("profile-flight", cx));
        assert!(!page.shows("profile-browser", cx), "still folded");
        // Desktop, which the chevron selected, is still the one shown.
        page.click("never-switch", cx);
        let never = Edit::SetAutoSwitch {
            profile: id("desktop"),
            enabled: false,
        };
        assert_eq!(page.sent(), [change(never)]);
    }

    #[gpui_kit::test]
    fn a_search_narrows_the_tree(cx: &mut TestAppContext) {
        let mut page = open(cx);
        page.click("profile-search", cx);
        type_over(page.window, "arena", cx);
        assert!(page.shows("profile-shooter", cx));
        assert!(page.shows("profile-games", cx));
        assert!(!page.shows("profile-racing", cx));
        type_over(page.window, "racing", cx);
        // The detail stays on the profile it was on.
        assert!(!page.shows("profile-shooter", cx));
        page.click("never-switch", cx);
        let never = Edit::SetAutoSwitch {
            profile: id("shooter"),
            enabled: false,
        };
        assert_eq!(page.sent(), [change(never)]);
    }

    #[gpui_kit::test]
    fn inherited_rows_show_when_asked(cx: &mut TestAppContext) {
        let page = open(cx);
        assert!(!page.labelled("Report rate · 1000 Hz", cx));
        page.click("show-inherited", cx);
        assert!(page.labelled("Report rate · 1000 Hz", cx));
    }

    #[gpui_kit::test]
    fn the_diff_lists_what_changed_since_the_save(cx: &mut TestAppContext) {
        let mut page = open(cx);
        let row = |page: &Page, cx: &mut TestAppContext| {
            cx.update_window(page.window, |_, window, cx| {
                window.render_frame(cx);
                window.try_find(("diff-row", 0usize)).is_some()
            })
            .unwrap()
        };
        assert!(page.shows("onboard-diff", cx));
        assert!(page.shows("diff-matches", cx));
        assert!(!row(&page, cx));
        let rate = mouse("shooter", MouseSetting::ReportRate(Some(500)));
        page.report(rate, cx);
        assert!(!page.shows("diff-matches", cx));
        assert!(row(&page, cx));
    }

    #[gpui_kit::test]
    fn a_profile_with_no_slot_has_no_diff(cx: &mut TestAppContext) {
        let page = open(cx);
        page.click("profile-games", cx);
        assert!(!page.shows("onboard-diff", cx));
    }

    #[gpui_kit::test]
    fn out_of_date_is_tagged(cx: &mut TestAppContext) {
        let mut page = open(cx);
        assert!(!page.shows("out-of-date", cx));
        let rate = mouse("shooter", MouseSetting::ReportRate(Some(500)));
        page.report(rate, cx);
        assert!(page.shows("out-of-date", cx));
    }
}
