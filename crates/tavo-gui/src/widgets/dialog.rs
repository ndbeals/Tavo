//! Dialogs: the kit's dialog layer (overlay, centring, focus trap, Escape) around our own card.
//!
//! The card is ours, in the kit surface's footer slot with the surface itself transparent: the kit
//! sets its own faint shadow over any we give the surface, and clips what its other slots draw.

use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::component::WindowExt as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use tokio::sync::oneshot;

use super::popover::shadow;
use super::{Button, ButtonKind};
use crate::assets::MONO_FONT;
use crate::theme::ActivePalette as _;

/// The key context of a dialog's buttons.
const BUTTONS: &str = "DialogButtons";

/// The dialog binds Enter to confirm, ahead of a focused button's own Enter: unbind it there, or
/// Enter on a focused Cancel would confirm.
pub(super) fn bind_keys(cx: &mut App) {
    cx.bind_keys([KeyBinding::new("enter", NoAction, Some(BUTTONS))]);
}

/// Builds a dialog's body; it runs again on every redraw, so state lives in entities made before.
pub type DialogBody = Rc<dyn Fn(&mut Window, &mut App) -> AnyElement>;

/// What [`open_dialog`] shows. The `left` buttons don't close the dialog. Cancel is always there,
/// and with `confirm` its button (label and look) after it.
pub struct DialogSpec {
    pub title: SharedString,
    pub body: DialogBody,
    pub left: Vec<Button>,
    pub confirm: Option<(SharedString, ButtonKind)>,
    /// Enter confirms only while the confirm button itself has focus, for what shouldn't happen on a
    /// stray key: destroying something, writing flash.
    pub enter_needs_focus: bool,
    pub width: Pixels,
}

/// The answer goes out once; whoever sends it is the one that closes the dialog.
#[derive(Clone)]
struct Reply(Rc<RefCell<Option<oneshot::Sender<bool>>>>);

impl Reply {
    fn send(&self, confirmed: bool) -> bool {
        let Some(sender) = self.0.borrow_mut().take() else {
            return false;
        };
        // Nobody may be waiting.
        let _ = sender.send(confirmed);
        true
    }

    fn answer_and_close(&self, confirmed: bool, window: &mut Window, cx: &mut App) {
        if self.send(confirmed) {
            window.close_dialog(cx);
        }
    }
}

/// Opens a dialog: `background` with a `strong_border` hairline, radius 8, shadow 0 8 24, over the
/// theme's overlay. Padding 16 at the sides: the 15/600 title 14 from the top, the body 8 under it
/// with 16 below, and a footer under a hairline, padding 12, buttons 8 apart (ids `dialog-cancel`
/// and `dialog-confirm`). A body taller than the window scrolls.
///
/// Resolves `true` on the confirm button or Enter, once; `false` on Cancel, Escape, a click outside,
/// or the dialog being closed any other way. With no `confirm`, Enter does nothing; with
/// `enter_needs_focus`, only the focused confirm button takes it.
pub fn open_dialog(window: &mut Window, cx: &mut App, spec: DialogSpec) -> Task<bool> {
    show(window, cx, spec, (px(8.), px(16.)))
}

/// `body_space` is the room above and below the body.
fn show(
    window: &mut Window,
    cx: &mut App,
    spec: DialogSpec,
    body_space: (Pixels, Pixels),
) -> Task<bool> {
    let (sender, receiver) = oneshot::channel();
    let reply = Reply(Rc::new(RefCell::new(Some(sender))));
    window.open_dialog(cx, move |dialog, window, cx| {
        let card = card(&spec, &reply, body_space, window, cx);
        let (on_ok, on_cancel) = (reply.clone(), reply.clone());
        let enter_confirms = spec.confirm.is_some() && !spec.enter_needs_focus;
        dialog
            .width(spec.width)
            .centered()
            .close_button(false)
            .p_0()
            .gap_0()
            .min_h_0()
            .bg(transparent_black())
            .border_0()
            .rounded(px(8.))
            // `true` makes the kit close the dialog, so only the send that counted may say it.
            .on_ok(move |_, _, _| enter_confirms && on_ok.send(true))
            .on_cancel(move |_, _, _| on_cancel.send(false))
            .footer(card)
    });
    window.spawn(cx, async move |_| receiver.await.unwrap_or(false))
}

fn card(
    spec: &DialogSpec,
    reply: &Reply,
    (above, below): (Pixels, Pixels),
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    let body = (spec.body)(window, cx);
    // Room for the title, the footer and the margins.
    let body_limit = window.viewport_size().height - px(160.);
    let p = cx.palette();
    let cancel = reply.clone();
    let cancel = Button::new("dialog-cancel", "Cancel")
        .on_click(move |_, window, cx| cancel.answer_and_close(false, window, cx));
    let confirm = spec.confirm.clone().map(|(label, kind)| {
        let reply = reply.clone();
        Button::new("dialog-confirm", label)
            .kind(kind)
            .on_click(move |_, window, cx| reply.answer_and_close(true, window, cx))
    });
    let footer = div()
        .key_context(BUTTONS)
        .flex()
        .justify_between()
        .gap(px(8.))
        .px(px(16.))
        .py(px(12.))
        .border_t_1()
        .border_color(p.border)
        .child(div().flex().gap(px(8.)).children(spec.left.clone()))
        .child(div().flex().gap(px(8.)).child(cancel).children(confirm));
    div()
        .id("dialog-card")
        .test_support()
        .w_full()
        .flex()
        .flex_col()
        .bg(p.background)
        .text_color(p.text)
        .text_size(px(13.))
        .line_height(px(18.))
        .border_1()
        .border_color(p.strong_border)
        .rounded(px(8.))
        .shadow(shadow(cx))
        .child(
            div()
                .px(px(16.))
                .pt(px(14.))
                .text_size(px(15.))
                .line_height(px(20.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(spec.title.clone()),
        )
        .child(
            div()
                .id("dialog-body")
                .max_h(body_limit)
                .overflow_y_scroll()
                .px(px(16.))
                .pt(above)
                .pb(below)
                .child(body),
        )
        .child(footer)
}

/// What [`confirm`] asks. `items` are listed under the `body` in 12 mono rows of 28.
pub struct ConfirmSpec {
    pub title: SharedString,
    pub body: SharedString,
    pub items: Vec<SharedString>,
    pub confirm_label: SharedString,
    /// A solid `red` confirm button instead of the primary one, and Enter only on that button.
    pub destructive: bool,
    /// Enter only on the confirm button, whatever it looks like.
    pub enter_needs_focus: bool,
}

/// A 460 [`open_dialog`] that asks yes or no, the body in 13 `muted_text` right under the title.
/// Resolves `true` once when confirmed (button or Enter, see [`ConfirmSpec::enter_needs_focus`]),
/// `false` otherwise.
pub fn confirm(window: &mut Window, cx: &mut App, spec: ConfirmSpec) -> Task<bool> {
    let ConfirmSpec {
        title,
        body,
        items,
        confirm_label,
        destructive,
        enter_needs_focus,
    } = spec;
    let kind = if destructive {
        ButtonKind::Destructive
    } else {
        ButtonKind::Primary
    };
    let below = if items.is_empty() { px(8.) } else { px(16.) };
    let body: DialogBody = Rc::new(move |_, cx| {
        let p = cx.palette();
        let rows = items.iter().enumerate().map(|(ix, item)| {
            div()
                .id(("dialog-item", ix))
                .role(Role::ListItem)
                .aria_label(item.clone())
                .test_support()
                .h(px(28.))
                .px(px(8.))
                .flex()
                .items_center()
                .when(ix > 0, |row| row.border_t_1().border_color(p.border))
                .child(item.clone())
        });
        div()
            .child(div().text_color(p.muted_text).child(body.clone()))
            .when(!items.is_empty(), |column| {
                column.child(
                    div()
                        .mt(px(8.))
                        .border_1()
                        .border_color(p.border)
                        .rounded(px(6.))
                        .font_family(MONO_FONT)
                        .text_size(px(12.))
                        .children(rows),
                )
            })
            .into_any_element()
    });
    let spec = DialogSpec {
        title,
        body,
        left: Vec::new(),
        confirm: Some((confirm_label, kind)),
        enter_needs_focus: destructive || enter_needs_focus,
        width: px(460.),
    };
    show(window, cx, spec, (px(2.), below))
}
