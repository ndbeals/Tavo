//! GPUI tests: the sizes the Components table fixes, the callbacks, and the icon swap.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::component::resolve_icon_path;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    AnyWindowHandle, App, AppContext as _, AssetSource as _, Bounds, Context, ElementId, Entity,
    InteractiveElement as _, IntoElement, ParentElement as _, Pixels, Render, SharedString,
    Styled as _, TestAppContext, TestSupportExt as _, Window, WindowBounds, WindowOptions, div,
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
        .expect("open window")
        .0
    });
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

#[test]
fn every_mapped_icon_has_both_files() {
    assert!(!ICONS.is_empty());
    for (lucide, material) in ICONS {
        for path in [lucide, material] {
            assert!(AppAssets.load(path).unwrap().is_some(), "{path}");
        }
    }
}
