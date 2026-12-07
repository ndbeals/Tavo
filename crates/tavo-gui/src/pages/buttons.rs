//! The Buttons page: the mouse with a callout per button, and the selected button's binding.

use std::rc::Rc;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::buttons_vm::{
    Kind, binding, binding_label, button_title, callouts, choices, current, factory_choice,
    reset_all_settings, reset_label, reset_settings, set_here, snap_dpi,
};
use super::header::{
    asleep_hint, page_header, page_state, read_only_banner, read_only_body, save_button,
};
use crate::diagram::{Diagram, OnMenu};
use crate::model::{
    ButtonAction, ProfileId, combo_text, inheritance, model_key, name_of, parse_combo,
};
use crate::protocol::{DeviceKind, Edit, MouseSetting, ProfileDetail, Profiles, Request};
use crate::session::Session;
use crate::theme::ActivePalette as _;
use crate::widgets::{
    Button, IndexPath, InputEvent, InputState, MenuAction, MenuEntry, NumberField, Segmented,
    Select, SelectEvent, SelectState, Tag, TagKind, TextInput,
};

/// Below this window width the binding panel goes under the drawing, which would otherwise get
/// too small for its text.
pub(super) const STACK_BELOW: f32 = 1254.;

type PickerState = SelectState<Vec<SharedString>>;

/// "Test buttons" was clicked.
pub struct OpenTester;

/// Where an edit goes. Controls keep the one they were filled for.
#[derive(Clone, PartialEq)]
struct Target {
    profile: ProfileId,
    /// The mouse's model key.
    mouse: String,
    button: u8,
    gshift: bool,
}

/// What the two selects were filled with.
#[derive(PartialEq)]
struct Selects {
    target: Target,
    kind: Option<Kind>,
    params: Vec<(String, ButtonAction)>,
    param: Option<usize>,
}

/// What the text field was filled with: a key, or the DPI of a DPI-shift button.
#[derive(Clone, PartialEq)]
struct Field {
    target: Target,
    kind: Kind,
    text: String,
}

pub struct ButtonsPage {
    session: Entity<Session>,
    selected: u8,
    gshift: bool,
    /// A kind picked whose parameter isn't given yet (a key), so nothing is sent.
    picking: Option<(Target, Kind)>,
    action: Entity<PickerState>,
    param: Entity<PickerState>,
    value: Entity<InputState>,
    /// `None` makes the next sync fill the selects again.
    selects: Option<Selects>,
    field: Option<Field>,
    _subscriptions: [Subscription; 4],
}

impl EventEmitter<OpenTester> for ButtonsPage {}

impl ButtonsPage {
    pub fn new(session: Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let action = cx.new(|cx| PickerState::new(Vec::new(), None, window, cx));
        let param = cx.new(|cx| PickerState::new(Vec::new(), None, window, cx));
        let value = cx.new(|cx| InputState::new(window, cx));
        let subscriptions = [
            cx.observe_in(&session, window, |this, _, window, cx| {
                this.sync(window, cx);
                cx.notify();
            }),
            cx.subscribe_in(&action, window, |this, _, event, window, cx| {
                if let SelectEvent::Confirm(Some(label)) = event {
                    this.pick_kind(label, window, cx);
                }
            }),
            cx.subscribe_in(&param, window, |this, _, event, window, cx| {
                if let SelectEvent::Confirm(Some(label)) = event {
                    this.pick_param(label, window, cx);
                }
            }),
            // Typed values go out on Enter or blur, never per keystroke.
            cx.subscribe_in(&value, window, |this, _, event, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                    this.commit(window, cx);
                }
            }),
        ];
        let mut page = ButtonsPage {
            session,
            // The sniper button, as the design opens.
            selected: 6,
            gshift: false,
            picking: None,
            action,
            param,
            value,
            selects: None,
            field: None,
            _subscriptions: subscriptions,
        };
        page.sync(window, cx);
        page
    }

    /// The active profile in full and the selected mouse's button, once both are known.
    fn shown<'a>(&self, cx: &'a App) -> Option<(Target, &'a Profiles, &'a ProfileDetail)> {
        let session = self.session.read(cx);
        let device = session.selected_device()?;
        if device.kind != DeviceKind::Mouse {
            return None;
        }
        let profiles = session.state().profiles.as_ref()?;
        let detail = profiles.details.get(&profiles.active.id)?;
        let target = Target {
            profile: profiles.active.id.clone(),
            mouse: model_key(&device.info.name),
            button: self.selected,
            gshift: self.gshift,
        };
        Some((target, profiles, detail))
    }

    /// Puts the selects and the field on the selected button, where what they should show has
    /// changed. A field being typed in is left alone, target and all.
    fn sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((target, profiles, detail)) = self.shown(cx) else {
            return;
        };
        let m = detail.reply.resolved.mice.get(&target.mouse);
        let action = m.and_then(|m| binding(m, target.button, target.gshift));
        let action = action.map(|bound| bound.value.clone());
        let picking = (self.picking.as_ref())
            .filter(|(of, _)| *of == target)
            .map(|&(_, kind)| kind);
        let kind = picking.or_else(|| action.as_ref().map(Kind::of));
        let mut params = kind.map_or_else(Vec::new, |k| choices(k, detail, &profiles.list));
        let bound = action.as_ref().filter(|_| picking.is_none());
        let mut param = bound.and_then(|a| params.iter().position(|(_, c)| c == a));
        // A binding the choices lack (a macro that is gone) still shows.
        if param.is_none()
            && let Some(a) = bound.filter(|a| !matches!(a, ButtonAction::Key(_)))
        {
            param = Some(params.len());
            params.push((binding_label(a, None), a.clone()));
        }
        let text = match kind {
            Some(Kind::Key) => Some(match bound {
                Some(ButtonAction::Key(combo)) => combo_text(combo),
                _ => String::new(),
            }),
            Some(Kind::DpiShift) => {
                let shift = m.and_then(|m| m.shift.as_ref());
                Some(shift.map_or_else(String::new, |s| s.value.to_string()))
            }
            _ => None,
        };
        let field = text.zip(kind).map(|(text, kind)| Field {
            target: target.clone(),
            kind,
            text,
        });
        let selects = Selects {
            target,
            kind,
            params,
            param,
        };

        if self.selects.as_ref() != Some(&selects) {
            let kinds = Kind::ALL.map(|k| SharedString::from(k.label()));
            let at = |ix: Option<usize>| ix.map(IndexPath::new);
            let kind_ix = Kind::ALL.iter().position(|k| Some(*k) == selects.kind);
            self.action.update(cx, |select, cx| {
                select.set_items(kinds.to_vec(), window, cx);
                select.set_selected_index(at(kind_ix), window, cx);
            });
            let labels = selects.params.iter().map(|(l, _)| l.clone().into());
            let labels: Vec<SharedString> = labels.collect();
            self.param.update(cx, |select, cx| {
                select.set_items(labels, window, cx);
                select.set_selected_index(at(selects.param), window, cx);
            });
            self.selects = Some(selects);
        }

        if self.field != field {
            let input = self.value.read(cx);
            let typing = (self.field.as_ref()).is_some_and(|f| input.value() != f.text.as_str())
                && input.focus_handle(cx).is_focused(window);
            if !typing {
                let text = field.as_ref().map_or_else(String::new, |f| f.text.clone());
                self.set_value(text, window, cx);
                self.field = field;
            }
        }
    }

    fn set_value(&self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        self.value
            .update(cx, |input, cx| input.set_value(text, window, cx));
    }

    fn select(&mut self, button: u8, window: &mut Window, cx: &mut Context<Self>) {
        // Not every click moves the focus, so what was typed goes out here.
        self.commit(window, cx);
        self.selected = button;
        self.picking = None;
        self.sync(window, cx);
        cx.notify();
    }

    fn set_layer(&mut self, gshift: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.commit(window, cx);
        self.gshift = gshift;
        self.picking = None;
        self.sync(window, cx);
        cx.notify();
    }

    fn pick_kind(&mut self, label: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(kind) = Kind::ALL.into_iter().find(|k| k.label() == label) else {
            return;
        };
        let Some((target, profiles, detail)) = self.shown(cx) else {
            return;
        };
        let m = detail.reply.resolved.mice.get(&target.mouse);
        let current = m.and_then(|m| binding(m, target.button, target.gshift));
        let current = current.map(|bound| Kind::of(&bound.value));
        let first = choices(kind, detail, &profiles.list).into_iter().next();
        self.picking = None;
        match first {
            _ if current == Some(kind) => self.selects = None,
            Some((_, action)) => return self.bind(target, action, window, cx),
            None => self.picking = Some((target, kind)),
        }
        self.sync(window, cx);
        if kind == Kind::Key {
            self.value.update(cx, |input, cx| input.focus(window, cx));
        }
        cx.notify();
    }

    fn pick_param(&mut self, label: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(selects) = &self.selects else {
            return;
        };
        let Some((_, action)) = selects.params.iter().find(|(l, _)| l == label) else {
            return;
        };
        let (target, action) = (selects.target.clone(), action.clone());
        self.picking = None;
        self.bind(target, action, window, cx);
    }

    fn bind(
        &mut self,
        target: Target,
        action: ButtonAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let setting = MouseSetting::Button {
            button: target.button,
            gshift: target.gshift,
            action: Some(action),
        };
        self.send(target, vec![setting], window, cx);
    }

    /// Sends what was typed, if it changed and means something; otherwise puts the old text back.
    fn commit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(field) = self.field.clone() else {
            return;
        };
        let typed = self.value.read(cx).value();
        if typed != field.text.as_str() {
            let target = field.target.clone();
            let setting = match field.kind {
                Kind::Key => parse_combo(&typed).ok().map(|combo| {
                    let setting = MouseSetting::Button {
                        button: target.button,
                        gshift: target.gshift,
                        action: Some(ButtonAction::Key(combo)),
                    };
                    (combo_text(&combo), setting)
                }),
                _ => {
                    let device = self.session.read(cx).selected_device();
                    let caps = device.and_then(|d| d.info.capabilities.dpi.as_ref());
                    let values = caps.map_or(&[][..], |c| &c.values);
                    snap_dpi(&typed, values)
                        .map(|dpi| (dpi.to_string(), MouseSetting::Shift(Some(dpi))))
                }
            };
            match setting {
                Some((text, setting)) if text != field.text => {
                    self.set_value(text.clone(), window, cx);
                    self.field = Some(Field { text, ..field });
                    self.picking = None;
                    return self.send(target, vec![setting], window, cx);
                }
                _ => self.set_value(field.text, window, cx),
            }
        }
        self.sync(window, cx);
    }

    fn reset(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((target, _, detail)) = self.shown(cx) else {
            return;
        };
        let settings = reset_settings(detail, &target.mouse, target.button, target.gshift);
        // A value still being typed goes with the binding, or leaving the field would send it.
        self.field = None;
        self.send(target, settings, window, cx);
    }

    /// Takes back every binding this profile sets on the shown mouse, in both layers.
    fn reset_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((target, _, detail)) = self.shown(cx) else {
            return;
        };
        let settings = reset_all_settings(detail, &target.mouse);
        if settings.is_empty() {
            return;
        }
        self.field = None;
        self.picking = None;
        self.send(target, settings, window, cx);
    }

    /// Binds the shown button to what it did when the mouse left the factory.
    fn use_factory(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((target, _, detail)) = self.shown(cx) else {
            return;
        };
        let choice = factory_choice(detail, &target.mouse, target.button, target.gshift);
        let Some((_, action)) = choice else {
            return;
        };
        self.field = None;
        self.picking = None;
        self.bind(target, action, window, cx);
    }

    /// The right-click menu of a button, or of the drawing between buttons (`None`). The button was
    /// selected when the pointer went down, so the binding acts on `self.selected`.
    fn menu_entries(&self, button: Option<u8>, cx: &mut Context<Self>) -> Vec<MenuEntry> {
        let page = cx.weak_entity();
        let act = |run: fn(&mut Self, &mut Window, &mut Context<Self>)| -> MenuAction {
            let page = page.clone();
            Rc::new(move |window, cx| {
                // The window is closing if the page is gone.
                let _ = page.update(cx, |page, cx| run(page, window, cx));
            })
        };
        let Some((target, profiles, detail)) = self.shown(cx) else {
            return Vec::new();
        };
        let Some(_) = button else {
            let any = !reset_all_settings(detail, &target.mouse).is_empty();
            return vec![MenuEntry::item(
                "Reset all to defaults",
                !any,
                act(Self::reset_all),
            )];
        };
        let kinds = Kind::ALL.map(|kind| {
            let page = page.clone();
            let pick: MenuAction = Rc::new(move |window, cx| {
                let _ = page.update(cx, |page, cx| page.pick_kind(kind.label(), window, cx));
            });
            MenuEntry::item(kind.label(), false, pick)
        });
        let reset = reset_label(
            profiles,
            &target.profile,
            &target.mouse,
            target.button,
            target.gshift,
        );
        let disabled = reset.is_none();
        let label = reset.unwrap_or_else(|| "Reset to mouse profile".into());
        let factory = factory_choice(detail, &target.mouse, target.button, target.gshift);
        let factory_label = match &factory {
            Some((words, _)) => format!("Reset to factory ({words})"),
            None => "Reset to factory".into(),
        };
        vec![
            MenuEntry::sub("Change binding", kinds.into()),
            MenuEntry::item(label, disabled, act(Self::reset)),
            MenuEntry::item(factory_label, factory.is_none(), act(Self::use_factory)),
        ]
    }

    fn send(
        &mut self,
        target: Target,
        settings: Vec<MouseSetting>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let change = Edit::SetMouse {
            profile: target.profile,
            mouse: target.mouse,
            settings,
        };
        let reply = self
            .session
            .update(cx, |session, cx| session.request(Request::Edit(change), cx));
        // A select shows a pick before the daemon has taken it, so fill again after the reply.
        cx.spawn_in(window, async move |this, cx| {
            let _ = reply.await;
            this.update_in(cx, |this, window, cx| {
                this.selects = None;
                this.sync(window, cx);
                cx.notify();
            })
        })
        .detach();
    }

    /// The selected button's binding. `stacked` lays it out under the drawing.
    fn panel(&self, stacked: bool, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = cx.palette().clone();
        let (target, profiles, detail) = self.shown(cx)?;
        let read_only = {
            let session = self.session.read(cx);
            page_state(session.state(), session.selected_device(), &target.profile).read_only
        };
        let name = |id: &ProfileId| name_of(&profiles.list, id);
        let muted = |text: String| {
            div()
                .text_size(px(13.))
                .line_height(px(18.))
                .text_color(p.muted_text)
                .child(text)
        };
        let row = |label: &'static str, id: &'static str, control: AnyElement| {
            div()
                .h(px(32.))
                .flex()
                .items_center()
                .child(muted(label.into()).w(px(120.)).flex_none())
                .child(
                    div()
                        .id(id)
                        .test_support()
                        .flex_1()
                        .min_w_0()
                        .child(control),
                )
        };
        let kind = self.selects.as_ref().and_then(|s| s.kind);
        let no_choice = self.selects.as_ref().is_some_and(|s| s.params.is_empty());
        let action = Select::new(&self.action)
            // Set in no profile: what the mouse's own profile makes it do.
            .placeholder(SharedString::from(
                current(detail, &target.mouse, target.button, target.gshift)
                    .unwrap_or_else(|| "Unchanged".into()),
            ))
            .disabled(read_only);
        let parameter = kind.and_then(|kind| {
            let label = kind.parameter()?;
            let control = match kind {
                Kind::Key => TextInput::new(&self.value)
                    .disabled(read_only)
                    .into_any_element(),
                Kind::DpiShift => NumberField::new(&self.value)
                    .unit("DPI")
                    .disabled(read_only)
                    .into_any_element(),
                _ if no_choice => return Some(muted("No macros in this profile".into())),
                _ => Select::new(&self.param)
                    .disabled(read_only)
                    .into_any_element(),
            };
            let id = match kind {
                Kind::Key | Kind::DpiShift => "button-value",
                _ => "button-param",
            };
            Some(row(label, id, control))
        });
        let form = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(row("Action", "button-action", action.into_any_element()))
            .children(parameter);

        let here = set_here(detail, &target.mouse, target.button, target.gshift);
        let m = detail.reply.resolved.mice.get(&target.mouse);
        let bound = m.and_then(|m| binding(m, target.button, target.gshift));
        let overridden = m.is_some_and(|m| {
            target.gshift && m.gshift.contains_key(&format!("g{}", target.button))
        });
        let from = if here {
            let tag = Tag::new(
                TagKind::SetHere,
                format!("Set in {}", name(&target.profile)),
            );
            div().flex().child(tag)
        } else {
            muted(match bound {
                None => "Not set in any profile: the mouse's own profile runs it".into(),
                Some(_) if target.gshift && !overridden => "Same as Base".into(),
                Some(bound) => format!("Inherited from {}", name(&bound.from)),
            })
        };
        let reset = reset_label(
            profiles,
            &target.profile,
            &target.mouse,
            target.button,
            target.gshift,
        );
        let reset = reset.map(|label| {
            let button = Button::new("button-reset", label)
                .quiet()
                .disabled(read_only)
                .on_click(cx.listener(|this, _, window, cx| this.reset(window, cx)));
            div().flex().min_w_0().overflow_hidden().child(button)
        });
        let source = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(from)
            .children(reset);
        let title = div()
            .text_size(px(15.))
            .line_height(px(20.))
            .font_weight(FontWeight::SEMIBOLD)
            .child(button_title(
                target.button,
                current(detail, &target.mouse, target.button, target.gshift).as_deref(),
            ));

        let panel = div()
            .id("button-panel")
            .test_support()
            .flex_none()
            .p(px(16.));
        let panel = match stacked {
            false => panel
                .w(px(320.))
                .border_l_1()
                .border_color(p.border)
                .flex()
                .flex_col()
                .gap(px(16.))
                .child(title)
                .child(form)
                .child(source.pt(px(8.)).border_t_1().border_color(p.border)),
            // As high as its tallest content, so the drawing doesn't resize between buttons.
            true => panel
                .min_h(px(105.))
                .border_t_1()
                .border_color(p.border)
                .flex()
                .items_start()
                .gap(px(24.))
                .child(
                    div()
                        .w(px(300.))
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .child(title)
                        .child(source),
                )
                .child(form.flex_1().min_w_0().max_w(px(340.))),
        };
        Some(panel.into_any_element())
    }
}

impl Render for ButtonsPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let session = self.session.read(cx);
        let state = session.state();
        let device = session.selected_device();
        let profiles = state.profiles.as_ref();
        let line = profiles.map(|profiles| {
            let (list, id) = (&profiles.list, &profiles.active.id);
            format!("{}, {}", name_of(list, id), inheritance(list, id))
        });
        let default = ProfileId::default_id();
        let profile = profiles.map_or(&default, |p| &p.active.id);
        let may = page_state(state, device, profile);
        let drawing = self.shown(cx).map(|(target, _, detail)| Diagram {
            callouts: callouts(detail, &target.mouse, target.gshift),
            selected: Some(target.button),
            disabled: may.read_only,
            ..Default::default()
        });
        let banner = read_only_banner(state, profile)
            .map(|banner| div().flex_none().px(px(16.)).pt(px(16.)).child(banner));
        let hint = asleep_hint(device, may, cx);

        let layers = ["Base".into(), "G-Shift".into()];
        let layer = Segmented::new("layer", &layers, usize::from(self.gshift)).on_change({
            let page = cx.weak_entity();
            move |ix, window, cx| {
                // The window is closing if the page is gone.
                let _ = page.update(cx, |page, cx| page.set_layer(ix == 1, window, cx));
            }
        });
        let test = Button::new("test-buttons", "Test buttons")
            // Only a mouse that answers can be tried.
            .disabled(drawing.is_none() || !may.live)
            .on_click(cx.listener(|this, _, window, cx| {
                // What is being typed goes out first, as on picking another button.
                this.commit(window, cx);
                cx.emit(OpenTester);
            }));
        let can_reset = !may.read_only
            && (self.shown(cx)).is_some_and(|(target, _, detail)| {
                !reset_all_settings(detail, &target.mouse).is_empty()
            });
        let reset_all = Button::new("reset-buttons", "Reset to defaults")
            .disabled(!can_reset)
            .on_click(cx.listener(|this, _, window, cx| this.reset_all(window, cx)));
        let actions = vec![
            reset_all.into_any_element(),
            test.into_any_element(),
            layer.into_any_element(),
            save_button(may, &self.session, profile).into_any_element(),
        ];
        let stacked = window.viewport_size().width < px(STACK_BELOW);
        let page = cx.weak_entity();
        let drawing = drawing.map(|drawing| {
            let menu: OnMenu = {
                let page = page.clone();
                Rc::new(move |button, cx| {
                    let rows = page.update(cx, |page, cx| page.menu_entries(button, cx));
                    rows.unwrap_or_default()
                })
            };
            let element = drawing.element_with_menu(
                move |button, window, cx| {
                    let _ = page.update(cx, |page, cx| page.select(button, window, cx));
                },
                Some(menu),
            );
            div().flex_1().min_w_0().min_h_0().p(px(8.)).child(element)
        });
        let header = page_header("Buttons", line, actions, cx);
        let panel = self.panel(stacked, cx);
        let body = div()
            .flex_1()
            .min_h_0()
            .flex()
            .when(stacked, |body| body.flex_col())
            .children(drawing)
            .children(panel);
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(header)
            .children(hint)
            .children(banner)
            .child(read_only_body(body, may.read_only))
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{AppContext as _, TestAppContext};

    // Not `super::*`: the module's `gpui_kit::*` would shadow `#[test]`.
    use crate::fake::FakeDaemon;
    use crate::model::{ButtonAction, Opening, ProfileId, model_key, parse_combo};
    use crate::pages::testing::{self, click, leave_field, press, sent, type_over};
    use crate::protocol::{Edit, Inbound, MouseSetting, Presence, Request, Update};

    fn set_shooter(settings: Vec<MouseSetting>) -> Request {
        Request::Edit(Edit::SetMouse {
            profile: ProfileId::new("shooter").unwrap(),
            mouse: model_key("G502 LIGHTSPEED"),
            settings,
        })
    }

    fn g6(action: Option<ButtonAction>) -> MouseSetting {
        MouseSetting::Button {
            button: 6,
            gshift: false,
            action,
        }
    }

    #[gpui_kit::test]
    fn changing_action_sends_set_button(cx: &mut TestAppContext) {
        let (window, mut requests, _daemon) = testing::open(Opening::default(), cx);
        click(window, "button-action", cx);
        // "Off" is five rows under "DPI shift".
        for key in ["down", "down", "down", "down", "down", "enter"] {
            press(window, key, cx);
        }
        let off = Some(ButtonAction::Off);
        assert_eq!(sent(&mut requests), [set_shooter(vec![g6(off)])]);
    }

    #[gpui_kit::test]
    fn reset_sends_none(cx: &mut TestAppContext) {
        let (window, mut requests, _daemon) = testing::open(Opening::default(), cx);
        click(window, "button-reset", cx);
        let reset = vec![g6(None), MouseSetting::Shift(None)];
        assert_eq!(sent(&mut requests), [set_shooter(reset)]);
    }

    #[gpui_kit::test]
    fn reset_to_defaults_sends_one_edit_for_every_binding_set_here(cx: &mut TestAppContext) {
        let (window, mut requests, _daemon) = testing::open(Opening::default(), cx);
        click(window, "reset-buttons", cx);
        let sent = sent(&mut requests);
        assert_eq!(sent.len(), 1, "{sent:?}");
        let Request::Edit(Edit::SetMouse {
            profile, settings, ..
        }) = &sent[0]
        else {
            panic!("{sent:?}");
        };
        assert_eq!(*profile, ProfileId::new("shooter").unwrap());
        assert!(settings.contains(&g6(None)) && settings.contains(&MouseSetting::Shift(None)));
        assert!(settings.iter().all(|s| matches!(
            s,
            MouseSetting::Shift(None) | MouseSetting::Button { action: None, .. }
        )));
    }

    /// Enter sends a snapped value once; leaving an untouched field sends nothing.
    #[gpui_kit::test]
    fn dpi_while_held_is_sent_on_enter(cx: &mut TestAppContext) {
        let (window, mut requests, _daemon) = testing::open(Opening::default(), cx);
        click(window, "button-value", cx);
        leave_field(window, cx);
        assert_eq!(sent(&mut requests), []);

        click(window, "button-value", cx);
        type_over(window, "1230", cx);
        assert_eq!(sent(&mut requests), []);
        press(window, "enter", cx);
        leave_field(window, cx);
        let shift = vec![MouseSetting::Shift(Some(1250))];
        assert_eq!(sent(&mut requests), [set_shooter(shift)]);
    }

    #[gpui_kit::test]
    fn leaving_the_field_sends_the_value(cx: &mut TestAppContext) {
        let (window, mut requests, _daemon) = testing::open(Opening::default(), cx);
        click(window, "button-value", cx);
        type_over(window, "900", cx);
        leave_field(window, cx);
        let shift = vec![MouseSetting::Shift(Some(900))];
        assert_eq!(sent(&mut requests), [set_shooter(shift)]);
    }

    #[gpui_kit::test]
    fn picking_key_waits_for_the_key(cx: &mut TestAppContext) {
        let (window, mut requests, _daemon) = testing::open(Opening::default(), cx);
        click(window, "button-action", cx);
        // "Key" is five rows above "DPI shift".
        for key in ["up", "up", "up", "up", "up", "enter"] {
            press(window, key, cx);
        }
        assert_eq!(sent(&mut requests), []);
        // The field has the focus already.
        type_over(window, "ctrl+c", cx);
        press(window, "enter", cx);
        let key = ButtonAction::Key(parse_combo("ctrl+c").unwrap());
        assert_eq!(sent(&mut requests), [set_shooter(vec![g6(Some(key))])]);
    }

    #[gpui_kit::test]
    fn leaving_the_button_sends_the_typed_value_once(cx: &mut TestAppContext) {
        let (window, mut requests, _daemon) = testing::open(Opening::default(), cx);
        click(window, "button-value", cx);
        type_over(window, "900", cx);
        cx.update_window(window, |_, window, cx| {
            window.click(("callout", 5usize), cx)
        })
        .unwrap();
        cx.run_until_parked();
        let shift = vec![MouseSetting::Shift(Some(900))];
        assert_eq!(sent(&mut requests), [set_shooter(shift)]);
    }

    #[gpui_kit::test]
    fn reset_drops_what_was_being_typed(cx: &mut TestAppContext) {
        let (window, mut requests, _daemon) = testing::open(Opening::default(), cx);
        click(window, "button-value", cx);
        type_over(window, "900", cx);
        click(window, "button-reset", cx);
        leave_field(window, cx);
        let reset = vec![g6(None), MouseSetting::Shift(None)];
        assert_eq!(sent(&mut requests), [set_shooter(reset)]);
    }

    /// What is being typed is saved before testing holds the buttons back, and only once.
    #[gpui_kit::test]
    fn opening_the_tester_sends_the_typed_value_first(cx: &mut TestAppContext) {
        let (window, mut requests, _daemon) = testing::open(Opening::default(), cx);
        click(window, "button-value", cx);
        type_over(window, "900", cx);
        click(window, "test-buttons", cx);
        cx.update_window(window, |_, window, cx| window.render_frame(cx))
            .unwrap();
        cx.run_until_parked();
        let shift = vec![MouseSetting::Shift(Some(900))];
        let id = FakeDaemon::seeded().devices[0].info.id.clone();
        let on = Request::ButtonTest { id, on: true };
        assert_eq!(sent(&mut requests), [set_shooter(shift), on]);
    }

    #[gpui_kit::test]
    fn testing_needs_a_mouse_that_answers(cx: &mut TestAppContext) {
        let daemon = FakeDaemon::seeded();
        let (window, mut requests, replies) = testing::open(Opening::default(), cx);
        let offline = Presence::Offline {
            last_seen: std::time::SystemTime::UNIX_EPOCH,
        };
        for presence in [Presence::Asleep, offline] {
            let mut devices = daemon.devices.clone();
            devices[0].presence = presence;
            replies
                .send(Inbound::Update(Update::Devices(devices)))
                .unwrap();
            cx.run_until_parked();
            click(window, "test-buttons", cx);
            assert_eq!(sent(&mut requests), [], "{presence:?}");
        }
        replies
            .send(Inbound::Update(Update::Devices(daemon.devices.clone())))
            .unwrap();
        cx.run_until_parked();
        click(window, "test-buttons", cx);
        let id = daemon.devices[0].info.id.clone();
        assert_eq!(sent(&mut requests), [Request::ButtonTest { id, on: true }]);
    }

    /// A switch of profile while a value is being typed doesn't move where it goes.
    #[gpui_kit::test]
    fn typed_value_stays_with_its_profile(cx: &mut TestAppContext) {
        let (window, mut requests, daemon) = testing::open(Opening::default(), cx);
        click(window, "button-value", cx);
        type_over(window, "900", cx);
        let mut other = FakeDaemon::seeded();
        for message in other.handle(Request::UseProfile(ProfileId::new("racing").unwrap())) {
            if let Inbound::Update(_) = message {
                daemon.send(message).unwrap();
            }
        }
        cx.run_until_parked();
        press(window, "enter", cx);
        let shift = vec![MouseSetting::Shift(Some(900))];
        assert_eq!(sent(&mut requests), [set_shooter(shift)]);
    }
}
