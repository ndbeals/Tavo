//! The sidebar: the device block, the profile picker with its pin, the page list and the gear.

use std::time::SystemTime;
use tavo_core::PRODUCT_NAME;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::{Blocked, Shell, Switcher, switcher};
use crate::model::{View, inheritance};
use crate::pages::header::refuses_edits;
use crate::protocol::{Presence, Profiles};
use crate::theme::ActivePalette as _;
use crate::widgets::{
    Button, DeviceBlock, DeviceDropdown, IconName, NavItem, Select, Sidebar, Tone,
};

/// The line under the picker.
fn profile_line(profiles: &Profiles, pinned: bool) -> String {
    let line = inheritance(&profiles.list, &profiles.active.id);
    match pinned {
        true => format!("Pinned · {line}"),
        false => line,
    }
}

impl Shell {
    fn device_block(
        &self,
        switcher: Switcher,
        blocked: Option<&Blocked>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let warn_at = self.warn_at(cx);
        let now = SystemTime::now();
        let device = self.session.read(cx).selected_device();
        let name = device.map_or_else(|| PRODUCT_NAME.to_owned(), |d| d.info.name.clone());
        let block = match (blocked, device) {
            // Without a daemon the name is the last one heard, and nothing else is known.
            (Some(Blocked::Connecting), _) => {
                return DeviceBlock::new(name, None, "Connecting…").into_any_element();
            }
            (Some(blocked), _) if blocked.daemon_absent() => {
                return DeviceBlock::new(name, None, "Not connected")
                    .status(IconName::Unlink, Tone::Bad)
                    .into_any_element();
            }
            (Some(blocked), _) if blocked.by_ghub() => {
                DeviceBlock::new(name, None, "Blocked by G HUB").status(IconName::Ban, Tone::Warn)
            }
            (_, None) => DeviceBlock::new(name, None, "No device"),
            (_, Some(device)) => {
                let battery = switcher::battery_line(device, warn_at).map(|line| {
                    let reading = device.battery.as_ref().expect("a line has a reading");
                    line.tooltip(switcher::battery_words(reading, now))
                        .tooltip_open(self.tooltip_open)
                });
                let state = switcher::state_words(device.presence, now);
                DeviceBlock::new(name, battery, state)
                    .when(device.presence == Presence::Asleep, |block| {
                        block.hint("Changes apply when it wakes")
                    })
            }
        };
        let has_device = device.is_some();
        let open = cx.listener(|this, _: &ClickEvent, window, cx| this.open_problems(window, cx));
        let block = block
            .problems(self.problem_list(cx).len())
            .on_problems(open);
        if switcher == Switcher::Rail || !has_device {
            return block.into_any_element();
        }
        let shell = cx.weak_entity();
        DeviceDropdown::new(self.device_items(cx), block)
            .open(self.dropdown_open)
            .on_open_change(move |open, _, cx| {
                // The window is closing if the shell is gone.
                let _ = shell.update(cx, |shell, cx| {
                    shell.dropdown_open = *open;
                    cx.notify();
                });
            })
            .on_select(self.pick_device(cx))
            .into_any_element()
    }

    /// `off`: dimmed to 40% and out of reach, while the pages are blocked.
    fn profile_picker(&self, off: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette().clone();
        let pinned = self.pinned(cx);
        let profiles = self.session.read(cx).state().profiles.as_ref();
        let known = profiles.is_some();
        let line = profiles.map(|profiles| profile_line(profiles, pinned));
        let refused = refuses_edits(self.session.read(cx).state(), &["settings.toml"]);
        let pinned_tip = format!("Pinned: {PRODUCT_NAME} won't switch away. Click to unpin.");
        let pin = Button::icon_only("pin", IconName::Pin)
            .toggled(pinned)
            // The pin is a setting.
            .disabled(!known || off || refused)
            .tooltip(match pinned {
                true => &pinned_tip,
                false => "Pin: stay on this profile",
            })
            .on_click(cx.listener(|this, _, window, cx| this.toggle_pin(window, cx)));
        // Disabled controls draw themselves at half strength, so their row takes less to end at
        // 40% like the words around it.
        let dim = |words: Div| words.when(off, |words| words.opacity(0.4));
        div()
            .px(px(12.))
            .py(px(10.))
            .border_b_1()
            // The screens fade this line with the section.
            .border_color(p.border.opacity(if off { 0.4 } else { 1. }))
            .child(dim(div()
                .mb(px(6.))
                .text_size(px(11.))
                .line_height(px(18.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.muted_text)
                .child("PROFILE")))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .when(off, |row| row.opacity(0.8))
                    .child(
                        div()
                            .id("profile-picker")
                            .test_support()
                            .flex_1()
                            .min_w_0()
                            .child(
                                Select::new(&self.picker)
                                    // Empty, not the kit's "Please select", before the first
                                    // report.
                                    .placeholder("")
                                    .dot(known.then_some(p.green))
                                    .disabled(!known || off),
                            ),
                    )
                    .child(pin),
            )
            .child(dim(div()
                .mt(px(4.))
                .truncate()
                .text_size(px(12.))
                .line_height(px(18.))
                .text_color(p.muted_text)
                .children(line)))
    }

    pub(super) fn sidebar(&self, switcher: Switcher, cx: &mut Context<Self>) -> Sidebar {
        let blocked = self.blocked(cx);
        // A device with no pages still has its profile.
        let no_pages = matches!(blocked, Some(Blocked::NoPages(_)));
        let off = blocked.is_some() && !no_pages;
        let absent = blocked.as_ref().is_some_and(Blocked::daemon_absent);
        let header = div()
            .child(self.device_block(switcher, blocked.as_ref(), cx))
            // The Profiles page has its own tree.
            .when(self.view != View::Profiles || blocked.is_some(), |header| {
                header.child(self.profile_picker(off, cx))
            });
        // The button tester is reached from Buttons.
        let current = match self.view {
            View::Tester => View::Buttons,
            view => view,
        };
        let items = [
            (View::Buttons, IconName::Mouse, "Buttons"),
            (View::Dpi, IconName::Gauge, "DPI & Report rate"),
            (View::Lighting, IconName::Sun, "Lighting"),
            (View::Macros, IconName::Keyboard, "Macros"),
            (View::Profiles, IconName::Layers, "Profiles"),
        ]
        .map(|(view, icon, label)| {
            NavItem::new(icon, label)
                .active(view == current && !off)
                .on_click(cx.listener(move |this, _, window, cx| this.show(view, window, cx)))
        });
        let gear = Button::icon_only("settings", IconName::Settings)
            .marked(self.view == View::Settings && !absent)
            .disabled(absent)
            .lights_on_hover()
            .tooltip("Settings (Ctrl+,)")
            .on_click(cx.listener(|this, _, window, cx| this.open_settings(window, cx)));
        match no_pages {
            true => Sidebar::new(header, Vec::new(), gear).note("No pages for this device"),
            false => Sidebar::new(header, items.into(), gear).dimmed(off),
        }
    }
}
