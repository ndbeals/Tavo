//! The device rail, and the device list it shares with the dropdown.

use gpui_kit::*;

use super::{Shell, switcher};
use crate::protocol::DaemonSettings;
use crate::widgets::{Rail, RailItem};

impl Shell {
    /// The battery percentage that turns amber.
    pub(super) fn warn_at(&self, cx: &App) -> u8 {
        let profiles = self.session.read(cx).state().profiles.as_ref();
        profiles.map_or_else(
            || DaemonSettings::default().battery_warn_percent,
            |p| p.settings.daemon.battery_warn_percent,
        )
    }

    pub(super) fn device_items(&self, cx: &App) -> Vec<RailItem> {
        let warn_at = self.warn_at(cx);
        let session = self.session.read(cx);
        let selected = session.selected_device().map(|d| &d.info.id);
        (session.state().devices.iter())
            .map(|device| switcher::item(device, selected == Some(&device.info.id), warn_at))
            .collect()
    }

    /// A callback taking a row of [`Shell::device_items`].
    pub(super) fn pick_device(
        &self,
        cx: &mut Context<Self>,
    ) -> impl Fn(usize, &mut Window, &mut App) + 'static {
        let session = self.session.read(cx).state();
        let ids: Vec<_> = session.devices.iter().map(|d| d.info.id.clone()).collect();
        let shell = cx.weak_entity();
        move |ix, _, cx| {
            let Some(id) = ids.get(ix).cloned() else {
                return;
            };
            // The window is closing if the shell is gone.
            let _ = shell.update(cx, |shell, cx| shell.select_device(id, cx));
        }
    }

    pub(super) fn rail(&self, cx: &mut Context<Self>) -> Rail {
        Rail::new(self.device_items(cx)).on_select(self.pick_device(cx))
    }
}
