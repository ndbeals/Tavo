//! The title bar's actions: undo and redo.

use gpui_kit::*;

use super::Shell;
use crate::widgets::{Button, IconName, TitleBar};

impl Shell {
    pub(super) fn title_bar(&self, cx: &mut Context<Self>) -> TitleBar {
        let history = self.session.read(cx).state().history;
        TitleBar::new()
            .actions(
                Button::icon_only("undo", IconName::Undo2)
                    .compact()
                    .disabled(!history.can_undo)
                    .tooltip("Undo (Ctrl+Z)")
                    .on_click(cx.listener(|this, _, window, cx| this.undo(window, cx))),
            )
            .actions(
                Button::icon_only("redo", IconName::Redo2)
                    .compact()
                    .disabled(!history.can_redo)
                    .tooltip("Redo (Ctrl+Y)")
                    .on_click(cx.listener(|this, _, window, cx| this.redo(window, cx))),
            )
    }
}
