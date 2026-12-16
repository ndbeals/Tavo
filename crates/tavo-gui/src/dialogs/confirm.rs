//! 26: the two yes-or-no dialogs that aren't about a profile. Both have the primary button 26
//! draws, but one replaces files and the other closes programs, so Enter needs that button.

use tavo_core::PRODUCT_NAME;
use gpui_kit::*;

use crate::widgets::{ConfirmSpec, confirm, dialog_is_open};

/// Asks before putting back the backup taken at `taken`.
pub fn restore(taken: &str, window: &mut Window, cx: &mut App) -> Task<bool> {
    let spec = ConfirmSpec {
        title: format!("Restore the backup from {taken}?").into(),
        body: "The current file is backed up first, and Undo puts it back.".into(),
        items: Vec::new(),
        confirm_label: "Restore".into(),
        destructive: false,
        enter_needs_focus: true,
    };
    ask(spec, window, cx)
}

/// Asks before closing G HUB.
pub fn quit_ghub(window: &mut Window, cx: &mut App) -> Task<bool> {
    let spec = ConfirmSpec {
        title: "Quit G HUB?".into(),
        body: format!("{PRODUCT_NAME} closes these, then takes over the mouse. You can start G HUB again later.")
            .into(),
        items: vec!["lghub_agent.exe".into(), "G HUB's tray app".into()],
        confirm_label: "Quit G HUB".into(),
        destructive: false,
        enter_needs_focus: true,
    };
    ask(spec, window, cx)
}

fn ask(spec: ConfirmSpec, window: &mut Window, cx: &mut App) -> Task<bool> {
    if dialog_is_open(window, cx) {
        return Task::ready(false);
    }
    confirm(window, cx, spec)
}
