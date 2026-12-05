//! The sidebar: the device block, the profile picker with its pin, the page list and the gear.

use std::time::SystemTime;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::{Shell, Switcher, switcher};
use crate::model::{ProfileId, View};
use crate::protocol::{Presence, Profiles};
use crate::theme::ActivePalette as _;
use crate::widgets::{Button, DeviceBlock, DeviceDropdown, IconName, NavItem, Select, Sidebar};

/// The line under the picker.
fn profile_line(profiles: &Profiles, pinned: bool) -> String {
    let find = |id: &ProfileId| profiles.list.iter().find(|p| p.id == *id);
    let line = if profiles.active.id == ProfileId::default_id() {
        "base profile".to_string()
    } else {
        let parent = find(&profiles.active.id).and_then(|p| p.parent.clone());
        let parent = parent.unwrap_or_else(ProfileId::default_id);
        let name = find(&parent).map_or_else(|| parent.to_string(), |p| p.name.clone());
        format!("inherits from {name}")
    };
    match pinned {
        true => format!("Pinned · {line}"),
        false => line,
    }
}

impl Shell {
    fn device_block(&self, switcher: Switcher, cx: &mut Context<Self>) -> AnyElement {
        let warn_at = self.warn_at(cx);
        let now = SystemTime::now();
        // Until the states of Task 18, no device reads as waiting.
        let Some(device) = self.session.read(cx).selected_device() else {
            return DeviceBlock::new("No device", None, "Waiting for tavo").into_any_element();
        };
        let battery = switcher::battery_line(device, warn_at).map(|line| {
            let reading = device.battery.as_ref().expect("a line has a reading");
            line.tooltip(switcher::battery_words(reading, now))
                .tooltip_open(self.tooltip_open)
        });
        let state = switcher::state_words(device.presence, now);
        let block = DeviceBlock::new(device.info.name.clone(), battery, state)
            .when(device.presence == Presence::Asleep, |block| {
                block.hint("Changes apply when it wakes")
            });
        if switcher == Switcher::Rail {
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

    fn profile_picker(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette().clone();
        let pinned = self.pinned(cx);
        let profiles = self.session.read(cx).state().profiles.as_ref();
        let known = profiles.is_some();
        let line = profiles.map(|profiles| profile_line(profiles, pinned));
        let pin = Button::icon_only("pin", IconName::Pin)
            .toggled(pinned)
            .disabled(!known)
            .tooltip(match pinned {
                true => "Pinned: tavo won't switch away. Click to unpin.",
                false => "Pin: stay on this profile",
            })
            .on_click(cx.listener(|this, _, window, cx| this.toggle_pin(window, cx)));
        div()
            .px(px(12.))
            .py(px(10.))
            .border_b_1()
            .border_color(p.border)
            .child(
                div()
                    .mb(px(6.))
                    .text_size(px(11.))
                    .line_height(px(18.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.muted_text)
                    .child("PROFILE"),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .child(
                        div()
                            .id("profile-picker")
                            .test_support()
                            .flex_1()
                            .min_w_0()
                            .child(
                                Select::new(&self.picker)
                                    .dot(known.then_some(p.green))
                                    .disabled(!known),
                            ),
                    )
                    .child(pin),
            )
            .child(
                div()
                    .mt(px(4.))
                    .truncate()
                    .text_size(px(12.))
                    .line_height(px(18.))
                    .text_color(p.muted_text)
                    .children(line),
            )
    }

    pub(super) fn sidebar(&self, switcher: Switcher, cx: &mut Context<Self>) -> Sidebar {
        let header = div()
            .child(self.device_block(switcher, cx))
            // The Profiles page has its own tree.
            .when(self.view != View::Profiles, |header| {
                header.child(self.profile_picker(cx))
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
                .active(view == current)
                .on_click(cx.listener(move |this, _, _, cx| this.show(view, cx)))
        });
        let gear = Button::icon_only("settings", IconName::Settings)
            .marked(self.view == View::Settings)
            .tooltip("Settings (Ctrl+,)")
            .on_click(cx.listener(|this, _, _, cx| this.show(View::Settings, cx)));
        Sidebar::new(header, items.into(), gear)
    }
}
