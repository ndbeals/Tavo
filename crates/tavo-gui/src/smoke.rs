//! Temporary kit smoke page (\`--screen smoke\`, fake builds only): one sample for each check
//! of the Task 1 table, numbered as its rows. Colours come from the kit theme (dark). Delete
//! this page once the user has checked it and the notes are in \`widgets/mod.rs\`.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::list::ListItem;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::select::{Select, SelectState};
use gpui_kit::component::sidebar::{Sidebar, SidebarMenu, SidebarMenuItem};
use gpui_kit::component::slider::{Slider, SliderEvent, SliderState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tree::{TreeItem, TreeState, tree};
use gpui_kit::component::{
    ActiveTheme as _, Icon, IndexPath, Sizable as _, Theme, ThemeMode, TitleBar, WindowExt as _,
    set_icon_resolver,
};
use gpui_kit::*;

use crate::assets::{MONO_FONT, UI_FONT};

/// Lucide path -> Material file, for check 6.
const MATERIAL: &[(&str, &str)] = &[
    ("icons/settings.svg", "icons/material/settings.svg"),
    ("icons/chevron-down.svg", "icons/material/expand_more.svg"),
    ("icons/window-minimize.svg", "icons/material/remove.svg"),
    (
        "icons/window-maximize.svg",
        "icons/material/crop_square.svg",
    ),
    ("icons/window-restore.svg", "icons/material/filter_none.svg"),
    ("icons/window-close.svg", "icons/material/close.svg"),
    ("icons/mouse.svg", "icons/material/mouse.svg"),
];

/// The Lucide icons \`assets.rs\` picks with \`icon_assets!\`, for check 5.
const PICKED: &[(IconName, &str)] = &[
    (IconName::Activity, "activity"),
    (IconName::Gamepad2, "gamepad-2"),
    (IconName::Gauge, "gauge"),
    (IconName::Headphones, "headphones"),
    (IconName::Keyboard, "keyboard"),
    (IconName::Layers, "layers"),
    (IconName::Lightbulb, "lightbulb"),
    (IconName::Mouse, "mouse"),
    (IconName::MousePointerClick, "mouse-pointer-click"),
    (IconName::Pin, "pin"),
    (IconName::PinOff, "pin-off"),
    (IconName::Save, "save"),
    (IconName::Shield, "shield"),
    (IconName::Trash, "trash"),
];

const PAGES: &[(IconName, &str)] = &[
    (IconName::MousePointerClick, "Buttons"),
    (IconName::Gauge, "DPI"),
    (IconName::Lightbulb, "Lighting"),
    (IconName::Keyboard, "Macros"),
    (IconName::Layers, "Profiles"),
    (IconName::Activity, "Tester"),
];

/// Turns the Material swap on or off and redraws.
fn use_material(on: bool, cx: &mut App) {
    set_icon_resolver(cx, move |path, _| {
        on.then(|| MATERIAL.iter().find(|(lucide, _)| *lucide == path))
            .flatten()
            .map(|(_, material)| SharedString::from(*material))
    });
    cx.refresh_windows();
}

pub struct Smoke {
    title_clicks: usize,
    own_bar_clicks: usize,
    page: usize,
    material: bool,
    switch_on: bool,
    dialog_oks: usize,
    notes: usize,
    input: Entity<InputState>,
    select: Entity<SelectState<Vec<SharedString>>>,
    slider: Entity<SliderState>,
    tree: Entity<TreeState>,
    _slider_sub: Subscription,
}

impl Smoke {
    pub fn build(window: &mut Window, cx: &mut App) -> Entity<Self> {
        Theme::change(ThemeMode::Dark, None, cx);
        Theme::update(cx, |t| t.font_size = px(14.));
        use_material(true, cx);
        cx.new(|cx| {
            let input = cx.new(|cx| InputState::new(window, cx).placeholder("Profile name"));
            let select = cx.new(|cx| {
                let items: Vec<SharedString> =
                    vec!["125 Hz".into(), "500 Hz".into(), "1000 Hz".into()];
                SelectState::new(items, Some(IndexPath::new(2)), window, cx)
            });
            let slider = cx.new(|_| {
                SliderState::new()
                    .min(0.)
                    .max(100.)
                    .step(1.)
                    .default_value(40.)
            });
            let tree = cx.new(|cx| {
                TreeState::new(cx).items(vec![
                    TreeItem::new("default", "default")
                        .expanded(true)
                        .child(
                            TreeItem::new("games", "Games")
                                .expanded(true)
                                .child(TreeItem::new("shooter", "Shooter")),
                        )
                        .child(TreeItem::new("work", "Work")),
                ])
            });
            let slider_sub = cx.subscribe(&slider, |_, _, _: &SliderEvent, cx| cx.notify());
            // After open_window has built the kit root, which holds the notifications.
            cx.defer_in(window, |_, window, cx| {
                window.push_notification(
                    Notification::new()
                        .title("4. Notification")
                        .message("Should sit bottom-right; stays until closed.")
                        .placement(Anchor::BottomRight)
                        .autohide(false),
                    cx,
                );
            });
            Self {
                title_clicks: 0,
                own_bar_clicks: 0,
                page: 0,
                material: true,
                switch_on: false,
                dialog_oks: 0,
                notes: 0,
                input,
                select,
                slider,
                tree,
                _slider_sub: slider_sub,
            }
        })
    }

    /// Rows 1, 2 and 6: the kit title bar, flat, with a button inside \`occlude\`.
    fn kit_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        TitleBar::new().bg(cx.theme().title_bar).child(
            div()
                .flex()
                .items_center()
                .gap_3()
                .text_size(px(13.))
                .child("1/2/6. kit TitleBar: drag here; window controls on the right")
                .child(
                    div().occlude().child(
                        Button::new("title-button")
                            .small()
                            .label(format!("clicked {}", self.title_clicks))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.title_clicks += 1;
                                cx.notify();
                            })),
                    ),
                ),
        )
    }

    /// Row 9 and the fallback for 1 and 2: a plain row with our own 26x24 controls.
    fn own_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let control = |id: &'static str, icon: IconName, area: WindowControlArea, cx: &App| {
            div()
                .id(id)
                .test_support()
                .w(px(26.))
                .h(px(24.))
                .rounded(px(4.))
                .flex()
                .items_center()
                .justify_center()
                .hover(|s| s.bg(cx.theme().secondary_hover))
                .window_control_area(area)
                .child(Icon::new(icon).size(px(16.)))
        };
        div()
            .id("own-bar")
            .test_support()
            .h(px(34.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .bg(cx.theme().title_bar)
            .border_b_1()
            .border_color(cx.theme().title_bar_border)
            .child(
                div()
                    .id("own-drag")
                    .h_full()
                    .flex_1()
                    .flex()
                    .items_center()
                    .gap_3()
                    .px_3()
                    .text_size(px(13.))
                    .window_control_area(WindowControlArea::Drag)
                    .child("9. own row: drag here; controls 26x24 r4 on the right")
                    .child(
                        div().occlude().child(
                            Button::new("own-bar-button")
                                .small()
                                .label(format!("clicked {}", self.own_bar_clicks))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.own_bar_clicks += 1;
                                    cx.notify();
                                })),
                        ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .gap_1()
                    .pr_1()
                    .child(control(
                        "own-min",
                        IconName::WindowMinimize,
                        WindowControlArea::Min,
                        cx,
                    ))
                    .child(control(
                        "own-max",
                        IconName::WindowMaximize,
                        WindowControlArea::Max,
                        cx,
                    ))
                    .child(control(
                        "own-close",
                        IconName::WindowClose,
                        WindowControlArea::Close,
                        cx,
                    )),
            )
    }

    /// Rows 7 and 8.
    fn sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let accent = cx.theme().primary;
        let items = PAGES.iter().enumerate().map(|(ix, (icon, label))| {
            let item = SidebarMenuItem::new(*label)
                .icon(Icon::new(*icon))
                .active(ix == self.page)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.page = ix;
                    cx.notify();
                }));
            if ix == self.page {
                item.border_l_2().border_color(accent).rounded(px(4.))
            } else {
                item
            }
        });
        div().id("sidebar-probe").test_support().h_full().child(
            Sidebar::new("sidebar")
                .w(px(200.))
                .header(div().text_size(px(13.)).child("7/8. Sidebar w 200"))
                .child(SidebarMenu::new().children(items)),
        )
    }

    fn fonts_and_sizes(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let rem = cx.theme().font_size;
        section("3. Fonts at 13; Button, Input, Select heights")
            .child(
                div()
                    .text_size(px(13.))
                    .font_family(UI_FONT)
                    .child("Inter 13 regular: Save to mouse, Lighting lock"),
            )
            .child(
                div()
                    .text_size(px(13.))
                    .font_family(UI_FONT)
                    .font_weight(FontWeight::MEDIUM)
                    .child("Inter 13 medium (button text)"),
            )
            .child(
                div()
                    .text_size(px(15.))
                    .font_family(UI_FONT)
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Inter 15 semibold (page title)"),
            )
            .child(
                div()
                    .text_size(px(13.))
                    .font_family(MONO_FONT)
                    .child("JetBrains Mono 13: 1600 DPI  1000 Hz  50 ms  78%"),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .id("probe-button")
                            .test_support()
                            .child(Button::new("b28").label("Button")),
                    )
                    .child(
                        div()
                            .id("probe-input")
                            .test_support()
                            .w(px(160.))
                            .child(Input::new(&self.input)),
                    )
                    .child(
                        div()
                            .id("probe-select")
                            .test_support()
                            .w(px(140.))
                            .child(Select::new(&self.select)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .text_size(px(13.))
                    .child(format!("theme font.size {rem}:"))
                    .child(
                        Button::new("rem14")
                            .small()
                            .label("14")
                            .on_click(|_, _, cx| {
                                Theme::update(cx, |t| t.font_size = px(14.));
                            }),
                    )
                    .child(
                        Button::new("rem16")
                            .small()
                            .label("16")
                            .on_click(|_, _, cx| {
                                Theme::update(cx, |t| t.font_size = px(16.));
                            }),
                    ),
            )
    }

    fn controls(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let value = self.slider.read(cx).value().end();
        section("4. Slider, Switch, Tree, Dialog, Notification")
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .text_size(px(13.))
                    .child(div().w(px(200.)).child(Slider::new(&self.slider)))
                    .child(format!("slider {value:.0}")),
            )
            .child(
                Switch::new("switch")
                    .checked(self.switch_on)
                    .label(if self.switch_on {
                        "switch on"
                    } else {
                        "switch off"
                    })
                    .on_click(cx.listener(|this, on: &bool, _, cx| {
                        this.switch_on = *on;
                        cx.notify();
                    })),
            )
            .child(div().h(px(96.)).w(px(240.)).child(tree(
                &self.tree,
                |ix, entry, selected, _, _| {
                    ListItem::new(ix)
                        .selected(selected)
                        .pl(px(8. + 16. * entry.depth() as f32))
                        .child(entry.item().label.clone())
                },
            )))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .text_size(px(13.))
                    .child(
                        Button::new("open-dialog")
                            .label("Open dialog")
                            .on_click(cx.listener(|_, _, window, cx| {
                                let this = cx.entity().downgrade();
                                window.open_dialog(cx, move |dialog, _, _| {
                                    let this = this.clone();
                                    dialog
                                        .title("4. Dialog")
                                        .child("OK counts on the page; Cancel and Escape close it.")
                                        .footer(
                                            DialogFooter::new()
                                                .child(
                                                    Button::new("cancel").label("Cancel").on_click(
                                                        |_, window, cx| window.close_dialog(cx),
                                                    ),
                                                )
                                                .child(
                                                    Button::new("ok")
                                                        .primary()
                                                        .label("OK")
                                                        .on_click(move |_, window, cx| {
                                                            this.update(cx, |this, cx| {
                                                                this.dialog_oks += 1;
                                                                cx.notify();
                                                            })
                                                            .ok();
                                                            window.close_dialog(cx);
                                                        }),
                                                ),
                                        )
                                });
                            })),
                    )
                    .child(format!("dialog OK {}", self.dialog_oks))
                    .child(Button::new("notify").label("Notify").on_click(cx.listener(
                        |this, _, window, cx| {
                            this.notes += 1;
                            window.push_notification(
                                Notification::new()
                                    .message(format!("Notification {}", this.notes))
                                    .placement(Anchor::BottomRight),
                                cx,
                            );
                        },
                    ))),
            )
    }

    fn icons(&self, cx: &mut Context<Self>) -> impl IntoElement {
        section("5. Picked Lucide icons (icon_assets!)")
            .child(
                div().flex().flex_wrap().gap_3().text_size(px(12.)).children(PICKED.iter().map(
                    |(icon, name)| {
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(Icon::new(*icon).size(px(16.)))
                            .child(*name)
                    },
                )),
            )
            .child(
                section("6. Material swap: the gear, the Select chevron, the mouse, the kit window controls")
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .child(Button::new("gear").icon(IconName::Settings).label("Settings"))
                            .child(Icon::new(IconName::Mouse).size(px(16.)))
                            .child(
                                Switch::new("material")
                                    .checked(self.material)
                                    .label("Material icons")
                                    .on_click(cx.listener(|this, on: &bool, _, cx| {
                                        this.material = *on;
                                        use_material(*on, cx);
                                    })),
                            ),
                    ),
            )
    }
}

fn section(title: &'static str) -> Div {
    div().flex().flex_col().gap_2().child(
        div()
            .text_size(px(11.))
            .font_weight(FontWeight::SEMIBOLD)
            .child(title),
    )
}

impl Render for Smoke {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .font_family(UI_FONT)
            .child(self.kit_bar(cx))
            .child(self.own_bar(cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .child(self.sidebar(cx))
                    .child(
                        div()
                            .flex_1()
                            .p_4()
                            .flex()
                            .gap_6()
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_5()
                                    .child(self.fonts_and_sizes(cx))
                                    .child(self.icons(cx)),
                            )
                            .child(self.controls(cx)),
                    ),
            )
    }
}

/// What the page measures without hands: the kit's sizes at theme font.size 14 and 16, the
/// fonts after the dark theme loads, and the Material swap.
#[cfg(test)]
mod tests {
    use gpui_kit::component::{Theme, resolve_icon_path};
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        AnyWindowHandle, AppContext as _, AssetSource as _, Bounds, ElementId, Pixels,
        SharedString, TestAppContext, WindowBounds, WindowOptions, px, size,
    };

    use super::{MATERIAL, Smoke};
    use crate::assets::{AppAssets, MONO_FONT, UI_FONT, load_fonts};

    fn open(cx: &mut TestAppContext) -> AnyWindowHandle {
        let window = cx.update(|cx| {
            gpui_kit::init(cx);
            load_fonts(cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds {
                    origin: Default::default(),
                    size: size(px(1280.), px(760.)),
                })),
                ..Default::default()
            };
            gpui_kit::open_window(options, cx, Smoke::build).unwrap().0
        });
        cx.run_until_parked();
        window
    }

    fn bounds(window: AnyWindowHandle, id: &str, cx: &mut TestAppContext) -> (Pixels, Pixels) {
        let id = ElementId::Name(id.to_string().into());
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            let size = window.find(id).bounds().size;
            (size.width, size.height)
        })
        .unwrap()
    }

    fn heights(window: AnyWindowHandle, cx: &mut TestAppContext) -> [Pixels; 3] {
        ["probe-button", "probe-input", "probe-select"].map(|id| bounds(window, id, cx).1)
    }

    #[gpui_kit::test]
    fn kit_sizes(cx: &mut TestAppContext) {
        let window = open(cx);
        // Row 3: font.size 14 makes the kit's Medium controls 28 high.
        assert_eq!(heights(window, cx), [px(28.); 3]);
        cx.update(|cx| Theme::update(cx, |t| t.font_size = px(16.)));
        cx.run_until_parked();
        assert_eq!(heights(window, cx), [px(32.); 3]);
        cx.update(|cx| Theme::update(cx, |t| t.font_size = px(14.)));
        cx.run_until_parked();
        // Row 7: the sidebar keeps 200.
        assert_eq!(bounds(window, "sidebar-probe", cx).0, px(200.));
        // Row 3 / A5: the kit's sidebar row is h_7, so 24.5 at 14 (28 only at 16).
        assert_eq!(bounds(window, "0-0", cx).1, px(24.5));
        // Row 9: the kit's window controls are fixed at 34 wide; ours are 26x24.
        assert_eq!(bounds(window, "minimize", cx).0, px(34.));
        assert_eq!(bounds(window, "own-min", cx), (px(26.), px(24.)));
    }

    #[gpui_kit::test]
    fn dark_theme_keeps_our_fonts(cx: &mut TestAppContext) {
        open(cx);
        cx.update(|cx| {
            let theme = Theme::global(cx);
            assert_eq!(theme.font_family.as_ref(), UI_FONT);
            assert_eq!(theme.mono_font_family.as_ref(), MONO_FONT);
        });
    }

    #[gpui_kit::test]
    fn material_swap(cx: &mut TestAppContext) {
        open(cx);
        cx.update(|cx| {
            for (lucide, material) in MATERIAL {
                let drawn = resolve_icon_path(SharedString::from(*lucide), cx);
                assert_eq!(drawn.as_ref(), *material);
                assert!(AppAssets.load(material).unwrap().is_some(), "{material}");
            }
        });
    }
}
