//! The `widgets` dev screen: every wrapper in each state on one page, with made-up data. An open
//! menu, dialog or notice takes a click.

use tavo_core::PRODUCT_NAME;
use std::rc::Rc;

use gpui_kit::*;

use crate::assets::MONO_FONT;
use crate::theme::ActivePalette as _;
// gpui has a `Menu` of its own, so ours is named to win over the glob.
use crate::widgets::Menu;
use crate::widgets::*;

/// Screen 14's preset swatches.
const SWATCHES: [[u8; 3]; 8] = [
    [255, 107, 107],
    [122, 162, 247],
    [42, 195, 222],
    [158, 206, 106],
    [224, 175, 104],
    [187, 154, 247],
    [247, 118, 142],
    [192, 202, 245],
];

pub struct Gallery {
    text: Entity<InputState>,
    search: Entity<InputState>,
    number: Entity<InputState>,
    dead_number: Entity<InputState>,
    select: Entity<SelectState<Vec<SharedString>>>,
    theme: Entity<SelectState<Vec<SharedString>>>,
    slider: Entity<SliderState>,
    dead_slider: Entity<SliderState>,
    tree: Entity<TreeState>,
    switched: bool,
    checked: bool,
    radio: usize,
    segment: usize,
    row: usize,
    swatch: usize,
    /// What the last dialog resolved to.
    answer: SharedString,
    _slider: Subscription,
}

impl Gallery {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut input = |value: &'static str, hint: &'static str| {
            cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(hint)
                    .default_value(value)
            })
        };
        let text = input("Shooter", "Name");
        let search = input("", "Search profiles or apps");
        let number = input("1600", "");
        let dead_number = input("4000", "");
        let mut select = |items: [&'static str; 2]| {
            cx.new(|cx| {
                let items = items.map(SharedString::from).into();
                SelectState::new(items, Some(IndexPath::new(0)), window, cx)
            })
        };
        let theme = select(["Tokyo Night", "Tokyo Day"]);
        let select = select(["Games", "Desktop"]);
        let mut slider = || cx.new(|_| SliderState::new().max(100.).default_value(80.));
        let (slider, dead_slider) = (slider(), slider());
        let tree = cx.new(|cx| {
            let games = TreeItem::new("games", "Games").expanded(true).children([
                TreeItem::new("shooter", "Shooter"),
                TreeItem::new("racing", "Racing"),
            ]);
            let desktop =
                TreeItem::new("desktop", "Desktop").children([TreeItem::new("browser", "Browser")]);
            let root = TreeItem::new("default", "Default")
                .expanded(true)
                .children([desktop, games]);
            TreeState::new(cx).items(vec![root])
        });
        // Default, Desktop (closed), Games, Shooter.
        tree.update(cx, |tree, cx| tree.set_selected_index(Some(3), cx));
        Gallery {
            _slider: cx.observe(&slider, |_, _, cx| cx.notify()),
            text,
            search,
            number,
            dead_number,
            select,
            theme,
            slider,
            dead_slider,
            tree,
            switched: true,
            checked: true,
            radio: 1,
            segment: 3,
            row: 1,
            swatch: 0,
            answer: "no dialog answered yet".into(),
        }
    }

    /// A control's callback that changes the page.
    fn set<T: 'static>(
        cx: &mut Context<Self>,
        change: impl Fn(&mut Self, &T) + 'static,
    ) -> impl Fn(&T, &mut Window, &mut App) + 'static {
        let this = cx.weak_entity();
        move |value, _, cx| {
            let _ = this.update(cx, |this, cx| {
                change(this, value);
                cx.notify();
            });
        }
    }

    fn controls(&mut self, cx: &mut Context<Self>) -> Vec<Div> {
        let segments: Vec<SharedString> = ["125", "250", "500", "1000 Hz"].map(Into::into).into();
        let this = cx.weak_entity();
        let segment = move |ix, _: &mut Window, cx: &mut App| {
            let _ = this.update(cx, |this, cx| {
                this.segment = ix;
                cx.notify();
            });
        };
        vec![
            section("Buttons", cx).child(
                line()
                    .child(Button::new("primary", "Primary").primary())
                    .child(Button::new("secondary", "Secondary"))
                    .child(Button::new("ghost", "Ghost").ghost())
                    .child(Button::new("danger", "Delete").danger_ghost())
                    .child(Button::new("destructive", "Delete").destructive())
                    .child(Button::new("link", "Open file").link()),
            ),
            line()
                .child(Button::save_to_mouse("save"))
                .child(Button::icon_only("pin", IconName::Pin).tooltip("Pin this profile"))
                .child(Button::new("off", "Disabled").primary().disabled(true))
                .child(Button::new("busy", "Loading").loading(true)),
            section("Inputs and selects", cx)
                .child(
                    line()
                        .child(div().w(px(160.)).child(TextInput::new(&self.text)))
                        .child(
                            div()
                                .w(px(220.))
                                .child(TextInput::new(&self.search).prefix_icon(IconName::Search)),
                        ),
                )
                .child(
                    line()
                        .child(
                            div()
                                .w(px(124.))
                                .child(NumberField::new(&self.number).unit("DPI")),
                        )
                        .child(
                            div().w(px(124.)).child(
                                NumberField::new(&self.dead_number)
                                    .unit("ms")
                                    .disabled(true),
                            ),
                        )
                        .child(div().w(px(140.)).child(Select::new(&self.select))),
                ),
            section("Segmented, switches and tags", cx)
                .child(
                    line()
                        .child(Segmented::new("rate", &segments, self.segment).on_change(segment))
                        .child(
                            Switch::new("on", self.switched)
                                .on_change(Self::set(cx, |this, on| this.switched = *on)),
                        )
                        .child(Switch::new("off-switch", false))
                        .child(Switch::new("dead-switch", true).disabled(true)),
                )
                .child(
                    line()
                        .child(Tag::new(TagKind::Neutral, "native").mono())
                        .child(Tag::new(TagKind::Warning, "software").mono())
                        .child(Tag::new(TagKind::Accent, "Set in Shooter"))
                        .child(Tag::new(TagKind::Success, "Active now"))
                        .child(Tag::new(TagKind::Danger, "2 problems")),
                ),
        ]
    }

    fn choices(&mut self, cx: &mut Context<Self>) -> Vec<Div> {
        let value = format!("{:.0} %", self.slider.read(cx).value().end());
        let checkbox = line()
            .child(
                Checkbox::new("check", self.checked)
                    .label("Show inherited settings too")
                    .on_change(Self::set(cx, |this, on| this.checked = *on)),
            )
            .child(Checkbox::new("unchecked", false).label("Off"))
            .child(
                Checkbox::new("check-dead", true)
                    .label("Disabled")
                    .disabled(true),
            );
        let radios = line()
            .children((0..2).map(|ix| {
                Radio::new(("radio", ix), self.radio == ix)
                    .label("Default")
                    .on_change(Self::set(cx, move |this, _| this.radio = ix))
            }))
            .child(
                Radio::new("radio-dead", false)
                    .label("Disabled")
                    .disabled(true),
            );
        let swatches = line().children(SWATCHES.into_iter().enumerate().map(|(ix, rgb)| {
            let this = cx.weak_entity();
            Swatch::new(("swatch", ix), rgb)
                .selected(self.swatch == ix)
                .on_click(move |_, _, cx| {
                    let _ = this.update(cx, |this, cx| {
                        this.swatch = ix;
                        cx.notify();
                    });
                })
        }));
        vec![
            section("Slider", cx)
                .child(Slider::new(&self.slider).value_text(value))
                .child(
                    Slider::new(&self.dead_slider)
                        .value_text("off")
                        .disabled(true),
                ),
            section("Checkboxes and radios", cx)
                .child(checkbox)
                .child(radios),
            section("Swatches", cx).child(swatches),
        ]
    }

    fn lists(&mut self, cx: &mut Context<Self>) -> Vec<Div> {
        let p = cx.palette().clone();
        let rows = ["800 DPI", "1600 DPI", "3200 DPI"]
            .into_iter()
            .enumerate()
            .map(|(ix, label)| {
                let this = cx.weak_entity();
                ListRow::new(("stage", ix))
                    .selected(self.row == ix)
                    .child(div().font_family(MONO_FONT).child(label))
                    .on_click(move |_, _, cx| {
                        let _ = this.update(cx, |this, cx| {
                            this.row = ix;
                            cx.notify();
                        });
                    })
            })
            .collect::<Vec<_>>();
        let list = div()
            .border_1()
            .border_color(p.border)
            .rounded(px(6.))
            .children(rows)
            .child(
                ListRow::new("linked")
                    .disabled(true)
                    .child("ExampleShooter.exe, already linked (disabled)"),
            )
            .child(
                ListRow::new("tall")
                    .h(px(32.))
                    .child(div().flex_1().child("A 32 row"))
                    .child(Button::new("restore", "Restore").ghost()),
            );
        let row = |entry: &_, _: &mut _, _: &mut _| {
            let entry: &crate::widgets::TreeEntry = entry;
            let id = entry.item().id.as_ref();
            ProfileRow {
                set: if id == "default" { 12 } else { 4 },
                fallback: id == "default",
                active: id == "shooter",
            }
        };
        let tree = ProfileTree::new(&self.tree, row, Rc::new(|_, _, _, _| {}));
        vec![
            section("List rows", cx).child(list),
            section("Profile tree", cx).child(div().h(px(150.)).child(tree)),
        ]
    }

    fn containers(&mut self, cx: &mut Context<Self>) -> Vec<Div> {
        let p = cx.palette();
        let muted = p.muted_text;
        let header = div()
            .flex()
            .flex_1()
            .items_center()
            .child(Tag::new(TagKind::Accent, "Set in Shooter"))
            .child(
                div()
                    .ml_auto()
                    .child(Button::new("override", "Override in Shooter").link()),
            );
        let add: MenuAction = Rc::new(|_, _| {});
        let steps = ["Key down", "Key up", "Delay", "Click", "Text"]
            .map(|step| (SharedString::from(step), add.clone()))
            .into();
        vec![
            section("Card", cx).child(
                Card::new()
                    .title("Logo")
                    .header_suffix(header)
                    .child(div().text_color(muted).child("Cards hold their rows here.")),
            ),
            section("Setting rows", cx)
                .gap_0()
                .child(
                    SettingRow::new("Start with Windows")
                        .hint("Asks for administrator permission once")
                        .control(Switch::new("start", true))
                        .control(Icon::new(IconName::Shield).color(cx.palette().yellow)),
                )
                .child(
                    SettingRow::new("Theme")
                        .control(div().w(px(140.)).child(Select::new(&self.theme)))
                        .control(Button::new("themes", "Open folder").ghost()),
                ),
            section("Menu and spinner", cx).child(
                line()
                    .child(Menu::button("add-step", "+ Add step", steps))
                    .child(Spinner::new())
                    .child("Looking in Steam, Epic, GOG, Xbox..."),
            ),
        ]
    }

    fn states(&mut self, cx: &mut Context<Self>) -> Vec<Div> {
        let p = cx.palette();
        let border = p.border;
        let framed = move || div().border_1().border_color(border).rounded(px(6.)).py_4();
        vec![
            section("Banner", cx).child(
                Banner::new("This profile's file has a problem, so it's read-only here.")
                    .location("profiles/shooter.toml line 14 · unknown key \"dpi_stage\"")
                    .action(Button::new("open-file", "Open file")),
            ),
            section("Empty and blocked states", cx)
                .child(
                    framed().child(
                        EmptyState::new(
                            IconName::CircleAlert,
                            Tone::Bad,
                            &format!("{PRODUCT_NAME} couldn't start its background service."),
                        )
                        .error("tavod exited: the pipe is already in use")
                        .line("Log: %LOCALAPPDATA%\\tavo\\logs\\tavod.log")
                        .actions(vec![
                            Button::new("retry", "Retry").primary(),
                            Button::new("logs", "Open log folder").ghost(),
                        ]),
                    ),
                )
                .child(
                    framed().child(
                        EmptyState::new(IconName::Usb, Tone::Neutral, "No device found.")
                            .line("Plug in the receiver."),
                    ),
                ),
        ]
    }

    fn overlays(&mut self, cx: &mut Context<Self>) -> Vec<Div> {
        let muted = cx.palette().muted_text;
        let this = cx.weak_entity();
        // Writes what a dialog resolved to under the buttons.
        let report = move |task: Task<bool>, window: &mut Window, cx: &mut App| {
            let this = this.clone();
            window
                .spawn(cx, async move |cx| {
                    let confirmed = task.await;
                    let _ = this.update(cx, |this, cx| {
                        this.answer = format!("last dialog resolved {confirmed}").into();
                        cx.notify();
                    });
                })
                .detach();
        };
        let ask = |id: &'static str, label: &'static str, destructive: bool| {
            let report = report.clone();
            Button::new(id, label).on_click(move |_, window, cx| {
                let spec = ConfirmSpec {
                    title: "Delete Games?".into(),
                    body: "Its children Shooter, Strategy and Racing move up to Default. You can \
                           undo this."
                        .into(),
                    items: if destructive {
                        Vec::new()
                    } else {
                        vec!["lghub_agent.exe".into(), "G HUB's tray app".into()]
                    },
                    confirm_label: if destructive { "Delete" } else { "Quit G HUB" }.into(),
                    destructive,
                    enter_needs_focus: false,
                };
                let task = confirm(window, cx, spec);
                report(task, window, cx);
            })
        };
        let open = {
            let report = report.clone();
            Button::new("open-dialog", "Dialog with a left button").on_click(
                move |_, window, cx| {
                    let spec = DialogSpec {
                        title: "Add app or folder to Shooter".into(),
                        body: Rc::new(|_, _| {
                            ListRow::new("browser")
                                .selected(true)
                                .child("ExampleBrowser.exe")
                                .into_any_element()
                        }),
                        left: Some(Rc::new(|_, _| {
                            Button::new("browse", "Browse for app...").into_any_element()
                        })),
                        confirm: Some(("Add".into(), ButtonKind::Primary)),
                        live: None,
                        on_confirm: None,
                        handle: DialogHandle::default(),
                        enter_needs_focus: false,
                        width: px(560.),
                    };
                    let task = open_dialog(window, cx, spec);
                    report(task, window, cx);
                },
            )
        };
        let show = |id: &'static str, label: &'static str, kind: NoticeKind| {
            Button::new(id, label).on_click(move |_, window, cx| {
                let (icon, title, detail) = match kind {
                    NoticeKind::Info => (
                        IconName::ArrowLeftRight,
                        "Switched to Shooter",
                        Some("ExampleShooter.exe in focus"),
                    ),
                    NoticeKind::Warning => (
                        IconName::BatteryLow,
                        "Battery low: 15%",
                        Some("G502 LIGHTSPEED"),
                    ),
                    NoticeKind::Error => (
                        IconName::CircleAlert,
                        "Couldn't apply DPI: mouse didn't answer",
                        None,
                    ),
                };
                notice(window, cx, kind, icon, title, detail.map(Into::into));
            })
        };
        vec![
            section("Dialogs", cx)
                .child(
                    line()
                        .child(ask("ask-delete", "Destructive confirm", true))
                        .child(ask("ask-quit", "Confirm with a list", false))
                        .child(open),
                )
                .child(div().text_color(muted).child(self.answer.clone())),
            section("Notices", cx).child(
                line()
                    .child(show("info", "Info", NoticeKind::Info))
                    .child(show("warning", "Warning", NoticeKind::Warning))
                    .child(show("error", "Error", NoticeKind::Error)),
            ),
        ]
    }
}

fn section(title: &'static str, cx: &App) -> Div {
    div().flex().flex_col().gap(px(8.)).child(
        div()
            .text_size(px(11.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(cx.palette().muted_text)
            .child(title.to_uppercase()),
    )
}

fn line() -> Div {
    div().flex().flex_wrap().items_center().gap(px(8.))
}

fn column(sections: impl IntoIterator<Item = Div>) -> Div {
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(16.))
        .children(sections)
}

impl Render for Gallery {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut left = self.controls(cx);
        left.extend(self.choices(cx));
        left.extend(self.lists(cx));
        let mut right = self.containers(cx);
        right.extend(self.states(cx));
        right.extend(self.overlays(cx));
        div()
            .id("gallery")
            .size_full()
            .overflow_y_scroll()
            .text_size(px(13.))
            .line_height(px(18.))
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(20.))
                    .p(px(16.))
                    .child(column(left))
                    .child(column(right)),
            )
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{AppContext as _, TestAppContext};

    use super::Gallery;

    #[gpui_kit::test]
    fn gallery_draws(cx: &mut TestAppContext) {
        let window = cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::init(cx);
            crate::widgets::init(cx);
            gpui_kit::open_window(Default::default(), cx, |window, cx| {
                cx.new(|cx| Gallery::new(window, cx))
            })
        });
        let window = cx
            .foreground_executor()
            .block_test(window)
            .expect("open window")
            .0;
        cx.update_window(window, |_, window, cx| window.render_frame(cx))
            .unwrap();
    }
}
