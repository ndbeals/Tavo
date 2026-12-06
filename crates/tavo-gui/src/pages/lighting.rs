//! The Lighting page: the mouse in the profile's colours, and a card for each lighting zone.

use std::collections::BTreeMap;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::header::{
    asleep_hint, page_header, page_state, read_only_banner, read_only_body, refuses_edits,
    save_button,
};
use super::lighting_vm::{
    PRESETS, accept_period, drawn_colour, effect_label, fields_for, hex_text, hsla_of, parse_rgb,
    rgb_of, with_effect, zone_effects, zone_title,
};
use crate::assets::MONO_FONT;
use crate::diagram::Diagram;
use crate::model::{LIGHTING_BRIGHTNESS, ProfileId, inheritance, model_key, name_of, zone_key};
use crate::protocol::{
    DeviceKind, DeviceState, Edit, Effect, MouseSetting, ProfileDetail, Profiles, Request,
    ZoneLighting,
};
use crate::session::Session;
use crate::theme::ActivePalette as _;
use crate::widgets::{
    Banner, Button, Card, ColorPickerEvent, ColorPickerState, ColourPicker, InputEvent, InputState,
    NumberField, Segmented, Slider, SliderEvent, SliderState, Swatch, Tag, TagKind,
};

/// Where an edit goes.
#[derive(Clone, PartialEq)]
struct Target {
    profile: ProfileId,
    /// The mouse's model key.
    mouse: String,
}

/// A zone as its card shows it. An edit of it goes to `target`, whatever is active by then.
#[derive(Clone, PartialEq)]
struct Shown {
    target: Target,
    /// `None` while no profile in the chain sets this zone.
    lighting: Option<ZoneLighting>,
    from: Option<ProfileId>,
}

/// One zone's controls and what they hold.
struct Zone {
    effects: Vec<Effect>,
    hex: Entity<InputState>,
    period: Entity<InputState>,
    brightness: Entity<SliderState>,
    colour: Entity<ColorPickerState>,
    /// The brightness thumb is held down.
    dragging: bool,
    /// A thumb in the colour picker is held down.
    picking: bool,
    shown: Option<Shown>,
    /// What the daemon last said of it. The card runs ahead of that after an edit, and only news
    /// from the daemon takes it back: not any notice in between.
    seen: Option<Shown>,
    _events: Vec<Subscription>,
}

impl Zone {
    fn new(key: &str, window: &mut Window, cx: &mut Context<LightingPage>) -> Self {
        let hex = cx.new(|cx| InputState::new(window, cx));
        let period = cx.new(|cx| InputState::new(window, cx));
        let brightness = cx.new(|_| SliderState::new().min(0.).max(100.).step(1.));
        let colour = cx.new(|cx| ColorPickerState::new(window, cx));
        // Typed values go out on Enter or blur, never per keystroke.
        let typed = |input: &Entity<InputState>, window: &mut Window, cx: &mut Context<_>| {
            let key = key.to_owned();
            cx.subscribe_in(
                input,
                window,
                move |this: &mut LightingPage, _, event, window, cx| {
                    if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                        this.commit(&key, window, cx);
                    }
                },
            )
        };
        let slid = {
            let key = key.to_owned();
            cx.subscribe_in(&brightness, window, move |this, _, event, window, cx| {
                this.slide(&key, event, window, cx);
            })
        };
        let picked = {
            let key = key.to_owned();
            cx.subscribe_in(&colour, window, move |this, _, event, window, cx| {
                this.pick(&key, event, window, cx);
            })
        };
        let mut events = vec![
            typed(&hex, window, cx),
            typed(&period, window, cx),
            slid,
            picked,
        ];
        // The picker reports every step of a drag of its sliders; its colour goes out on release.
        // It subscribed to them first, so a step's change reaches `pick` after `hold` saw it.
        let sliders = colour.read(cx).sliders().clone();
        for slider in [
            sliders.hue(),
            sliders.saturation(),
            sliders.lightness(),
            sliders.alpha(),
        ] {
            let key = key.to_owned();
            events.push(
                cx.subscribe_in(slider, window, move |this, _, event, window, cx| {
                    this.hold(&key, event, window, cx);
                }),
            );
        }
        Zone {
            effects: Vec::new(),
            hex,
            period,
            brightness,
            colour,
            dragging: false,
            picking: false,
            shown: None,
            seen: None,
            _events: events,
        }
    }

    /// Whether an input holds something typed and not yet sent.
    fn typing(&self, window: &Window, cx: &App) -> bool {
        let Some(lighting) = self.shown.as_ref().and_then(|s| s.lighting) else {
            return false;
        };
        let typed = |input: &Entity<InputState>, filled: String| {
            let input = input.read(cx);
            input.value() != filled.as_str() && input.focus_handle(cx).is_focused(window)
        };
        typed(&self.hex, hex_text(lighting.rgb))
            || typed(&self.period, lighting.period_ms.to_string())
    }

    fn fill(&mut self, shown: Shown, window: &mut Window, cx: &mut App) {
        let lighting = shown.lighting;
        let hex = lighting.map_or_else(String::new, |l| hex_text(l.rgb));
        let period = lighting.map_or_else(String::new, |l| l.period_ms.to_string());
        self.hex
            .update(cx, |input, cx| input.set_value(hex, window, cx));
        self.period
            .update(cx, |input, cx| input.set_value(period, window, cx));
        if let (Some(l), false) = (lighting, self.picking) {
            self.colour.update(cx, |picker, cx| {
                picker.set_value(hsla_of(l.rgb), window, cx)
            });
        }
        // Never from under the pointer.
        if !self.dragging {
            let brightness = f32::from(lighting.map_or(0, |l| l.brightness));
            self.brightness
                .update(cx, |slider, cx| slider.set_value(brightness, window, cx));
        }
        self.shown = Some(shown);
    }
}

pub struct LightingPage {
    session: Entity<Session>,
    /// By zone key, which is also the cards' order: the logo first, as screen 14 has it.
    zones: BTreeMap<String, Zone>,
    /// Changes sent and not yet answered: until then the daemon's news is older than the cards.
    unanswered: u32,
    _session: Subscription,
}

impl LightingPage {
    pub fn new(session: Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let observer = cx.observe_in(&session, window, |this, _, window, cx| {
            this.sync(window, cx);
            cx.notify();
        });
        let mut page = LightingPage {
            session,
            zones: BTreeMap::new(),
            unanswered: 0,
            _session: observer,
        };
        page.sync(window, cx);
        page
    }

    /// The active profile in full and the selected mouse, once both are known.
    fn shown<'a>(
        &self,
        cx: &'a App,
    ) -> Option<(Target, &'a Profiles, &'a ProfileDetail, &'a DeviceState)> {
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
        };
        Some((target, profiles, detail, device))
    }

    /// Puts each zone's card on the active profile. One being typed in or dragged is left alone,
    /// target and all.
    fn sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((target, _, detail, device)) = self.shown(cx) else {
            return;
        };
        let zones = device.info.capabilities.lighting.iter().map(|zone| {
            let key = zone_key(&zone.location);
            let set = detail.lighting.get(&key);
            let shown = Shown {
                target: target.clone(),
                lighting: set.map(|s| s.value),
                from: set.map(|s| s.from.clone()),
            };
            (key, (zone_effects(zone), shown))
        });
        let zones: BTreeMap<_, _> = zones.collect();
        let waiting = self.unanswered > 0;
        self.zones.retain(|key, _| zones.contains_key(key));
        for (key, (effects, shown)) in zones {
            let zone =
                (self.zones.entry(key.clone())).or_insert_with(|| Zone::new(&key, window, cx));
            zone.effects = effects;
            let ahead =
                waiting && (zone.shown.as_ref()).is_some_and(|card| card.target == shown.target);
            if ahead || zone.seen.as_ref() == Some(&shown) {
                continue;
            }
            if zone.dragging || zone.picking || zone.typing(window, cx) {
                // News it passes by: the next sync takes whatever holds then.
                zone.seen = None;
                continue;
            }
            zone.seen = Some(shown.clone());
            zone.fill(shown, window, cx);
        }
    }

    /// Sends what was typed into a zone, if it changed and means something; otherwise puts the
    /// old text back.
    fn commit(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(zone) = self.zones.get_mut(key) else {
            return;
        };
        let Some(shown) = zone.shown.clone() else {
            return;
        };
        let Some(old) = shown.lighting else {
            return;
        };
        let (hex, period) = (zone.hex.read(cx).value(), zone.period.read(cx).value());
        let mut new = old;
        if hex != hex_text(old.rgb).as_str() {
            new.rgb = parse_rgb(&hex).unwrap_or(old.rgb);
        }
        if period != old.period_ms.to_string().as_str() {
            new.period_ms = accept_period(&period).unwrap_or(old.period_ms);
        }
        // Also writes the text the way it is stored.
        zone.fill(shown, window, cx);
        match new != old {
            true => self.apply(key, new, window, cx),
            // A switch of profile may have passed it by while it was being typed in.
            false => self.sync(window, cx),
        }
    }

    /// Not every click moves the focus, so what was typed goes out before a click does its own.
    fn commit_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let keys: Vec<String> = self.zones.keys().cloned().collect();
        for key in keys {
            self.commit(&key, window, cx);
        }
    }

    /// Sets a zone in the profile its card shows.
    fn apply(
        &mut self,
        key: &str,
        lighting: ZoneLighting,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(zone) = self.zones.get_mut(key) else {
            return;
        };
        let Some(mut shown) = zone.shown.clone() else {
            return;
        };
        // The card takes it now, so the next edit builds on it.
        shown.lighting = Some(lighting);
        shown.from = Some(shown.target.profile.clone());
        let target = shown.target.clone();
        zone.fill(shown, window, cx);
        let setting = MouseSetting::Lighting {
            zone: key.to_owned(),
            lighting: Some(lighting),
        };
        self.set(target, setting, window, cx);
    }

    /// The zone's lighting as its card shows it now.
    fn lighting(&self, key: &str) -> Option<ZoneLighting> {
        self.zones.get(key)?.shown.as_ref()?.lighting
    }

    fn pick_effect(
        &mut self,
        key: &str,
        effect: Effect,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.commit_all(window, cx);
        let current = self.lighting(key);
        if current.is_none_or(|l| l.effect != effect) {
            self.apply(key, with_effect(current, effect), window, cx);
        }
    }

    fn pick_colour(
        &mut self,
        key: &str,
        rgb: [u8; 3],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.commit_all(window, cx);
        if let Some(current) = self.lighting(key).filter(|l| l.rgb != rgb) {
            self.apply(key, ZoneLighting { rgb, ..current }, window, cx);
        }
    }

    /// A colour from the picker: a click in its palette or Enter in its hex field goes out now, a
    /// slider's on release (`hold`).
    fn pick(
        &mut self,
        key: &str,
        event: &ColorPickerEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ColorPickerEvent::Change(Some(colour)) = event else {
            return;
        };
        if self.zones.get(key).is_some_and(|zone| !zone.picking) {
            self.pick_colour(key, rgb_of(*colour), window, cx);
        }
    }

    fn hold(
        &mut self,
        key: &str,
        event: &SliderEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(zone) = self.zones.get_mut(key) else {
            return;
        };
        zone.picking = matches!(event, SliderEvent::Change(_));
        if zone.picking {
            return;
        }
        if let Some(colour) = zone.colour.read(cx).value() {
            self.pick_colour(key, rgb_of(colour), window, cx);
        }
    }

    /// Takes what the zone inherits into the profile, to be changed there.
    fn override_zone(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_all(window, cx);
        if let Some(current) = self.lighting(key) {
            self.apply(key, current, window, cx);
        }
    }

    /// The brightness goes out when the thumb is let go, never while it is dragged.
    fn slide(
        &mut self,
        key: &str,
        event: &SliderEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(zone) = self.zones.get_mut(key) else {
            return;
        };
        match event {
            SliderEvent::Change(_) => {
                zone.dragging = true;
                cx.notify();
            }
            SliderEvent::Release(value) => {
                zone.dragging = false;
                // The slider is held to 0-100; 0 % isn't a brightness, `Off` is.
                let brightness = (value.end().round() as u8).max(*LIGHTING_BRIGHTNESS.start());
                match self.lighting(key).filter(|l| l.brightness != brightness) {
                    Some(current) => {
                        let lighting = ZoneLighting {
                            brightness,
                            ..current
                        };
                        self.apply(key, lighting, window, cx);
                    }
                    None => self.sync(window, cx),
                }
            }
        }
    }

    fn set(
        &mut self,
        target: Target,
        setting: MouseSetting,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let change = Edit::SetMouse {
            profile: target.profile,
            mouse: target.mouse,
            settings: vec![setting],
        };
        self.send(change, window, cx);
    }

    fn send(&mut self, change: Edit, window: &mut Window, cx: &mut Context<Self>) {
        let reply = self
            .session
            .update(cx, |session, cx| session.request(Request::Edit(change), cx));
        self.unanswered += 1;
        // A refused change leaves a card showing what was tried, so fill again once all are
        // answered.
        cx.spawn_in(window, async move |this, cx| {
            let _ = reply.await;
            this.update_in(cx, |this, window, cx| {
                this.unanswered -= 1;
                if this.unanswered == 0 {
                    this.zones.values_mut().for_each(|zone| zone.seen = None);
                    this.sync(window, cx);
                    cx.notify();
                }
            })
        })
        .detach();
    }

    fn unlock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_all(window, cx);
        self.send(Edit::SetLightingLock { profile: None }, window, cx);
    }

    /// Turns lighting back on in the shown profile.
    fn enable(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_all(window, cx);
        if let Some((target, ..)) = self.shown(cx) {
            self.set(target, MouseSetting::LightingOff(Some(false)), window, cx);
        }
    }

    /// Whether the shown profile resolves to lighting disabled.
    fn off(&self, cx: &App) -> bool {
        let detail = self.shown(cx).map(|(_, _, detail, _)| detail);
        detail.is_some_and(|d| d.lighting_off.as_ref().is_some_and(|off| off.value))
    }

    /// Why the cards' settings aren't on the mouse: another profile's lock, or lighting
    /// disabled here.
    fn banners(&self, cx: &mut Context<Self>) -> Vec<Banner> {
        let Some((target, profiles, ..)) = self.shown(cx) else {
            return Vec::new();
        };
        let lock = profiles.settings.app.lighting_lock.as_ref();
        // A lock on a profile that is gone holds nothing.
        let holder = lock.filter(|lock| {
            **lock != target.profile && profiles.list.iter().any(|p| p.id == **lock)
        });
        let locked = holder.map(|holder| {
            let name = name_of(&profiles.list, holder);
            format!("Lighting is locked to {name}. These settings show once it's unlocked.")
        });
        let disabled = self.off(cx).then(|| {
            let name = name_of(&profiles.list, &target.profile);
            format!("Lighting is disabled in {name}.")
        });
        let (read_only, settings_refused) = {
            let session = self.session.read(cx);
            let state = session.state();
            let may = page_state(state, session.selected_device(), &target.profile);
            (may.read_only, refuses_edits(state, &["settings.toml"]))
        };
        let locked = locked.map(|message| {
            let unlock = Button::new("lighting-unlock", "Unlock")
                // The lock is a setting, not the profile's.
                .disabled(settings_refused)
                .on_click(cx.listener(|page, _, window, cx| page.unlock(window, cx)));
            Banner::new(message).action(unlock)
        });
        let disabled = disabled.map(|message| {
            let enable = Button::new("lighting-enable", "Enable")
                .disabled(read_only)
                .on_click(cx.listener(|page, _, window, cx| page.enable(window, cx)));
            Banner::new(message).action(enable)
        });
        locked.into_iter().chain(disabled).collect()
    }

    /// The top view in the cards' colours, unlit where lighting is disabled.
    fn drawing(&self, cx: &App) -> Option<Diagram> {
        self.shown(cx)?;
        let off = self.off(cx);
        let lit = self.zones.keys().filter(|_| !off).filter_map(|key| {
            let colour = drawn_colour(&self.lighting(key)?)?;
            Some((key.clone(), colour))
        });
        Some(Diagram {
            lighting: lit.collect(),
            top_only: true,
            ..Default::default()
        })
    }

    /// One zone's card: where it comes from, its effect and that effect's fields. Inherited, it
    /// only shows them.
    fn card(&self, key: &str, read_only: bool, cx: &mut Context<Self>) -> Option<AnyElement> {
        let zone = self.zones.get(key)?;
        let shown = zone.shown.as_ref()?;
        let (_, profiles, ..) = self.shown(cx)?;
        let p = cx.palette().clone();
        let name = |id: &ProfileId| name_of(&profiles.list, id);
        let profile = &shown.target.profile;
        let from = shown.from.as_ref();
        let inherited = from.filter(|from| *from != profile);

        let mono = |text: String| {
            div()
                .font_family(MONO_FONT)
                .text_size(px(12.))
                .line_height(px(16.))
                .text_color(p.muted_text)
                .child(text)
        };
        let source = match (from, inherited) {
            (None, _) => div()
                .text_size(px(13.))
                .text_color(p.muted_text)
                .child("Not set in any profile")
                .into_any_element(),
            (_, Some(from)) => mono(format!("Inherited from {}", name(from))).into_any_element(),
            (Some(_), None) => {
                Tag::new(TagKind::SetIn, format!("Set in {}", name(profile))).into_any_element()
            }
        };
        let link = inherited.map(|_| {
            let key = key.to_owned();
            let label = format!("Override in {}", name(profile));
            let button = Button::new(SharedString::from(format!("override-{key}")), label)
                .accent_ghost()
                .disabled(read_only)
                .on_click(
                    cx.listener(move |page, _, window, cx| page.override_zone(&key, window, cx)),
                );
            // The button's padding hangs outside, so its text ends at the card's.
            div()
                .ml_auto()
                .mr(px(-8.))
                .h(px(20.))
                .flex()
                .items_center()
                .child(button)
        });
        let header = div()
            .flex_1()
            .min_w_0()
            .h(px(if inherited.is_some() { 20. } else { 22. }))
            .flex()
            .items_center()
            .gap(px(8.))
            .child(source)
            .children(link);

        let effects = zone.effects.clone();
        let labels: Vec<SharedString> = effects.iter().map(|&e| effect_label(e).into()).collect();
        let selected = shown
            .lighting
            .and_then(|l| effects.iter().position(|&e| e == l.effect));
        let segmented = Segmented::new(
            SharedString::from(format!("effect-{key}")),
            &labels,
            selected.unwrap_or(usize::MAX),
        )
        .fill()
        .muted(inherited.is_some())
        .disabled(read_only)
        .on_change({
            let page = cx.weak_entity();
            let key = key.to_owned();
            move |ix, window, cx| {
                if let Some(&effect) = effects.get(ix) {
                    // The window is closing if the page is gone.
                    let _ = page.update(cx, |page, cx| {
                        page.pick_effect(&key, effect, window, cx);
                    });
                }
            }
        });
        let segmented = div()
            .when(inherited.is_some(), |s| s.opacity(0.6))
            .child(segmented);

        let rows = shown.lighting.map(|lighting| {
            let fields = fields_for(lighting.effect);
            let row = |label: &'static str, control: AnyElement| {
                div()
                    .h(px(32.))
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .w(px(140.))
                            .flex_none()
                            .text_size(px(13.))
                            .when(inherited.is_some(), |l| l.text_color(p.muted_text))
                            .child(label),
                    )
                    .child(control)
            };
            // Data, not a theme colour.
            let preview = || {
                let [r, g, b] = lighting.rgb;
                div()
                    .size(px(20.))
                    .flex_none()
                    .rounded(px(4.))
                    .border_1()
                    .border_color(p.border)
                    .bg(rgb(u32::from_be_bytes([0, r, g, b])))
            };
            // A control in a box of its own width, named after its zone.
            let boxed = |what: &str, width: f32| {
                let id = SharedString::from(format!("{what}-{key}"));
                div().id(id).test_support().flex_none().w(px(width))
            };
            let colour = fields.colour.then(|| {
                let control = match inherited {
                    Some(_) => div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(preview())
                        .child(mono(hex_text(lighting.rgb))),
                    None => {
                        let presets = PRESETS.iter().enumerate().map(|(ix, &rgb)| {
                            let id = SharedString::from(format!("preset-{key}-{ix}"));
                            let key = key.to_owned();
                            let swatch = Swatch::new(id.clone(), rgb).small();
                            // A disabled profile takes no click.
                            swatch.when(!read_only, |swatch| {
                                swatch.on_click(cx.listener(move |page, _, window, cx| {
                                    page.pick_colour(&key, rgb, window, cx)
                                }))
                            })
                        });
                        // The kit's picker has no disabled state.
                        let swatch = match read_only {
                            true => preview().into_any_element(),
                            false => div()
                                .id(SharedString::from(format!("picker-{key}")))
                                .test_support()
                                .flex_none()
                                .child(ColourPicker::new(
                                    &zone.colour,
                                    PRESETS.map(hsla_of).to_vec(),
                                ))
                                .into_any_element(),
                        };
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(swatch)
                            .child(
                                boxed("hex", 82.)
                                    .child(NumberField::new(&zone.hex).disabled(read_only)),
                            )
                            .child(div().flex().gap(px(4.)).pl(px(4.)).children(presets))
                    }
                };
                row("Colour", control.into_any_element())
            });
            let period = fields.period.then(|| {
                let control = match inherited {
                    Some(_) => mono(format!("{} ms", lighting.period_ms)).into_any_element(),
                    None => boxed("period", 102.)
                        .child(
                            NumberField::new(&zone.period)
                                .unit("ms")
                                .right()
                                .disabled(read_only),
                        )
                        .into_any_element(),
                };
                row("Period", control)
            });
            let brightness = fields.brightness.then(|| {
                let control = match inherited {
                    Some(_) => mono(format!("{} %", lighting.brightness)).into_any_element(),
                    None => {
                        // The thumb's value, which runs ahead of the profile's while dragged.
                        let value = zone.brightness.read(cx).value().end().round();
                        // A 180 rail, 12 and the value.
                        boxed("brightness", 232.)
                            .child(
                                Slider::new(&zone.brightness)
                                    .value_text(format!("{value} %"))
                                    .disabled(read_only),
                            )
                            .into_any_element()
                    }
                };
                row("Brightness", control)
            });
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .children(colour)
                .children(period)
                .children(brightness)
        });

        let card = Card::new()
            .title(SharedString::from(zone_title(key).to_owned()))
            .header_suffix(header)
            .child(segmented)
            .children(rows)
            // Its bytes aren't known, so the daemon stores it and sends nothing.
            .children(
                (shown
                    .lighting
                    .is_some_and(|l| l.effect == Effect::Breathing))
                .then(|| {
                    div()
                        .text_size(px(12.))
                        .text_color(p.muted_text)
                        .child("Breathing isn't available on the mouse yet.")
                }),
            );
        let id = SharedString::from(format!("zone-{key}"));
        Some(
            div()
                .id(id)
                .test_support()
                .flex_none()
                .child(card)
                .into_any_element(),
        )
    }
}

impl Render for LightingPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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
        let broken = read_only_banner(state, profile).map(IntoElement::into_any_element);
        let hint = asleep_hint(device, may, cx);

        let actions = vec![save_button(may, &self.session, profile).into_any_element()];
        let header = page_header("Lighting", line, actions, cx);
        let muted = cx.palette().muted_text;
        let banners = self.banners(cx);
        let off = self.off(cx);
        let drawing = self.drawing(cx).map(|drawing| {
            div()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .flex()
                .flex_col()
                .justify_center()
                .gap(px(8.))
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .max_h(px(520.))
                        .child(drawing.element(|_, _, _| {})),
                )
                .child(
                    div()
                        .flex_none()
                        .text_center()
                        .text_size(px(13.))
                        .line_height(px(18.))
                        .text_color(muted)
                        .child("Lighting off saves battery."),
                )
        });
        let keys: Vec<String> = self.zones.keys().cloned().collect();
        let cards: Vec<AnyElement> = keys
            .iter()
            .filter_map(|key| self.card(key, may.read_only, cx))
            .collect();
        let cards_id = match off {
            true => "lighting-cards-dimmed",
            false => "lighting-cards",
        };
        let cards = div()
            .id("lighting-scroll")
            .flex_1()
            // A colour row doesn't fit in less.
            .min_w(px(466.))
            .min_h_0()
            .overflow_y_scroll()
            .child(
                div()
                    .id(cards_id)
                    .test_support()
                    .flex()
                    .flex_col()
                    .gap(px(20.))
                    // A read-only body is dimmed as a whole.
                    .when(off && !may.read_only, |cards| cards.opacity(0.5))
                    .children(cards),
            );
        let body = div()
            .flex_1()
            .min_h_0()
            .flex()
            .gap(px(20.))
            .children(drawing)
            .child(cards);
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(header)
            .children(hint)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .gap(px(16.))
                    .p(px(16.))
                    .children(broken)
                    .children(banners)
                    .child(read_only_body(body, may.read_only)),
            )
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        AnyWindowHandle, AppContext as _, Bounds, ElementId, Modifiers, MouseButton, Pixels,
        TestAppContext, VisualTestContext, point, px,
    };
    use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};

    // Not `super::*`: the module's `gpui_kit::*` would shadow `#[test]`.
    use crate::fake::FakeDaemon;
    use crate::model::{Opening, ProfileId, View, model_key};
    use crate::pages::testing::{self, click, press, sent, type_over};
    use crate::protocol::{
        Edit, Effect, Envelope, Inbound, MouseSetting, Request, RequestError, ZoneLighting,
    };

    fn open(
        cx: &mut TestAppContext,
    ) -> (
        AnyWindowHandle,
        UnboundedReceiver<Envelope>,
        UnboundedSender<Inbound>,
    ) {
        let opening = Opening {
            view: View::Lighting,
            ..Default::default()
        };
        testing::open(opening, cx)
    }

    /// Reports what `request` would change.
    fn report(request: Request, daemon: &UnboundedSender<Inbound>, cx: &mut TestAppContext) {
        let mut other = FakeDaemon::seeded();
        for message in other.handle(request) {
            if let Inbound::Update(_) = message {
                daemon.send(message).unwrap();
            }
        }
        cx.run_until_parked();
    }

    fn id(id: &str) -> ProfileId {
        ProfileId::new(id).unwrap()
    }

    fn change(settings: Vec<MouseSetting>) -> Edit {
        Edit::SetMouse {
            profile: id("shooter"),
            mouse: model_key("G502 LIGHTSPEED"),
            settings,
        }
    }

    fn set(setting: MouseSetting) -> Request {
        Request::Edit(change(vec![setting]))
    }

    fn zone(zone: &str, effect: Effect, rgb: [u8; 3], period_ms: u16, brightness: u8) -> Request {
        let lighting = ZoneLighting {
            effect,
            rgb,
            period_ms,
            brightness,
        };
        set(MouseSetting::Lighting {
            zone: zone.into(),
            lighting: Some(lighting),
        })
    }

    /// The logo as Shooter sets it, at another brightness.
    fn logo(brightness: u8) -> Request {
        zone(
            "logo",
            Effect::Breathing,
            [0xFF, 0x6B, 0x6B],
            4000,
            brightness,
        )
    }

    fn segment(zone: &'static str, label: &'static str) -> ElementId {
        ElementId::NamedChild(Arc::new(zone.into()), label.into())
    }

    fn click_segment(
        window: AnyWindowHandle,
        zone: &'static str,
        label: &'static str,
        cx: &mut TestAppContext,
    ) {
        cx.update_window(window, |_, window, cx| {
            window.click(segment(zone, label), cx)
        })
        .unwrap();
        cx.run_until_parked();
    }

    fn shows(window: AnyWindowHandle, id: &'static str, cx: &mut TestAppContext) -> bool {
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.try_find(id).is_some()
        })
        .unwrap()
    }

    /// The logo's brightness rail.
    fn rail(window: AnyWindowHandle, cx: &mut TestAppContext) -> Bounds<Pixels> {
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window
                .within("brightness-logo")
                .find("slider-bar-container")
                .bounds()
        })
        .unwrap()
    }

    #[gpui_kit::test]
    fn slider_sends_on_release_only(cx: &mut TestAppContext) {
        let (window, mut requests, _daemon) = open(cx);
        let rail = rail(window, cx);
        let at = |x| point(x, rail.center().y);
        // Pressed a fifth along, dragged off the left end.
        cx.update_window(window, |_, window, cx| {
            let from = at(rail.left() + rail.size.width * 0.2);
            window.drag(from, at(rail.left() - px(20.)), cx)
        })
        .unwrap();
        cx.run_until_parked();
        assert_eq!(sent(&mut requests), [logo(1)]);
    }

    /// An automatic switch in the middle of a drag or of typing doesn't move the edit.
    #[gpui_kit::test]
    fn an_edit_stays_with_its_profile(cx: &mut TestAppContext) {
        let (window, mut requests, daemon) = open(cx);
        let rail = rail(window, cx);
        let at = point(rail.left() + rail.size.width * 0.5, rail.center().y);
        let mut visual = VisualTestContext::from_window(window, cx);
        visual.simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
        report(Request::UseProfile(id("racing")), &daemon, cx);
        assert_eq!(sent(&mut requests), [], "not while dragging");
        let mut visual = VisualTestContext::from_window(window, cx);
        visual.simulate_mouse_up(at, MouseButton::Left, Modifiers::default());
        cx.run_until_parked();
        assert_eq!(sent(&mut requests), [logo(50)]);
        testing::answer_all(&daemon, 1, cx);

        report(Request::UseProfile(id("shooter")), &daemon, cx);
        click(window, "hex-logo", cx);
        type_over(window, "00ff00", cx);
        report(Request::UseProfile(id("racing")), &daemon, cx);
        assert_eq!(sent(&mut requests), [], "never per keystroke");
        press(window, "enter", cx);
        let green = zone("logo", Effect::Breathing, [0, 255, 0], 4000, 80);
        assert_eq!(sent(&mut requests), [green]);
    }

    /// Pressing the rail sends what was typed, which must not pull the thumb from under the
    /// pointer.
    #[gpui_kit::test]
    fn a_drag_builds_on_what_was_typed(cx: &mut TestAppContext) {
        let (window, mut requests, _daemon) = open(cx);
        click(window, "period-logo", cx);
        type_over(window, "900", cx);
        let rail = rail(window, cx);
        let y = rail.center().y;
        let mut visual = VisualTestContext::from_window(window, cx);
        let at = point(rail.left() + rail.size.width * 0.5, y);
        visual.simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
        // Focus listeners run with the next frame.
        cx.update_window(window, |_, window, cx| window.render_frame(cx))
            .unwrap();
        cx.run_until_parked();
        let typed = zone("logo", Effect::Breathing, [0xFF, 0x6B, 0x6B], 900, 80);
        assert_eq!(sent(&mut requests), [typed]);
        let mut visual = VisualTestContext::from_window(window, cx);
        visual.simulate_mouse_up(at, MouseButton::Left, Modifiers::default());
        cx.run_until_parked();
        let both = zone("logo", Effect::Breathing, [0xFF, 0x6B, 0x6B], 900, 50);
        assert_eq!(sent(&mut requests), [both]);
    }

    /// Opens the logo's colour picker, on its sliders if `sliders`.
    fn open_picker(window: AnyWindowHandle, sliders: bool, cx: &mut TestAppContext) {
        click(window, "picker-logo", cx);
        if sliders {
            cx.update_window(window, |_, window, cx| {
                window.render_frame(cx);
                window.within("mode").click(1usize, cx);
            })
            .unwrap();
            cx.run_until_parked();
        }
    }

    /// The kit's palette swatches have no test ids; its hex field takes the same path.
    #[gpui_kit::test]
    fn a_picked_colour_goes_out(cx: &mut TestAppContext) {
        let (window, mut requests, _daemon) = open(cx);
        open_picker(window, false, cx);
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.within("popover").click("input-state", cx);
        })
        .unwrap();
        cx.run_until_parked();
        type_over(window, "#7AA2F7", cx);
        assert_eq!(sent(&mut requests), [], "never per keystroke");
        press(window, "enter", cx);
        let blue = zone("logo", Effect::Breathing, [0x7A, 0xA2, 0xF7], 4000, 80);
        assert_eq!(sent(&mut requests), [blue]);
    }

    #[gpui_kit::test]
    fn picker_sliders_send_on_release_only(cx: &mut TestAppContext) {
        let (window, mut requests, _daemon) = open(cx);
        open_picker(window, true, cx);
        let hue = cx
            .update_window(window, |_, window, cx| {
                window.render_frame(cx);
                window.within("popover").find_all("slider-bar-container")[0].bounds()
            })
            .unwrap();
        let at = |f: f32| point(hue.left() + hue.size.width * f, hue.center().y);
        let mut visual = VisualTestContext::from_window(window, cx);
        visual.simulate_mouse_down(at(0.3), MouseButton::Left, Modifiers::default());
        visual.simulate_mouse_move(at(0.6), MouseButton::Left, Modifiers::default());
        cx.run_until_parked();
        assert_eq!(sent(&mut requests), [], "not while dragging");
        let mut visual = VisualTestContext::from_window(window, cx);
        visual.simulate_mouse_up(at(0.6), MouseButton::Left, Modifiers::default());
        cx.run_until_parked();
        let sent = sent(&mut requests);
        assert_eq!(sent.len(), 1, "{sent:?}");
    }

    #[gpui_kit::test]
    fn typed_values_are_checked(cx: &mut TestAppContext) {
        let (window, mut requests, _daemon) = open(cx);
        click(window, "hex-logo", cx);
        type_over(window, "#GG0000", cx);
        press(window, "enter", cx);
        assert_eq!(sent(&mut requests), []);

        click(window, "period-logo", cx);
        type_over(window, "1", cx);
        press(window, "enter", cx);
        let held = zone("logo", Effect::Breathing, [0xFF, 0x6B, 0x6B], 500, 80);
        assert_eq!(sent(&mut requests), [held]);
    }

    /// What was typed goes out before a click, and the click builds on it.
    #[gpui_kit::test]
    fn a_click_builds_on_what_was_typed(cx: &mut TestAppContext) {
        let (window, mut requests, _daemon) = open(cx);
        click(window, "period-logo", cx);
        type_over(window, "900", cx);
        click(window, "preset-logo-1", cx);
        let typed = zone("logo", Effect::Breathing, [0xFF, 0x6B, 0x6B], 900, 80);
        let blue = zone("logo", Effect::Breathing, [0x7A, 0xA2, 0xF7], 900, 80);
        assert_eq!(sent(&mut requests), [typed, blue]);
        click_segment(window, "effect-logo", "Fixed", cx);
        let fixed = zone("logo", Effect::Fixed, [0x7A, 0xA2, 0xF7], 900, 80);
        assert_eq!(sent(&mut requests), [fixed]);
    }

    /// The daemon's answer takes the card back to what it holds, here without the change.
    #[gpui_kit::test]
    fn a_refused_change_is_taken_back(cx: &mut TestAppContext) {
        let (window, mut requests, daemon) = open(cx);
        click_segment(window, "effect-logo", "Fixed", cx);
        assert!(!shows(window, "period-logo", cx));
        let refused = RequestError {
            message: "no".into(),
            code: None,
        };
        let id = requests.try_recv().unwrap().id;
        let result = Err(refused);
        daemon.send(Inbound::Reply { id, result }).unwrap();
        cx.run_until_parked();
        assert!(shows(window, "period-logo", cx));
    }

    #[gpui_kit::test]
    fn inherited_zone_is_dimmed_with_override_link(cx: &mut TestAppContext) {
        let (window, mut requests, _daemon) = open(cx);
        assert!(!shows(window, "override-logo", cx));
        assert!(!shows(window, "period-primary", cx));
        // Its effects take no clicks.
        click_segment(window, "effect-primary", "Off", cx);
        assert_eq!(sent(&mut requests), []);
        click(window, "override-primary", cx);
        let same = zone("primary", Effect::Cycle, [0; 3], 10_000, 50);
        assert_eq!(sent(&mut requests), [same]);
    }

    #[gpui_kit::test]
    fn locked_elsewhere_shows_the_banner(cx: &mut TestAppContext) {
        let (window, mut requests, daemon) = open(cx);
        assert!(!shows(window, "lighting-unlock", cx));
        let lock = Edit::SetLightingLock {
            profile: Some(id("racing")),
        };
        report(Request::Edit(lock), &daemon, cx);
        assert!(shows(window, "lighting-unlock", cx));
        // The cards still edit this profile.
        click_segment(window, "effect-logo", "Fixed", cx);
        let fixed = zone("logo", Effect::Fixed, [0xFF, 0x6B, 0x6B], 4000, 80);
        assert_eq!(sent(&mut requests), [fixed]);
        click(window, "lighting-unlock", cx);
        let unlock = Edit::SetLightingLock { profile: None };
        assert_eq!(sent(&mut requests), [Request::Edit(unlock)]);
    }

    /// A second change while the first is out builds on the first, whatever news comes between.
    #[gpui_kit::test]
    fn news_between_two_changes_does_not_take_one_back(cx: &mut TestAppContext) {
        let (window, mut requests, daemon) = open(cx);
        click_segment(window, "effect-logo", "Fixed", cx);
        let first = requests.try_recv().unwrap();
        click(window, "preset-logo-1", cx);
        sent(&mut requests);
        // The daemon's state after the first change only, then its answer.
        report(first.request, &daemon, cx);
        let result = Ok(crate::protocol::Reply::Done);
        let id = first.id;
        daemon.send(Inbound::Reply { id, result }).unwrap();
        cx.run_until_parked();
        click_segment(window, "effect-logo", "Breathing", cx);
        // Still the second change's colour.
        let third = zone("logo", Effect::Breathing, [0x7A, 0xA2, 0xF7], 4000, 80);
        assert_eq!(sent(&mut requests), [third]);
    }

    #[gpui_kit::test]
    fn disabled_lighting_dims_the_cards(cx: &mut TestAppContext) {
        let (window, mut requests, daemon) = open(cx);
        assert!(shows(window, "lighting-cards", cx));
        assert!(!shows(window, "lighting-enable", cx));
        let off = change(vec![MouseSetting::LightingOff(Some(true))]);
        report(Request::Edit(off), &daemon, cx);
        assert!(shows(window, "lighting-cards-dimmed", cx));
        click(window, "lighting-enable", cx);
        let on = set(MouseSetting::LightingOff(Some(false)));
        assert_eq!(sent(&mut requests), [on]);
    }
}
