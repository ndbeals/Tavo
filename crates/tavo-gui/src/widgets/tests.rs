//! GPUI tests: the sizes the Components table fixes, the callbacks, and the icon swap.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::component::resolve_icon_path;
use gpui_kit::test::{TestEventExt as _, TestWindowExt as _};
use gpui_kit::{
    AnyWindowHandle, App, AppContext as _, AssetSource as _, Background, Bounds, Context,
    ElementId, Entity, InputEvent as _, InteractiveElement as _, IntoElement, Keystroke,
    MouseDownEvent, MouseUpEvent, ParentElement as _, Pixels, Render, SharedString, Styled as _,
    Subscription, TestAppContext, TestSupportExt as _, Window, WindowBounds, WindowOptions, div,
    point, px, size,
};

use super::icon::ICONS;
use super::*;
use crate::assets::{AppAssets, load_fonts};
use crate::theme::ActivePalette as _;

type Log = Rc<RefCell<Vec<String>>>;

struct Probe {
    log: Log,
    input: Entity<InputState>,
    select: Entity<SelectState<Vec<SharedString>>>,
}

/// A recorder for one callback: `record(&log)(what)`.
fn record(log: &Log) -> impl Fn(String) + 'static {
    let log = log.clone();
    move |what| log.borrow_mut().push(what)
}

fn probe(id: &'static str) -> gpui_kit::Stateful<gpui_kit::Div> {
    div().id(id)
}

fn labels(names: &[&'static str]) -> Vec<SharedString> {
    names.iter().map(|&name| name.into()).collect()
}

fn devices() -> Vec<RailItem> {
    vec![
        RailItem::new(IconName::Mouse, "G502 LIGHTSPEED")
            .selected(true)
            .battery(BatteryLine::new(78, Tone::Ok))
            .state("Connected"),
        RailItem::new(IconName::Headphones, "PRO X Headset")
            .offline(true)
            .state("Offline"),
    ]
}

impl Render for Probe {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let button = record(&self.log);
        let blocked = record(&self.log);
        let toggled = record(&self.log);
        let segment = record(&self.log);
        let rail = record(&self.log);
        let nav = record(&self.log);
        let action = record(&self.log);
        let device = record(&self.log);
        let opened = record(&self.log);
        let block = DeviceBlock::new(
            "G502 LIGHTSPEED",
            Some(BatteryLine::new(78, Tone::Ok).tooltip("4.02 V")),
            "Connected",
        )
        .problems(2);
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                TitleBar::new().actions(
                    Button::icon_only("undo", IconName::Undo2)
                        .compact()
                        .on_click(move |_, _, _| action("undo".into())),
                ),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .child(
                        Rail::new(devices()).on_select(move |ix, _, _| rail(format!("rail {ix}"))),
                    )
                    .child(Sidebar::new(
                        DeviceDropdown::new(devices(), block)
                            .on_select(move |ix, _, _| device(format!("device {ix}")))
                            .on_open_change(move |open, _, _| opened(format!("open {open}"))),
                        vec![
                            NavItem::new(IconName::Mouse, "Buttons").active(true),
                            NavItem::new(IconName::Gauge, "DPI")
                                .on_click(move |_, _, _| nav("nav DPI".into())),
                        ],
                        Button::icon_only("gear", IconName::Settings),
                    ))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .items_start()
                            .gap_2()
                            .child(
                                probe("p-button").test_support().child(
                                    Button::new("b", "Button")
                                        .primary()
                                        .on_click(move |_, _, _| button("button".into())),
                                ),
                            )
                            .child(
                                Button::new("off", "Off")
                                    .tooltip("Why not")
                                    .disabled(true)
                                    .on_click(move |_, _, _| blocked("blocked".into())),
                            )
                            .child(Button::save_to_mouse("save"))
                            .child(Button::new("link", "Open file").link())
                            .child(
                                probe("p-input").test_support().w(px(160.)).child(
                                    TextInput::new(&self.input).prefix_icon(IconName::Search),
                                ),
                            )
                            .child(
                                probe("p-select")
                                    .test_support()
                                    .w(px(140.))
                                    .child(Select::new(&self.select).dot(Some(gpui_kit::white()))),
                            )
                            .child(
                                probe("p-segmented").test_support().child(
                                    Segmented::new("seg", &labels(&["Base", "G-Shift"]), 0)
                                        .on_change(move |ix, _, _| segment(format!("seg {ix}"))),
                                ),
                            )
                            .child(
                                Switch::new("switch", false)
                                    .on_change(move |on, _, _| toggled(format!("switch {on}"))),
                            )
                            .child(Tag::new(TagKind::Warning, "software").mono()),
                    ),
            )
    }
}

fn start(cx: &mut App) {
    gpui_kit::init(cx);
    load_fonts(cx);
    crate::theme::init(cx);
}

fn open(cx: &mut TestAppContext) -> (AnyWindowHandle, Log) {
    let log = Log::default();
    let handle = cx.update(|cx| {
        start(cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds {
                origin: Default::default(),
                size: size(px(1280.), px(760.)),
            })),
            ..Default::default()
        };
        let log = log.clone();
        gpui_kit::open_window(options, cx, move |window, cx| {
            let input = cx.new(|cx| InputState::new(window, cx));
            let select = cx.new(|cx| {
                let items = labels(&["Shooter", "Racing"]);
                SelectState::new(items, Some(IndexPath::new(0)), window, cx)
            });
            cx.new(|_| Probe { log, input, select })
        })
    });
    let handle = cx
        .foreground_executor()
        .block_test(handle)
        .expect("open window")
        .0;
    cx.run_until_parked();
    (handle, log)
}

fn bounds(
    window: AnyWindowHandle,
    id: impl Into<ElementId>,
    cx: &mut TestAppContext,
) -> Bounds<Pixels> {
    let id = id.into();
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.find(id).bounds()
    })
    .unwrap()
}

fn wh(
    window: AnyWindowHandle,
    id: impl Into<ElementId>,
    cx: &mut TestAppContext,
) -> (Pixels, Pixels) {
    let size = bounds(window, id, cx).size;
    (size.width, size.height)
}

fn shown(window: AnyWindowHandle, id: &'static str, cx: &mut TestAppContext) -> bool {
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.try_find(id).is_some()
    })
    .unwrap()
}

fn click(window: AnyWindowHandle, id: impl Into<ElementId>, cx: &mut TestAppContext) {
    let id = id.into();
    cx.update_window(window, |_, window, cx| window.click(id, cx))
        .unwrap();
    cx.run_until_parked();
}

fn child(parent: &'static str, name: &'static str) -> ElementId {
    ElementId::NamedChild(Arc::new(ElementId::Name(parent.into())), name.into())
}

#[gpui_kit::test]
fn save_to_mouse_has_an_amber_icon(cx: &mut TestAppContext) {
    cx.update(|cx| {
        start(cx);
        let palette = cx.palette();
        let tint = Button::save_to_mouse("save").icon_tint(palette);
        assert_eq!(tint, Some(palette.yellow));
        assert_eq!(Button::new("b", "Plain").icon_tint(palette), None);
    });
}

#[gpui_kit::test]
fn button_is_28_high(cx: &mut TestAppContext) {
    let (window, _) = open(cx);
    for id in ["p-button", "p-input", "p-select", "p-segmented"] {
        assert_eq!(wh(window, id, cx).1, px(28.), "{id}");
    }
    for id in ["b", "off", "save", "link"] {
        assert_eq!(wh(window, id, cx).1, px(28.), "{id}");
    }
    assert_eq!(wh(window, "gear", cx), (px(28.), px(28.)));
}

#[gpui_kit::test]
fn shell_pieces_have_the_design_sizes(cx: &mut TestAppContext) {
    let (window, _) = open(cx);
    assert_eq!(wh(window, "title-bar", cx).1, px(34.));
    for id in ["undo", "window-minimize", "window-maximize", "window-close"] {
        assert_eq!(wh(window, id, cx), (px(26.), px(24.)), "{id}");
    }
    // Screen 17: controls end 16 from the edge, actions 16 before them.
    let close = bounds(window, "window-close", cx);
    assert_eq!(
        bounds(window, "title-bar", cx).right() - close.right(),
        px(16.)
    );
    let minimize = bounds(window, "window-minimize", cx);
    assert_eq!(
        minimize.left() - bounds(window, "undo", cx).right(),
        px(16.)
    );
    // The gear's 16 icon, centred in its 28 button, sits 16 in from the sidebar's edge.
    let gear = bounds(window, "gear", cx);
    assert_eq!(
        gear.left() + px(6.) - bounds(window, "sidebar", cx).left(),
        px(16.)
    );

    assert_eq!(wh(window, "rail", cx).0, px(40.));
    assert_eq!(wh(window, ("rail", 0usize), cx), (px(28.), px(28.)));
    let (first, second) = (
        bounds(window, ("rail", 0usize), cx),
        bounds(window, ("rail", 1usize), cx),
    );
    assert_eq!(second.top() - first.bottom(), px(8.));

    assert_eq!(wh(window, "sidebar", cx).0, px(200.));
    let (buttons, dpi) = (
        bounds(window, "nav-Buttons", cx),
        bounds(window, "nav-DPI", cx),
    );
    assert_eq!(buttons.size.height, px(28.));
    // 28 high and 4 apart: the screens' 32 pitch.
    assert_eq!(dpi.top() - buttons.bottom(), px(4.));
}

#[gpui_kit::test]
fn clicks_reach_their_callbacks(cx: &mut TestAppContext) {
    let (window, log) = open(cx);
    click(window, "b", cx);
    click(window, "off", cx);
    click(window, "switch", cx);
    click(window, child("seg", "G-Shift"), cx);
    click(window, ("rail", 1usize), cx);
    click(window, "nav-DPI", cx);
    click(window, "undo", cx);
    assert_eq!(
        *log.borrow(),
        [
            "button",
            "switch true",
            "seg 1",
            "rail 1",
            "nav DPI",
            "undo"
        ],
        "and nothing from the disabled button"
    );
}

/// R4 relies on this: "Record" is disabled and its tooltip says why.
#[gpui_kit::test]
fn disabled_button_still_shows_its_tooltip(cx: &mut TestAppContext) {
    let (window, _) = open(cx);
    cx.update_window(window, |_, window, cx| window.hover("off", cx))
        .unwrap();
    cx.executor().advance_clock(Duration::from_secs(2));
    cx.run_until_parked();
    assert!(wh(window, "tooltip", cx).0 > px(0.));
}

#[gpui_kit::test]
fn device_dropdown_opens_picks_and_asks_to_close(cx: &mut TestAppContext) {
    let (window, log) = open(cx);
    click(window, "device-block", cx);
    assert_eq!(*log.borrow(), ["open true"]);
    assert_eq!(wh(window, "device-menu", cx).0, px(260.));
    assert_eq!(wh(window, ("device", 1usize), cx).1, px(44.));
    click(window, ("device", 1usize), cx);
    assert_eq!(*log.borrow(), ["open true", "device 1", "open false"]);
    assert!(
        !shown(window, "device-menu", cx),
        "uncontrolled, a pick closes it"
    );
}

/// The surface overlaps the block that opens it: a click there must stay in the menu.
#[gpui_kit::test]
fn device_menu_keeps_clicks_where_it_covers_the_block(cx: &mut TestAppContext) {
    let (window, log) = open(cx);
    click(window, "device-block", cx);
    let (block, menu) = (
        bounds(window, "device-block", cx),
        bounds(window, "device-menu", cx),
    );
    assert!(
        menu.top() + px(1.) < block.bottom(),
        "{menu:?} over {block:?}"
    );
    cx.update_window(window, |_, window, cx| {
        window.click_at("device-menu", point(px(100.), px(1.)), cx)
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(*log.borrow(), ["open true"]);
    assert!(shown(window, "device-menu", cx));
}

#[gpui_kit::test]
fn material_icons_swap_the_path(cx: &mut TestAppContext) {
    cx.update(|cx| {
        start(cx);
        set_material_icons(true, cx);
        for (lucide, material) in ICONS {
            assert_eq!(resolve_icon_path((*lucide).into(), cx).as_ref(), *material);
        }
        // What the screens name and the kit draws.
        let swapped = |path: &'static str| resolve_icon_path(path.into(), cx);
        assert_eq!(
            swapped("icons/gauge.svg").as_ref(),
            "icons/material/speed.svg"
        );
        assert_eq!(
            swapped("icons/chevron-down.svg").as_ref(),
            "icons/material/expand_more.svg"
        );
    });
}

#[gpui_kit::test]
fn lucide_keeps_the_path(cx: &mut TestAppContext) {
    cx.update(|cx| {
        start(cx);
        set_material_icons(true, cx);
        set_material_icons(false, cx);
        for (lucide, _) in ICONS {
            assert_eq!(resolve_icon_path((*lucide).into(), cx).as_ref(), *lucide);
        }
    });
}

// The page widgets.

/// One of each page widget a test measures.
struct Page {
    input: Entity<InputState>,
    text: Entity<InputState>,
    search: Entity<InputState>,
    log: Log,
}

impl Render for Page {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let ran = record(&self.log);
        let action: MenuAction = Rc::new(move |_, _| ran("delay".into()));
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_start()
            .gap_2()
            .child(
                probe("p-number")
                    .test_support()
                    .w(px(160.))
                    .child(NumberField::new(&self.input).unit("DPI")),
            )
            .child(
                probe("p-text")
                    .test_support()
                    .w(px(160.))
                    .child(TextInput::new(&self.text)),
            )
            .child(
                probe("p-search")
                    .test_support()
                    .w(px(160.))
                    .child(TextInput::new(&self.search).prefix_icon(IconName::Search)),
            )
            .child(Switch::new("sw-off", false))
            .child(Switch::new("sw-on", true))
            .child(
                probe("p-rows")
                    .test_support()
                    .w(px(200.))
                    .child(ListRow::new("picked").selected(true).child("Picked"))
                    .child(ListRow::new("other").child("Other")),
            )
            .child(Menu::button(
                "menu",
                "+ Add step",
                vec![("Delay".into(), action)],
            ))
    }
}

fn open_page(cx: &mut TestAppContext) -> (AnyWindowHandle, Log) {
    let log = Log::default();
    let handle = cx.update(|cx| {
        start(cx);
        super::init(cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds {
                origin: Default::default(),
                size: size(px(1280.), px(760.)),
            })),
            ..Default::default()
        };
        let log = log.clone();
        gpui_kit::open_window(options, cx, move |window, cx| {
            let input = cx.new(|cx| InputState::new(window, cx));
            let text = cx.new(|cx| InputState::new(window, cx));
            let search = cx.new(|cx| InputState::new(window, cx));
            cx.new(|_| Page {
                input,
                text,
                search,
                log,
            })
        })
    });
    let handle = cx
        .foreground_executor()
        .block_test(handle)
        .expect("open window")
        .0;
    cx.run_until_parked();
    (handle, log)
}

/// Opens a confirm dialog; the log gets what its task resolves to.
fn ask(window: AnyWindowHandle, cx: &mut TestAppContext) -> Log {
    ask_as(window, true, cx)
}

fn ask_as(window: AnyWindowHandle, destructive: bool, cx: &mut TestAppContext) -> Log {
    let log = Log::default();
    let answer = record(&log);
    cx.update_window(window, |_, window, cx| {
        let task = confirm(
            window,
            cx,
            ConfirmSpec {
                title: "Delete Games?".into(),
                body: "You can undo this.".into(),
                items: vec!["Shooter".into()],
                confirm_label: "Delete".into(),
                destructive,
                enter_needs_focus: false,
            },
        );
        cx.spawn(async move |_| answer(task.await.to_string()))
            .detach();
    })
    .unwrap();
    cx.run_until_parked();
    log
}

fn keys(window: AnyWindowHandle, keys: &[&str], cx: &mut TestAppContext) {
    for key in keys {
        cx.update_window(window, |_, window, cx| {
            window.key_down(key, false, cx);
            window.key_up(key, cx);
        })
        .unwrap();
        cx.run_until_parked();
    }
}

/// Lets a closing dialog or an entering notice finish.
fn settle(cx: &mut TestAppContext) {
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
}

#[gpui_kit::test]
fn number_field_is_28_high(cx: &mut TestAppContext) {
    let (window, _) = open_page(cx);
    assert_eq!(wh(window, "p-number", cx).1, px(28.));
}

/// The unit and the padding are outside the kit's text element.
#[gpui_kit::test]
fn a_number_field_types_wherever_it_is_clicked(cx: &mut TestAppContext) {
    let (window, _) = open_page(cx);
    // Left padding, top padding, the value, the unit, right padding.
    for (x, y) in [(3., 14.), (60., 2.), (40., 14.), (145., 14.), (157., 14.)] {
        let typed = cx
            .update_window(window, |_, window, cx| {
                window.blur(cx);
                window.render_frame(cx);
                window.click_at("p-number", point(px(x), px(y)), cx);
                window.render_frame(cx);
                window.input("7", cx);
                window.render_frame(cx);
                let value = window.within("p-number").elements();
                value.iter().find_map(|e| e.value().map(str::to_owned))
            })
            .unwrap();
        assert_eq!(typed.as_deref(), Some("7"), "clicked at {x},{y}");
        cx.update_window(window, |_, window, cx| {
            window.press("ctrl-a", cx);
            window.press("backspace", cx);
        })
        .unwrap();
        cx.run_until_parked();
    }
}

/// The padding and the search icon are outside the kit's text element.
#[gpui_kit::test]
fn a_text_field_types_wherever_it_is_clicked(cx: &mut TestAppContext) {
    let (window, _) = open_page(cx);
    for field in ["p-text", "p-search"] {
        // Left padding (the search icon), top padding, the text, right padding.
        for (x, y) in [(3., 14.), (16., 14.), (60., 2.), (60., 14.), (157., 14.)] {
            let typed = cx
                .update_window(window, |_, window, cx| {
                    window.blur(cx);
                    window.render_frame(cx);
                    window.click_at(field, point(px(x), px(y)), cx);
                    window.render_frame(cx);
                    window.input("7", cx);
                    window.render_frame(cx);
                    let value = window.within(field).elements();
                    value.iter().find_map(|e| e.value().map(str::to_owned))
                })
                .unwrap();
            assert_eq!(typed.as_deref(), Some("7"), "{field} clicked at {x},{y}");
            cx.update_window(window, |_, window, cx| {
                window.press("ctrl-a", cx);
                window.press("backspace", cx);
            })
            .unwrap();
            cx.run_until_parked();
        }
    }
}

/// Screen 16: an off knob is light, so it can be seen on the dark track.
#[gpui_kit::test]
fn a_switch_has_a_light_knob_off_and_a_dark_one_on(cx: &mut TestAppContext) {
    let (window, _) = open_page(cx);
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        let scale = window.scale_factor();
        let (light, dark) = (cx.palette().text, cx.palette().background);
        for (id, knob) in [("sw-off", light), ("sw-on", dark)] {
            let switch = window.find(id).bounds().scale(scale);
            let size = px(12.).scale(scale);
            let knobs: Vec<Background> = window
                .painted_quads()
                .into_iter()
                .filter(|quad| {
                    quad.bounds.size.width == size
                        && quad.bounds.size.height == size
                        && switch.contains(&quad.bounds.center())
                })
                .map(|quad| quad.background)
                .collect();
            // The list holds every frame's quads; the last is what shows.
            assert_eq!(knobs.last(), Some(&Background::from(knob)), "{id}");
        }
    })
    .unwrap();
}

#[gpui_kit::test]
fn list_row_selected_has_left_edge(cx: &mut TestAppContext) {
    let (window, _) = open_page(cx);
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        let scale = window.scale_factor();
        let accent: Background = cx.palette().accent.into();
        let edges: Vec<_> = window
            .painted_quads()
            .into_iter()
            .filter(|quad| {
                quad.background == accent && quad.bounds.size.width == px(2.).scale(scale)
            })
            .collect();
        let row = window.find("picked").bounds().scale(scale);
        assert_eq!(edges.len(), 1, "only the selected row has one");
        assert_eq!(edges[0].bounds.origin, row.origin);
        assert_eq!(edges[0].bounds.size.height, row.size.height);
    })
    .unwrap();
}

#[gpui_kit::test]
fn menu_item_runs_its_action(cx: &mut TestAppContext) {
    let (window, log) = open_page(cx);
    click(window, "menu", cx);
    click(window, "menu-item-Delay", cx);
    assert_eq!(*log.borrow(), ["delay"]);
}

#[gpui_kit::test]
fn confirm_resolves_false_on_escape(cx: &mut TestAppContext) {
    let (window, _) = open_page(cx);
    let answers = ask(window, cx);
    assert!(shown(window, "dialog-confirm", cx));
    keys(window, &["escape"], cx);
    assert_eq!(*answers.borrow(), ["false"]);
    settle(cx);
    assert!(!shown(window, "dialog-confirm", cx));
}

/// A held Enter or a double click confirms once, and closes nothing but its own dialog.
#[gpui_kit::test]
fn confirm_resolves_true_on_confirm_once(cx: &mut TestAppContext) {
    let (window, _) = open_page(cx);
    cx.update_window(window, |_, window, cx| {
        // Nothing waits for its answer.
        drop(open_dialog(
            window,
            cx,
            DialogSpec {
                title: "Beneath".into(),
                body: Rc::new(|_, _| {
                    probe("beneath")
                        .test_support()
                        .child("x")
                        .into_any_element()
                }),
                left: None,
                confirm: None,
                live: None,
                on_confirm: None,
                handle: DialogHandle::default(),
                enter_needs_focus: false,
                width: px(460.),
            },
        ));
    })
    .unwrap();
    cx.run_until_parked();
    let answers = ask_as(window, false, cx);
    // Twice before the next frame, so the kit has not yet seen the dialog close.
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        let enter = Keystroke::parse("enter").unwrap();
        window.dispatch_keystroke(enter.clone(), cx);
        window.dispatch_keystroke(enter, cx);
    })
    .unwrap();
    cx.run_until_parked();
    settle(cx);
    assert_eq!(*answers.borrow(), ["true"]);
    assert!(shown(window, "beneath", cx), "the dialog beneath stays");
    assert!(!shown(window, "dialog-confirm", cx));

    // The same with the button: two whole clicks on the frame that was on screen for the first.
    let answers = ask(window, cx);
    settle(cx);
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        let position = window.find("dialog-confirm").bounds().center();
        window.pointer_move(position, None, cx);
        for _ in 0..2 {
            let down = MouseDownEvent {
                position,
                click_count: 1,
                ..Default::default()
            };
            window.dispatch_event(down.to_platform_input(), cx);
            let up = MouseUpEvent {
                position,
                click_count: 1,
                ..Default::default()
            };
            window.dispatch_event(up.to_platform_input(), cx);
        }
    })
    .unwrap();
    cx.run_until_parked();
    settle(cx);
    assert_eq!(*answers.borrow(), ["true"]);
    assert!(shown(window, "beneath", cx));
}

/// The dialog binds Enter to confirm; a focused Cancel must still mean cancel.
#[gpui_kit::test]
fn enter_on_focused_cancel_does_not_confirm(cx: &mut TestAppContext) {
    let (window, _) = open_page(cx);
    let answers = ask(window, cx);
    keys(window, &["tab", "enter"], cx);
    assert_eq!(*answers.borrow(), ["false"]);
}

#[gpui_kit::test]
fn enter_does_not_confirm_a_destructive_dialog_just_opened(cx: &mut TestAppContext) {
    let (window, _) = open_page(cx);
    let answers = ask(window, cx);
    keys(window, &["enter"], cx);
    settle(cx);
    assert!(answers.borrow().is_empty(), "{:?}", answers.borrow());
    assert!(shown(window, "dialog-confirm", cx));
}

/// What Save to mouse needs: a primary button, and still no Enter from the body.
#[gpui_kit::test]
fn enter_in_the_body_does_not_confirm_when_the_spec_says_so(cx: &mut TestAppContext) {
    let (window, _) = open_page(cx);
    let answers = Log::default();
    let answer = record(&answers);
    cx.update_window(window, |_, window, cx| {
        let input = cx.new(|cx| InputState::new(window, cx));
        let task = open_dialog(
            window,
            cx,
            DialogSpec {
                title: "Save to mouse?".into(),
                body: Rc::new(move |_, _| {
                    probe("typed")
                        .test_support()
                        .w(px(200.))
                        .child(TextInput::new(&input))
                        .into_any_element()
                }),
                left: None,
                confirm: Some(("Save".into(), ButtonKind::Primary)),
                live: None,
                on_confirm: None,
                handle: DialogHandle::default(),
                enter_needs_focus: true,
                width: px(460.),
            },
        );
        cx.spawn(async move |_| answer(task.await.to_string()))
            .detach();
    })
    .unwrap();
    cx.run_until_parked();
    settle(cx);
    click(window, "typed", cx);
    keys(window, &["enter"], cx);
    settle(cx);
    assert!(answers.borrow().is_empty(), "{:?}", answers.borrow());
    assert!(shown(window, "dialog-confirm", cx));
}

#[gpui_kit::test]
fn enter_on_the_focused_confirm_button_confirms_once(cx: &mut TestAppContext) {
    let (window, _) = open_page(cx);
    let answers = ask(window, cx);
    keys(window, &["tab", "tab", "enter", "enter"], cx);
    settle(cx);
    assert_eq!(*answers.borrow(), ["true"]);
    assert!(!shown(window, "dialog-confirm", cx));
}

/// A dialog whose confirm follows `ready` and, when it is pressed, does what `on_confirm` says.
fn open_live(
    window: AnyWindowHandle,
    ready: Rc<Cell<bool>>,
    on_confirm: Option<DialogConfirm>,
    cx: &mut TestAppContext,
) -> (DialogHandle, Log) {
    // As Save to mouse: Enter only on the button, once the confirm is more than a close.
    let enter_needs_focus = on_confirm.is_some();
    let handle = DialogHandle::default();
    let answers = Log::default();
    let answer = record(&answers);
    let spec = DialogSpec {
        title: "Live".into(),
        body: Rc::new(|_, _| div().into_any_element()),
        left: Some(Rc::new(|_, _| {
            probe("left-note")
                .test_support()
                .child("note")
                .into_any_element()
        })),
        confirm: Some(("Go".into(), ButtonKind::Primary)),
        live: Some(Rc::new(move |_| DialogNow {
            title: "Live".into(),
            confirm: Some("Go".into()),
            enabled: ready.get(),
            alone: !ready.get(),
        })),
        on_confirm,
        handle: handle.clone(),
        enter_needs_focus,
        width: px(460.),
    };
    cx.update_window(window, |_, window, cx| {
        let task = open_dialog(window, cx, spec);
        cx.spawn(async move |_| answer(task.await.to_string()))
            .detach();
    })
    .unwrap();
    cx.run_until_parked();
    settle(cx);
    (handle, answers)
}

/// Closing a dialog with another opened on top of it closes both, the top one answering `false`,
/// and leaves no dialog up.
#[gpui_kit::test]
fn closing_a_dialog_closes_the_ones_opened_on_it(cx: &mut TestAppContext) {
    let (window, _) = open_page(cx);
    let ready = Rc::new(Cell::new(true));
    let (under, under_answers) = open_live(window, ready.clone(), None, cx);
    let (over, over_answers) = open_live(window, ready, None, cx);
    cx.update_window(window, |_, window, cx| under.close(window, cx))
        .unwrap();
    settle(cx);
    assert!(!under.is_open() && !over.is_open());
    assert_eq!(*under_answers.borrow(), ["false"]);
    assert_eq!(*over_answers.borrow(), ["false"]);
    let up = cx.update_window(window, |_, window, cx| dialog_is_open(window, cx));
    assert!(!up.unwrap());
}

/// What shows follows `live`, and a disabled confirm takes neither Enter nor a click.
#[gpui_kit::test]
fn a_live_dialog_waits_until_it_is_enabled(cx: &mut TestAppContext) {
    let (window, _) = open_page(cx);
    let ready = Rc::new(Cell::new(false));
    let (handle, answers) = open_live(window, ready.clone(), None, cx);
    assert!(shown(window, "left-note", cx));
    assert!(!shown(window, "dialog-cancel", cx), "it stands alone");
    keys(window, &["enter"], cx);
    click(window, "dialog-confirm", cx);
    assert!(answers.borrow().is_empty() && handle.is_open());

    ready.set(true);
    assert!(shown(window, "dialog-cancel", cx));
    keys(window, &["enter"], cx);
    settle(cx);
    assert_eq!(*answers.borrow(), ["true"]);
    assert!(!handle.is_open());
}

/// A confirm that keeps the dialog leaves the button, so a held Enter presses it once.
#[gpui_kit::test]
fn a_kept_dialog_takes_one_press_of_a_held_enter(cx: &mut TestAppContext) {
    let (window, _) = open_page(cx);
    let pressed = Rc::new(Cell::new(0));
    let count = pressed.clone();
    let on_confirm: DialogConfirm = Rc::new(move |_, _| {
        count.set(count.get() + 1);
        false
    });
    let ready = Rc::new(Cell::new(true));
    let (handle, answers) = open_live(window, ready, Some(on_confirm), cx);
    keys(window, &["tab", "tab", "enter"], cx);
    for _ in 0..3 {
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.key_down("enter", true, cx);
        })
        .unwrap();
        cx.run_until_parked();
    }
    assert_eq!(pressed.get(), 1);
    assert!(handle.is_open() && answers.borrow().is_empty());
    assert!(shown(window, "dialog-confirm", cx));
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert_ne!(window.find("dialog-confirm").focused(), Some(true));
    })
    .unwrap();
    keys(window, &["escape"], cx);
    assert_eq!(*answers.borrow(), ["false"]);
}

/// A late close of a dialog that is gone must not take the one opened since.
#[gpui_kit::test]
fn a_closed_handle_closes_nothing_else(cx: &mut TestAppContext) {
    let (window, _) = open_page(cx);
    let (first, _) = open_live(window, Rc::new(Cell::new(true)), None, cx);
    keys(window, &["escape"], cx);
    settle(cx);
    let (second, answers) = open_live(window, Rc::new(Cell::new(true)), None, cx);
    cx.update_window(window, |_, window, cx| first.close(window, cx))
        .unwrap();
    cx.run_until_parked();
    settle(cx);
    assert!(second.is_open() && shown(window, "dialog-confirm", cx));

    cx.update_window(window, |_, window, cx| close_dialogs(window, cx))
        .unwrap();
    cx.run_until_parked();
    settle(cx);
    assert_eq!(*answers.borrow(), ["false"]);
    assert!(!second.is_open() && !shown(window, "dialog-confirm", cx));
}

#[gpui_kit::test]
fn dialog_card_is_as_wide_as_asked(cx: &mut TestAppContext) {
    let (window, _) = open_page(cx);
    ask(window, cx);
    settle(cx);
    assert_eq!(wh(window, "dialog-card", cx).0, px(460.));
}

#[gpui_kit::test]
fn notice_is_380_wide_bottom_right_with_its_close_always_drawn(cx: &mut TestAppContext) {
    let (window, _) = open_page(cx);
    cx.update_window(window, |_, window, cx| {
        notice(
            window,
            cx,
            NoticeKind::Info,
            IconName::ArrowLeftRight,
            "Switched to Shooter",
            Some("ExampleShooter.exe in focus".into()),
        );
    })
    .unwrap();
    cx.run_until_parked();
    settle(cx);
    let card = bounds(window, "notice", cx);
    // The kit draws a 1 border around our content.
    assert_eq!(card.size.width, px(378.));
    assert_eq!(card.right(), px(1280. - 16. - 1.));
    assert_eq!(card.bottom(), px(760. - 16. - 1.));
    // Ours is what shows at rest; the kit's own button covers it on hover.
    let ours = bounds(window, "notice-close", cx);
    cx.update_window(window, |_, window, cx| window.hover("notice", cx))
        .unwrap();
    cx.run_until_parked();
    let kits = bounds(window, "close", cx);
    assert_eq!(ours.center(), kits.center());
}

/// A folder with one child, and every selection the page would learn of.
struct Tree {
    state: Entity<TreeState>,
    _selection: Subscription,
}

impl Render for Tree {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().w(px(300.)).h(px(200.)).child(ProfileTree::new(
            &self.state,
            |_, _, _| ProfileRow::default(),
            std::rc::Rc::new(|_, _, _, _| {}),
        ))
    }
}

/// Clicking a profile to see it must not fold its children away.
#[gpui_kit::test]
fn tree_label_selects_and_only_the_chevron_toggles(cx: &mut TestAppContext) {
    let picked = Log::default();
    let (opened, state) = cx.update(|cx| {
        start(cx);
        let pick = record(&picked);
        let games = TreeItem::new("games", "Games")
            .expanded(true)
            .child(TreeItem::new("shooter", "Shooter"));
        let state = cx.new(|cx| TreeState::new(cx).items(vec![games]));
        let tree = state.clone();
        let opened = gpui_kit::open_window(Default::default(), cx, move |_, cx| {
            cx.new(|cx| Tree {
                _selection: cx.observe(&tree, move |_, tree, cx| {
                    if let Some(item) = tree.read(cx).selected_item() {
                        pick(item.id.to_string());
                    }
                }),
                state: tree,
            })
        });
        (opened, state)
    });
    let window = cx
        .foreground_executor()
        .block_test(opened)
        .expect("open window")
        .0;
    cx.run_until_parked();
    let selected = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            state
                .read(cx)
                .selected_item()
                .map(|item| item.id.to_string())
        })
    };

    // The label, then the "0 set" at the other end of the row.
    for spot in ["profile-games", "count-games"] {
        click(window, spot, cx);
        assert_eq!(selected(cx).as_deref(), Some("games"), "{spot}");
        assert!(
            shown(window, "profile-shooter", cx),
            "{spot} folded the folder"
        );
    }
    click(window, "profile-shooter", cx);
    assert_eq!(picked.borrow().last().unwrap(), "shooter");

    click(window, "chevron-games", cx);
    assert!(!shown(window, "profile-shooter", cx));
    click(window, "chevron-games", cx);
    assert!(shown(window, "profile-shooter", cx));
}

/// A list's diff, rows given as (setting, profile, mouse).
fn diff(rows: &[(&str, &str, &str)]) -> tavo_core::OnboardDiff {
    tavo_core::OnboardDiff {
        rows: rows
            .iter()
            .map(|(setting, profile, mouse)| tavo_core::DiffRow {
                setting: setting.to_string(),
                profile: profile.to_string(),
                mouse: mouse.to_string(),
            })
            .collect(),
        ..Default::default()
    }
}

struct DiffProbe(tavo_core::OnboardDiff);

impl Render for DiffProbe {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let now = std::time::SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000);
        div().w(px(700.)).child(OnboardDiffList::new(&self.0, now))
    }
}

/// Which of the list's elements show for `diff`: (rows, matches, unread, cannot, note).
fn drawn(
    diff: tavo_core::OnboardDiff,
    cx: &mut TestAppContext,
) -> (usize, bool, bool, bool, bool) {
    let window = cx.update(|cx| {
        start(cx);
        gpui_kit::open_window(Default::default(), cx, move |_, cx| {
            cx.new(|_| DiffProbe(diff))
        })
    });
    let window = cx
        .foreground_executor()
        .block_test(window)
        .expect("open window")
        .0;
    cx.run_until_parked();
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        let rows = (0..8usize)
            .filter(|&i| window.try_find(("diff-row", i)).is_some())
            .count();
        let has = |id: &'static str| window.try_find(id).is_some();
        (
            rows,
            has("diff-matches"),
            has("diff-unread"),
            has("diff-cannot"),
            has("diff-note"),
        )
    })
    .unwrap()
}

#[gpui_kit::test]
fn a_diff_lists_each_row_and_the_not_stored_note(cx: &mut TestAppContext) {
    let two = diff(&[
        ("Report rate", "1000 Hz", "500 Hz"),
        ("G6 button", "Ctrl+V", "unset"),
    ]);
    assert_eq!(drawn(two, cx), (2, false, false, false, true));
}

#[gpui_kit::test]
fn an_empty_diff_matches_the_mouse(cx: &mut TestAppContext) {
    assert_eq!(drawn(diff(&[]), cx), (0, true, false, false, true));
}

/// A slot that differs in bytes nothing reads must not read as "matches".
#[gpui_kit::test]
fn unread_bytes_are_not_a_match(cx: &mut TestAppContext) {
    let mut d = diff(&[]);
    d.unread_bytes_differ = true;
    assert_eq!(drawn(d, cx), (0, false, true, false, true));
}

/// Nothing could be compared: the reason, and no rows, and above all no "matches".
#[gpui_kit::test]
fn cannot_compare_says_why_and_shows_no_rows(cx: &mut TestAppContext) {
    let mut d = diff(&[("Report rate", "1000 Hz", "500 Hz")]);
    d.cannot_compare = Some("macro sector 6 failed its checksum".into());
    assert_eq!(drawn(d, cx), (0, false, false, true, true));
    let mut empty = diff(&[]);
    empty.cannot_compare = Some("the mouse's profile sector couldn't be read".into());
    assert_eq!(drawn(empty, cx), (0, false, false, true, true));
}

#[test]
fn the_list_says_in_words() {
    use super::onboard_diff::{NOT_STORED, matching_line, notes, read_line, summary};
    use std::time::SystemTime;
    let now = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000);
    let mut d = diff(&[("Report rate", "1000 Hz", "500 Hz")]);
    d.matching = 23;
    assert_eq!(summary(&d), "1 setting differs");
    assert_eq!(matching_line(&d).as_deref(), Some("23 more settings match"));
    d.matching = 1;
    assert_eq!(matching_line(&d).as_deref(), Some("1 more setting matches"));
    d.matching = 0;
    assert_eq!(matching_line(&d), None);
    d.rows.push(d.rows[0].clone());
    assert_eq!(summary(&d), "2 settings differ");

    let mut d = diff(&[]);
    d.matching = 24;
    assert_eq!(summary(&d), "Matches the mouse");
    assert_eq!(matching_line(&d), None, "the summary says it already");
    d.unread_bytes_differ = true;
    assert_eq!(summary(&d), "Differs in bytes tavo doesn't read");
    d.cannot_compare = Some("a sector couldn't be read".into());
    assert_eq!(summary(&d), "Can't compare: a sector couldn't be read");

    assert_eq!(read_line(&d, now), None);
    d.read_at = Some(1_000_000 - 3 * 60);
    assert_eq!(read_line(&d, now).as_deref(), Some("read 3 min ago"));

    assert_eq!(NOT_STORED, "Lighting isn't stored on the mouse");
    d.not_stored = vec!["G5: it switches slots".into()];
    assert_eq!(notes(&d), ["G5: it switches slots", NOT_STORED]);
}

#[test]
fn every_mapped_icon_has_both_files() {
    assert!(!ICONS.is_empty());
    for (lucide, material) in ICONS {
        for path in [lucide, material] {
            assert!(AppAssets.load(path).unwrap().is_some(), "{path}");
        }
    }
}
