//! Dialogs: the kit's dialog layer (overlay, centring, focus trap, Escape) around our own card.
//!
//! The card is ours, in the kit surface's footer slot with the surface itself transparent: the kit
//! sets its own faint shadow over any we give the surface, and clips what its other slots draw.

use std::cell::RefCell;
use std::mem;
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

/// What may change while a dialog is open: asked on every redraw, and again at each confirm.
pub struct DialogNow {
    pub title: SharedString,
    /// The confirm button's label; `None` leaves Cancel alone. Give `enabled: false` with it.
    pub confirm: Option<SharedString>,
    pub enabled: bool,
    /// The confirm button stands alone, with no Cancel.
    pub alone: bool,
}

/// Asks what a dialog shows now.
pub type DialogLive = Rc<dyn Fn(&mut App) -> DialogNow>;

/// What a confirm does while the dialog is still there; `true` closes it.
pub type DialogConfirm = Rc<dyn Fn(&mut Window, &mut App) -> bool>;

/// What [`open_dialog`] shows. Cancel is always there (but see [`DialogNow::alone`]), and with
/// `confirm` its button (label and look) after it.
pub struct DialogSpec {
    pub title: SharedString,
    pub body: DialogBody,
    /// The footer's left side, built on every redraw. What it holds doesn't close the dialog.
    pub left: Option<DialogBody>,
    pub confirm: Option<(SharedString, ButtonKind)>,
    /// Replaces `title`, `confirm`'s label and the footer's shape while open.
    pub live: Option<DialogLive>,
    /// Runs on each confirm in place of closing. After one that keeps the dialog open, focus leaves
    /// the button, so a held Enter doesn't press it again.
    pub on_confirm: Option<DialogConfirm>,
    /// To close the dialog from outside, and to tell whether it is still open.
    pub handle: DialogHandle,
    /// Enter confirms only while the confirm button itself has focus, for what shouldn't happen on a
    /// stray key: destroying something, writing flash.
    pub enter_needs_focus: bool,
    pub width: Pixels,
}

/// One dialog, from outside: clone it before handing the spec to [`open_dialog`].
///
/// The answer goes out once; whoever sends it is the one that closes the dialog.
#[derive(Clone, Default)]
pub struct DialogHandle(Rc<RefCell<Option<oneshot::Sender<bool>>>>);

impl DialogHandle {
    /// Not yet answered, cancelled or closed.
    pub fn is_open(&self) -> bool {
        self.0.borrow().is_some()
    }

    /// Closes the dialog; nothing once it has closed, so a late call never closes another one.
    /// The kit can only close the newest dialog, so any opened on top of this one close first,
    /// each answering `false`: they were opened from it.
    pub fn close(&self, window: &mut Window, cx: &mut App) {
        let open = &mut cx.default_global::<Opened>().0;
        open.retain(DialogHandle::is_open);
        let Some(at) = open.iter().position(|h| Rc::ptr_eq(&h.0, &self.0)) else {
            return;
        };
        let closing = open.split_off(at);
        for dialog in closing.iter().rev() {
            dialog.answer_and_close(false, window, cx);
        }
    }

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

/// The dialogs [`close_dialogs`] still has to answer.
#[derive(Default)]
struct Opened(Vec<DialogHandle>);

impl Global for Opened {}

/// Closes every dialog, each answering `false`: what the dialogs belong to is going away.
pub fn close_dialogs(window: &mut Window, cx: &mut App) {
    for dialog in mem::take(&mut cx.default_global::<Opened>().0) {
        dialog.send(false);
    }
    window.close_all_dialogs(cx);
}

/// Whether a dialog is up.
pub fn dialog_is_open(window: &mut Window, cx: &mut App) -> bool {
    window.has_active_dialog(cx)
}

/// A confirm, by the button or Enter: whether the dialog is to close.
fn press(spec: &DialogSpec, window: &mut Window, cx: &mut App) -> bool {
    if !spec.handle.is_open() || spec.live.as_ref().is_some_and(|live| !live(cx).enabled) {
        return false;
    }
    match &spec.on_confirm {
        Some(on_confirm) => on_confirm(window, cx),
        None => true,
    }
}

/// Opens a dialog: `background` with a `strong_border` hairline, radius 8, shadow 0 8 24, over the
/// theme's overlay. Padding 16 at the sides: the 15/600 title 14 from the top, the body 8 under it
/// with 16 below, and a footer under a hairline, padding 12, buttons 8 apart (ids `dialog-cancel`
/// and `dialog-confirm`). A body taller than the window scrolls.
///
/// Resolves `true` on the confirm button or Enter, once; `false` on Cancel, Escape, a click outside,
/// [`close_dialogs`], or the dialog being closed any other way. With no `confirm`, Enter does nothing; with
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
    let spec = Rc::new(spec);
    *spec.handle.0.borrow_mut() = Some(sender);
    let open = &mut cx.default_global::<Opened>().0;
    open.retain(DialogHandle::is_open);
    open.push(spec.handle.clone());
    // Where focus goes from a confirm button that stays.
    let rest = cx.focus_handle();
    let held = rest.clone();
    window.open_dialog(cx, move |dialog, window, cx| {
        let card = card(&spec, &rest, body_space, window, cx);
        let (ok, on_cancel) = (spec.clone(), spec.handle.clone());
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
            .on_ok(move |_, window, cx| {
                enter_confirms && press(&ok, window, cx) && ok.handle.send(true)
            })
            .on_cancel(move |_, _, _| on_cancel.send(false))
            .footer(card)
    });
    // The kit moves focus to the first button once the dialog draws, unless something inside has
    // it: Enter right after opening must not land on a button. A caller may focus a field after.
    held.focus(window, cx);
    window.spawn(cx, async move |_| receiver.await.unwrap_or(false))
}

fn card(
    spec: &Rc<DialogSpec>,
    rest: &FocusHandle,
    (above, below): (Pixels, Pixels),
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    let body = (spec.body)(window, cx);
    let left = spec.left.as_ref().map(|left| left(window, cx));
    let now = spec.live.as_ref().map(|live| live(cx));
    let title = (now.as_ref()).map_or_else(|| spec.title.clone(), |now| now.title.clone());
    // Room for the title, the footer and the margins.
    let body_limit = window.viewport_size().height - px(160.);
    let p = cx.palette();
    let cancel = spec.handle.clone();
    let cancel = (!now.as_ref().is_some_and(|now| now.alone)).then(|| {
        Button::new("dialog-cancel", "Cancel")
            .on_click(move |_, window, cx| cancel.answer_and_close(false, window, cx))
    });
    let shown = spec.confirm.clone().and_then(|(label, kind)| match now {
        None => Some((label, kind, true)),
        Some(now) => Some((now.confirm?, kind, now.enabled)),
    });
    let confirm = shown.map(|(label, kind, enabled)| {
        let (spec, rest) = (spec.clone(), rest.clone());
        Button::new("dialog-confirm", label)
            .kind(kind)
            .wide()
            .disabled(!enabled)
            .on_click(move |_, window, cx| {
                if press(&spec, window, cx) {
                    spec.handle.answer_and_close(true, window, cx);
                } else if spec.on_confirm.is_some() {
                    window.focus(&rest, cx);
                }
            })
    });
    let footer = div()
        .key_context(BUTTONS)
        .flex()
        .items_center()
        .justify_between()
        .gap(px(8.))
        .px(px(16.))
        .py(px(12.))
        .border_t_1()
        .border_color(p.border)
        .child(div().flex().items_center().gap(px(8.)).children(left))
        .child(div().flex().gap(px(8.)).children(cancel).children(confirm));
    div()
        .id("dialog-card")
        .test_support()
        .track_focus(rest)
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
                .child(title),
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
        left: None,
        confirm: Some((confirm_label, kind)),
        live: None,
        on_confirm: None,
        handle: DialogHandle::default(),
        enter_needs_focus: destructive || enter_needs_focus,
        width: px(460.),
    };
    show(window, cx, spec, (px(2.), below))
}
