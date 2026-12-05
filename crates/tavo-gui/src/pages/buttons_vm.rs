//! The Buttons page's pure parts: names, labels, callouts, choices and what a reset does.

use tavo_core::config::{
    ButtonAction, DpiAction, KeyCombo, MouseButton, ProfileAction, ResolvedMouse, Sourced, Tilt,
    combo_text, media_name, parse_media,
};

use crate::diagram::Callout;
use crate::model::{ProfileId, ProfileSummary, name_of, profile_labels};
use crate::protocol::{MouseSetting, ProfileDetail, Profiles};

/// The G-keys the drawing has.
const BUTTONS: u8 = 11;

/// Media keys by their file name, as the window calls them.
pub(super) const MEDIA: [(&str, &str); 7] = [
    ("play_pause", "Play/pause"),
    ("next", "Next track"),
    ("previous", "Previous track"),
    ("stop", "Stop"),
    ("mute", "Mute"),
    ("volume_up", "Volume up"),
    ("volume_down", "Volume down"),
];

pub fn button_title(button: u8) -> &'static str {
    match button {
        1 => "G1, left click",
        2 => "G2, right click",
        3 => "G3, middle click",
        4 => "G4, back",
        5 => "G5, forward",
        6 => "G6, sniper button",
        7 => "G7, DPI down",
        8 => "G8, DPI up",
        9 => "G9, profile cycle",
        // As the drawing and the factory bindings have the tilts.
        10 => "G10, scroll right",
        11 => "G11, scroll left",
        _ => "Button",
    }
}

/// `ctrl+page_up` as "Ctrl+Page up".
fn key_label(combo: &KeyCombo) -> String {
    let words = combo_text(combo);
    let parts = words.split('+').map(|part| {
        let part = part.replace('_', " ");
        let mut chars = part.chars();
        let first = chars.next().map(|c| c.to_ascii_uppercase());
        first.into_iter().chain(chars).collect::<String>()
    });
    parts.collect::<Vec<_>>().join("+")
}

/// What an action does, in a few words. `shift_dpi` is the DPI a DPI-shift button holds.
pub fn binding_label(action: &ButtonAction, shift_dpi: Option<u16>) -> String {
    match action {
        ButtonAction::Off => "Off".into(),
        ButtonAction::Mouse(button) => match button {
            MouseButton::Left => "Left click",
            MouseButton::Right => "Right click",
            MouseButton::Middle => "Middle click",
            MouseButton::Back => "Back",
            MouseButton::Forward => "Forward",
        }
        .into(),
        ButtonAction::Key(combo) => key_label(combo),
        ButtonAction::Media(media) => {
            let name = media_name(*media);
            let known = MEDIA.iter().find(|(file, _)| name == Some(*file));
            known.map_or_else(
                || format!("Media 0x{:04x}", media.0),
                |(_, label)| label.to_string(),
            )
        }
        ButtonAction::Dpi(dpi) => match dpi {
            DpiAction::Shift => match shift_dpi {
                Some(value) => format!("DPI shift ({value})"),
                None => "DPI shift".into(),
            },
            DpiAction::Next => "DPI up".into(),
            DpiAction::Previous => "DPI down".into(),
            DpiAction::Cycle => "DPI cycle".into(),
            DpiAction::Default => "Default DPI".into(),
        },
        ButtonAction::Profile(profile) => match profile {
            ProfileAction::Cycle => "Next profile".into(),
            ProfileAction::Previous => "Previous profile".into(),
            ProfileAction::Select(id) => format!("Profile \"{id}\""),
        },
        ButtonAction::Macro(name) => format!("Macro \"{name}\""),
        ButtonAction::Stop(name) => format!("Stop \"{name}\""),
        ButtonAction::Tilt(Tilt::Left) => "Scroll left".into(),
        ButtonAction::Tilt(Tilt::Right) => "Scroll right".into(),
        ButtonAction::GShift => "G-Shift".into(),
    }
}

/// The button's entry in a layer's own set, if it has one.
fn own(m: &ResolvedMouse, button: u8, gshift: bool) -> Option<&Sourced<ButtonAction>> {
    let set = if gshift { &m.gshift } else { &m.buttons };
    set.get(&format!("g{button}"))
}

/// What a button does in a layer: G-Shift shows its overrides over the base set.
pub fn binding(m: &ResolvedMouse, button: u8, gshift: bool) -> Option<&Sourced<ButtonAction>> {
    own(m, button, gshift).or_else(|| own(m, button, false))
}

/// Whether the shown profile sets the layer's binding, or the DPI its DPI-shift button holds.
pub fn set_here(detail: &ProfileDetail, mouse: &str, button: u8, gshift: bool) -> bool {
    let id = &detail.reply.resolved.profile;
    let Some(m) = detail.reply.resolved.mice.get(mouse) else {
        return false;
    };
    let shift_here = m.shift.as_ref().is_some_and(|shift| shift.from == *id);
    own(m, button, gshift).is_some_and(|bound| {
        bound.from == *id || (shift_here && bound.value == ButtonAction::Dpi(DpiAction::Shift))
    })
}

/// The drawing's callouts for a layer. `mouse` is the model key.
pub fn callouts(detail: &ProfileDetail, mouse: &str, gshift: bool) -> Vec<Callout> {
    let m = detail.reply.resolved.mice.get(mouse);
    let routes = detail.reply.routes.get(mouse);
    (1..=BUTTONS)
        .map(|button| {
            let bound = m.and_then(|m| binding(m, button, gshift));
            let shift = m.and_then(|m| m.shift.as_ref()).map(|s| s.value);
            let label = bound.map_or_else(
                || "Unchanged".into(),
                |bound| binding_label(&bound.value, shift),
            );
            let overridden = m.is_some_and(|m| gshift && own(m, button, true).is_some());
            let layer = if overridden { "gshift." } else { "" };
            let route = routes.and_then(|r| r.get(&format!("{layer}g{button}")));
            Callout {
                button,
                label: label.into(),
                tag: route.copied(),
                set_here: set_here(detail, mouse, button, gshift),
            }
        })
        .collect()
}

/// What the action select offers: every kind of `ButtonAction`, DPI shift apart from the other
/// DPI actions since its parameter is a value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Mouse,
    Key,
    Media,
    Macro,
    Stop,
    Dpi,
    DpiShift,
    Tilt,
    Profile,
    GShift,
    Off,
}

impl Kind {
    pub const ALL: [Kind; 11] = [
        Kind::Mouse,
        Kind::Key,
        Kind::Media,
        Kind::Macro,
        Kind::Stop,
        Kind::Dpi,
        Kind::DpiShift,
        Kind::Tilt,
        Kind::Profile,
        Kind::GShift,
        Kind::Off,
    ];

    pub fn of(action: &ButtonAction) -> Kind {
        match action {
            ButtonAction::Off => Kind::Off,
            ButtonAction::Mouse(_) => Kind::Mouse,
            ButtonAction::Key(_) => Kind::Key,
            ButtonAction::Media(_) => Kind::Media,
            ButtonAction::Dpi(DpiAction::Shift) => Kind::DpiShift,
            ButtonAction::Dpi(_) => Kind::Dpi,
            ButtonAction::Profile(_) => Kind::Profile,
            ButtonAction::Macro(_) => Kind::Macro,
            ButtonAction::Stop(_) => Kind::Stop,
            ButtonAction::Tilt(_) => Kind::Tilt,
            ButtonAction::GShift => Kind::GShift,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Kind::Mouse => "Mouse button",
            Kind::Key => "Key",
            Kind::Media => "Media key",
            Kind::Macro => "Macro",
            Kind::Stop => "Stop macro",
            Kind::Dpi => "DPI",
            Kind::DpiShift => "DPI shift",
            Kind::Tilt => "Scroll",
            Kind::Profile => "Profile",
            Kind::GShift => "G-Shift",
            Kind::Off => "Off",
        }
    }

    /// The label of the parameter's row; `None` for a kind without one.
    pub fn parameter(self) -> Option<&'static str> {
        match self {
            Kind::Mouse => Some("Button"),
            Kind::Key => Some("Key"),
            Kind::Media => Some("Media key"),
            Kind::Macro | Kind::Stop => Some("Macro"),
            Kind::Dpi => Some("Change"),
            Kind::DpiShift => Some("DPI while held"),
            Kind::Tilt => Some("Direction"),
            Kind::Profile => Some("Profile"),
            Kind::GShift | Kind::Off => None,
        }
    }
}

/// The macros the profile can run: its own and the inherited ones.
fn macro_names(detail: &ProfileDetail) -> impl Iterator<Item = &String> {
    detail.reply.resolved.macros.keys()
}

/// The actions of a kind, as the parameter select names them. The first is what picking the kind
/// binds. A key has none: it is typed.
pub fn choices(
    kind: Kind,
    detail: &ProfileDetail,
    profiles: &[ProfileSummary],
) -> Vec<(String, ButtonAction)> {
    use ButtonAction as A;
    let named = |actions: Vec<ButtonAction>| {
        let labelled = actions.into_iter().map(|a| (binding_label(&a, None), a));
        labelled.collect::<Vec<_>>()
    };
    let by_macro = |action: fn(String) -> ButtonAction| {
        let names = macro_names(detail).map(|name| (name.clone(), action(name.clone())));
        names.collect()
    };
    match kind {
        Kind::Key => Vec::new(),
        Kind::Off => named(vec![A::Off]),
        Kind::GShift => named(vec![A::GShift]),
        Kind::DpiShift => named(vec![A::Dpi(DpiAction::Shift)]),
        Kind::Mouse => named(
            (1..=5)
                .filter_map(MouseButton::from_number)
                .map(A::Mouse)
                .collect(),
        ),
        Kind::Media => {
            let keys = MEDIA.iter().filter_map(|(file, _)| parse_media(file).ok());
            named(keys.map(A::Media).collect())
        }
        Kind::Dpi => {
            use DpiAction::{Cycle, Default, Next, Previous};
            named([Next, Previous, Cycle, Default].map(A::Dpi).into())
        }
        Kind::Tilt => named([Tilt::Left, Tilt::Right].map(A::Tilt).into()),
        Kind::Macro => by_macro(A::Macro),
        Kind::Stop => by_macro(A::Stop),
        Kind::Profile => {
            let steps = [ProfileAction::Cycle, ProfileAction::Previous];
            let mut choices = named(steps.map(A::Profile).into());
            let by_name = profile_labels(profiles).into_iter();
            choices.extend(by_name.map(|(id, name)| (name, A::Profile(ProfileAction::Select(id)))));
            choices
        }
    }
}

/// Removes what [`set_here`] found: the layer's binding, and the DPI-shift value with it.
pub fn reset_settings(
    detail: &ProfileDetail,
    mouse: &str,
    button: u8,
    gshift: bool,
) -> Vec<MouseSetting> {
    let mut settings = vec![MouseSetting::Button {
        button,
        gshift,
        action: None,
    }];
    let id = &detail.reply.resolved.profile;
    let m = detail.reply.resolved.mice.get(mouse);
    let holds_shift = m.is_some_and(|m| {
        own(m, button, gshift).is_some_and(|b| b.value == ButtonAction::Dpi(DpiAction::Shift))
            && m.shift.as_ref().is_some_and(|shift| shift.from == *id)
    });
    if holds_shift {
        settings.push(MouseSetting::Shift(None));
    }
    settings
}

/// "Reset to inherited (Games: DPI shift 800)": what the button does after
/// [`reset_settings`]. `None` when there is nothing to reset, and for `default`, which has no
/// parent.
pub fn reset_label(
    profiles: &Profiles,
    id: &ProfileId,
    mouse: &str,
    button: u8,
    gshift: bool,
) -> Option<String> {
    let detail = profiles.details.get(id)?;
    if *id == ProfileId::default_id() || !set_here(detail, mouse, button, gshift) {
        return None;
    }
    let parent = profiles.list.iter().find(|p| p.id == *id)?.parent.clone();
    let parent = profiles
        .details
        .get(&parent.unwrap_or_else(ProfileId::default_id))?;
    let parent = parent.reply.resolved.mice.get(mouse);
    let here = detail.reply.resolved.mice.get(mouse)?;
    let inherited = parent.and_then(|m| own(m, button, gshift));
    // A G-Shift override with nothing above it falls back to this profile's base binding.
    let base = || own(here, button, false).filter(|_| gshift);
    let after = inherited
        .map(|b| (b, false))
        .or_else(|| base().map(|b| (b, true)));
    let Some((bound, is_base)) = after else {
        return Some("Reset to inherited (unchanged)".into());
    };
    let shift_reset =
        reset_settings(detail, mouse, button, gshift).contains(&MouseSetting::Shift(None));
    let shift = match shift_reset {
        true => parent.and_then(|m| m.shift.as_ref()),
        false => here.shift.as_ref(),
    };
    let what = match (&bound.value, shift) {
        (ButtonAction::Dpi(DpiAction::Shift), Some(shift)) => format!("DPI shift {}", shift.value),
        (action, _) => binding_label(action, None),
    };
    let from = match is_base {
        true => "Base".to_string(),
        false => name_of(&profiles.list, &bound.from),
    };
    Some(format!("Reset to inherited ({from}: {what})"))
}

/// A typed DPI as the nearest the mouse can do; `None` for anything that isn't a number.
pub fn snap_dpi(text: &str, values: &[u16]) -> Option<u16> {
    let typed: u32 = text.trim().parse().ok()?;
    let nearest = values.iter().min_by_key(|&&v| u32::from(v).abs_diff(typed));
    nearest.copied()
}

#[cfg(test)]
mod tests {
    use tavo_core::config::{
        ButtonAction, DpiAction, MacroDef, MouseButton, Route, Tilt, parse_combo,
    };

    use super::*;
    use crate::fake::FakeDaemon;
    use crate::model::{ProfileId, model_key};
    use crate::protocol::{Inbound, MouseSetting, Profiles, Update};

    fn id(s: &str) -> ProfileId {
        ProfileId::new(s).unwrap()
    }

    fn mouse() -> String {
        model_key("G502 LIGHTSPEED")
    }

    fn profiles(daemon: &FakeDaemon) -> Profiles {
        daemon
            .snapshot()
            .into_iter()
            .find_map(|m| match m {
                Inbound::Update(Update::Profiles(p)) => Some(*p),
                _ => None,
            })
            .expect("a profiles update")
    }

    fn callout(callouts: &[crate::diagram::Callout], button: u8) -> &crate::diagram::Callout {
        callouts.iter().find(|c| c.button == button).unwrap()
    }

    #[test]
    fn labels_match_the_design() {
        use ButtonAction as A;
        let label = |a: A| binding_label(&a, None);
        assert_eq!(
            binding_label(&A::Dpi(DpiAction::Shift), Some(400)),
            "DPI shift (400)"
        );
        assert_eq!(label(A::Dpi(DpiAction::Next)), "DPI up");
        assert_eq!(label(A::Dpi(DpiAction::Previous)), "DPI down");
        assert_eq!(
            label(A::Macro("Reload burst".into())),
            "Macro \"Reload burst\""
        );
        assert_eq!(label(A::Mouse(MouseButton::Back)), "Back");
        assert_eq!(label(A::Tilt(Tilt::Right)), "Scroll right");
        assert_eq!(label(A::Off), "Off");
        assert_eq!(
            label(A::Key(parse_combo("ctrl+page_up").unwrap())),
            "Ctrl+Page up"
        );
        assert_eq!(button_title(6), "G6, sniper button");

        // An unset button.
        let mut daemon = FakeDaemon::seeded();
        let default = daemon.profiles.get_mut(&ProfileId::default_id()).unwrap();
        default.mice.get_mut(&mouse()).unwrap().buttons.remove("g4");
        let all = profiles(&daemon);
        let callouts = callouts(&all.details[&id("shooter")], &mouse(), false);
        assert_eq!(callout(&callouts, 4).label, "Unchanged");
        assert_eq!(callout(&callouts, 4).tag, None);
    }

    #[test]
    fn callouts_carry_routes() {
        let all = profiles(&FakeDaemon::seeded());
        let callouts = callouts(&all.details[&id("shooter")], &mouse(), false);
        assert_eq!(callouts.len(), 11);
        let (six, nine) = (callout(&callouts, 6), callout(&callouts, 9));
        assert_eq!(nine.tag, Some(Route::Software));
        assert_eq!(six.tag, Some(Route::Native));
        assert!(six.set_here && nine.set_here);
        assert!(!callout(&callouts, 1).set_here);
        assert_eq!(six.label, "DPI shift (400)");
        assert_eq!(nine.label, "Macro \"Reload burst\"");
    }

    #[test]
    fn gshift_shows_overrides_over_base() {
        let mut daemon = FakeDaemon::seeded();
        let shooter = daemon.profiles.get_mut(&id("shooter")).unwrap();
        let own = shooter.mice.get_mut(&mouse()).unwrap();
        own.gshift.insert("g4".into(), ButtonAction::Off);
        let all = profiles(&daemon);
        let callouts = callouts(&all.details[&id("shooter")], &mouse(), true);
        assert_eq!(callouts.len(), 11);
        let four = callout(&callouts, 4);
        assert_eq!((&*four.label, four.set_here), ("Off", true));
        // Base shows through, as not set in this layer.
        let nine = callout(&callouts, 9);
        assert_eq!(&*nine.label, "Macro \"Reload burst\"");
        assert!(!nine.set_here);
        assert_eq!(&*callout(&callouts, 5).label, "Forward");
    }

    #[test]
    fn macro_choices_are_the_profiles_resolved_macros() {
        let mut daemon = FakeDaemon::seeded();
        let racing = daemon.profiles.get_mut(&id("racing")).unwrap();
        let def = MacroDef::Once { steps: vec![] };
        racing.macros.insert("Pit stop".into(), def);
        let all = profiles(&daemon);
        let offered = |profile: &str| {
            choices(Kind::Macro, &all.details[&id(profile)], &all.list)
                .into_iter()
                .map(|(_, action)| match action {
                    ButtonAction::Macro(name) => name,
                    other => panic!("{other:?}"),
                })
                .collect::<Vec<_>>()
        };
        assert!(offered("racing").contains(&"Pit stop".to_string()));
        assert!(!offered("shooter").contains(&"Pit stop".to_string()));
        assert_eq!(offered("shooter").len(), 5);
    }

    #[test]
    fn reset_names_what_the_parent_gives() {
        let all = profiles(&FakeDaemon::seeded());
        let line = |profile, button| reset_label(&all, &id(profile), &mouse(), button, false);
        assert_eq!(
            line("shooter", 6).as_deref(),
            Some("Reset to inherited (Games: DPI shift 800)")
        );
        assert_eq!(
            line("shooter", 9).as_deref(),
            Some("Reset to inherited (unchanged)")
        );
        // Not set here, and nothing to inherit from.
        assert_eq!(line("shooter", 4), None);
        assert_eq!(line("default", 4), None);
        let reset = reset_settings(&all.details[&id("shooter")], &mouse(), 6, false);
        let button = MouseSetting::Button {
            button: 6,
            gshift: false,
            action: None,
        };
        assert_eq!(reset, [button, MouseSetting::Shift(None)]);
    }

    #[test]
    fn typed_values_are_snapped_or_dropped() {
        let values = [400, 800, 1600];
        let snap = |text| snap_dpi(text, &values);
        assert_eq!(snap("1000"), Some(800));
        assert_eq!(snap(" 1300 "), Some(1600));
        assert_eq!(snap("0"), Some(400));
        assert_eq!(snap("99999"), Some(1600));
        for bad in ["", "12a", "-1"] {
            assert_eq!(snap(bad), None, "{bad:?}");
        }
        assert_eq!(snap_dpi("800", &[]), None);
    }
}
