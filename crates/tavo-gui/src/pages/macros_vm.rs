//! What the Macros page shows and which changes it makes, as pure functions.

use super::buttons_vm::{MEDIA, binding_label};
use crate::model::{
    ButtonAction, KeyCombo, MacroDef, Media, MouseButton, ProfileId, Route, Step, button_number,
    combo_text, name_of, parse_combo, parse_media,
};
use crate::protocol::Profiles;

/// A macro's repeat mode as the page names it. `Text` is a once macro of text steps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    NoRepeat,
    WhileHeld,
    Toggle,
    Sequence,
    Text,
}

/// One macro: a name in the profile that defines it.
#[derive(Clone, Debug, PartialEq)]
pub struct MacroRow {
    pub name: String,
    pub home: ProfileId,
    pub kind: Kind,
    /// (G number, the profile that binds it).
    pub used_by: Vec<(u8, ProfileId)>,
}

/// The list of steps a row is in: a sequence has three.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Steps,
    Press,
    Hold,
    Release,
}

#[derive(Clone, Debug, PartialEq)]
pub struct StepRow {
    pub part: Part,
    /// Within its part.
    pub index: usize,
    pub step: Step,
}

impl Kind {
    pub const ALL: [Kind; 5] = [
        Kind::NoRepeat,
        Kind::WhileHeld,
        Kind::Toggle,
        Kind::Sequence,
        Kind::Text,
    ];

    pub fn of(def: &MacroDef) -> Kind {
        match def {
            MacroDef::Once { steps } if !steps.is_empty() && all_text(steps) => Kind::Text,
            MacroDef::Once { .. } => Kind::NoRepeat,
            MacroDef::WhileHeld { .. } => Kind::WhileHeld,
            MacroDef::Toggle { .. } => Kind::Toggle,
            MacroDef::Sequence { .. } => Kind::Sequence,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Kind::NoRepeat => "No repeat",
            Kind::WhileHeld => "Repeat while held",
            Kind::Toggle => "Toggle",
            Kind::Sequence => "Sequence",
            Kind::Text => "Text",
        }
    }

    /// The line under the steps. A sequence's three headings say it instead.
    pub fn note(self) -> Option<&'static str> {
        match self {
            Kind::NoRepeat => Some("runs once"),
            Kind::WhileHeld => Some("repeats while the button is held"),
            Kind::Toggle => Some("repeats until the button is pressed again"),
            Kind::Sequence => None,
            Kind::Text => Some("typed once"),
        }
    }
}

impl Part {
    /// Also the part's name in element ids.
    pub fn key(self) -> &'static str {
        match self {
            Part::Steps => "steps",
            Part::Press => "press",
            Part::Hold => "hold",
            Part::Release => "release",
        }
    }

    pub fn heading(self) -> &'static str {
        match self {
            Part::Steps => "STEPS",
            Part::Press => "ON PRESS",
            Part::Hold => "WHILE HELD",
            Part::Release => "ON RELEASE",
        }
    }
}

fn all_text(steps: &[Step]) -> bool {
    steps.iter().all(|step| matches!(step, Step::Text(_)))
}

/// The definition's lists of steps, in the order they run.
pub fn parts(def: &MacroDef) -> Vec<(Part, &[Step])> {
    match def {
        MacroDef::Once { steps } | MacroDef::WhileHeld { steps } | MacroDef::Toggle { steps } => {
            vec![(Part::Steps, steps)]
        }
        MacroDef::Sequence {
            press,
            hold,
            release,
        } => vec![
            (Part::Press, press),
            (Part::Hold, hold),
            (Part::Release, release),
        ],
    }
}

pub fn steps_mut(def: &mut MacroDef, part: Part) -> Option<&mut Vec<Step>> {
    match (def, part) {
        (
            MacroDef::Once { steps } | MacroDef::WhileHeld { steps } | MacroDef::Toggle { steps },
            Part::Steps,
        ) => Some(steps),
        (MacroDef::Sequence { press, .. }, Part::Press) => Some(press),
        (MacroDef::Sequence { hold, .. }, Part::Hold) => Some(hold),
        (MacroDef::Sequence { release, .. }, Part::Release) => Some(release),
        _ => None,
    }
}

pub fn step_rows(def: &MacroDef) -> Vec<StepRow> {
    let rows = parts(def).into_iter().flat_map(|(part, steps)| {
        let rows = steps.iter().enumerate();
        rows.map(move |(index, step)| StepRow {
            part,
            index,
            step: step.clone(),
        })
    });
    rows.collect()
}

/// `def` as `kind`, with every step kept; `None` if that changes nothing or can't be done.
pub fn with_kind(def: &MacroDef, kind: Kind) -> Option<MacroDef> {
    if kind == Kind::of(def) {
        return None;
    }
    let mut steps: Vec<Step> = step_rows(def).into_iter().map(|row| row.step).collect();
    let new = match kind {
        Kind::NoRepeat => MacroDef::Once { steps },
        Kind::WhileHeld => MacroDef::WhileHeld { steps },
        Kind::Toggle => MacroDef::Toggle { steps },
        Kind::Sequence => {
            // What repeated while held still does; the rest runs on the press.
            let held = matches!(def, MacroDef::WhileHeld { .. });
            let hold = if held {
                std::mem::take(&mut steps)
            } else {
                Vec::new()
            };
            MacroDef::Sequence {
                press: steps,
                hold,
                release: Vec::new(),
            }
        }
        // Only text steps, or none yet, can be a text macro.
        Kind::Text if !all_text(&steps) => return None,
        Kind::Text => {
            if steps.is_empty() {
                steps.push(Step::Text(String::new()));
            }
            MacroDef::Once { steps }
        }
    };
    (new != *def).then_some(new)
}

/// What a step's editor starts with; `None` for the ones picked from a menu.
pub fn edit_text(step: &Step) -> Option<String> {
    match step {
        Step::Tap(combo) | Step::Down(combo) | Step::Up(combo) => Some(combo_text(combo)),
        Step::Wait(ms) => Some(ms.to_string()),
        // A one-line field drops these, so such a step is shown but not edited here.
        Step::Text(text) => (!text.contains(['\n', '\r', '\t'])).then(|| text.clone()),
        Step::Click(_) | Step::Media(_) => None,
    }
}

/// `step` with what was typed into its editor; `None` if that means nothing.
pub fn typed_step(step: &Step, text: &str) -> Option<Step> {
    let combo = || parse_combo(text).ok();
    match step {
        Step::Tap(_) => combo().map(Step::Tap),
        Step::Down(_) => combo().map(Step::Down),
        Step::Up(_) => combo().map(Step::Up),
        Step::Wait(_) => {
            let ms = text.trim().trim_end_matches("ms").trim_end();
            ms.parse().ok().map(Step::Wait)
        }
        Step::Text(_) => Some(Step::Text(text.to_owned())),
        Step::Click(_) | Step::Media(_) => None,
    }
}

pub fn step_label(step: &Step) -> &'static str {
    match step {
        Step::Tap(_) => "Key tap",
        Step::Down(_) => "Key down",
        Step::Up(_) => "Key up",
        Step::Wait(_) => "Delay",
        Step::Text(_) => "Text",
        Step::Click(_) => "Click",
        Step::Media(_) => "Media",
    }
}

/// A step's value as its row shows it.
pub fn step_value(step: &Step) -> String {
    let action = match step {
        Step::Tap(combo) | Step::Down(combo) | Step::Up(combo) => ButtonAction::Key(*combo),
        Step::Wait(ms) => return format!("{ms} ms"),
        Step::Text(text) if text.is_empty() => return "No text".into(),
        Step::Text(text) => return text.clone(),
        Step::Click(button) => return mouse_name(*button).into(),
        Step::Media(media) => ButtonAction::Media(*media),
    };
    binding_label(&action, None)
}

pub fn mouse_name(button: MouseButton) -> &'static str {
    match button {
        MouseButton::Left => "Left",
        MouseButton::Right => "Right",
        MouseButton::Middle => "Middle",
        MouseButton::Back => "Back",
        MouseButton::Forward => "Forward",
    }
}

/// Every media key a step can press.
pub fn media_keys() -> Vec<Media> {
    let keys = MEDIA.iter().filter_map(|(file, _)| parse_media(file).ok());
    keys.collect()
}

/// What "+ Add step" offers: its menu's labels and the step each adds.
pub fn new_steps() -> Vec<(&'static str, Step)> {
    // "space" always reads; the user types over it.
    let key = parse_combo("space").unwrap_or(KeyCombo { mods: 0, key: 0 });
    let media = media_keys().into_iter().next().unwrap_or(Media(0));
    vec![
        ("Key tap", Step::Tap(key)),
        ("Key down", Step::Down(key)),
        ("Key up", Step::Up(key)),
        ("Delay", Step::Wait(50)),
        ("Text", Step::Text(String::new())),
        ("Click", Step::Click(MouseButton::Left)),
        ("Media", Step::Media(media)),
    ]
}

/// The macro `name` as `home` itself defines it.
pub fn find_def<'a>(profiles: &'a Profiles, home: &ProfileId, name: &str) -> Option<&'a MacroDef> {
    let found = profiles
        .details
        .get(home)?
        .reply
        .resolved
        .macros
        .get(name)?;
    (found.from == *home).then_some(&found.value)
}

/// A button whose binding runs or stops a macro.
struct Use {
    button: u8,
    profile: ProfileId,
    route: Option<Route>,
}

/// The bindings that run the macro `name` of `home`, in the profiles' order. A binding is listed
/// where it is set, and also where an inherited one runs this definition though the profile that
/// set it sees another.
fn uses(profiles: &Profiles, home: &ProfileId, name: &str) -> Vec<Use> {
    let sees_it = |id: &ProfileId| {
        let detail = profiles.details.get(id);
        let found = detail.and_then(|d| d.reply.resolved.macros.get(name));
        found.is_some_and(|m| m.from == *home)
    };
    let mut out = Vec::new();
    for summary in &profiles.list {
        let Some(detail) = profiles.details.get(&summary.id) else {
            continue;
        };
        if !sees_it(&summary.id) {
            continue;
        }
        for (mouse, m) in &detail.reply.resolved.mice {
            for (prefix, set) in [("", &m.buttons), ("gshift.", &m.gshift)] {
                for (key, bound) in set {
                    let runs = matches!(&bound.value,
                        ButtonAction::Macro(n) | ButtonAction::Stop(n) if n == name);
                    if !runs || (bound.from != summary.id && sees_it(&bound.from)) {
                        continue;
                    }
                    let Some(button) = button_number(key) else {
                        continue;
                    };
                    let routes = detail.reply.routes.get(mouse);
                    let route = routes.and_then(|r| r.get(&format!("{prefix}{key}")));
                    out.push(Use {
                        button,
                        profile: summary.id.clone(),
                        route: route.copied(),
                    });
                }
            }
        }
    }
    out
}

/// Every profile's own macros: the ones a button runs first (as screen 15 lists them), then by
/// name.
pub fn macro_list(profiles: &Profiles) -> Vec<MacroRow> {
    let mut rows = Vec::new();
    for (home, detail) in &profiles.details {
        let own = detail.reply.resolved.macros.iter();
        for (name, def) in own.filter(|(_, def)| def.from == *home) {
            let mut used_by: Vec<_> = uses(profiles, home, name)
                .into_iter()
                .map(|u| (u.button, u.profile))
                .collect();
            // The base and G-Shift layers of one button read the same. The list is by id.
            used_by.sort_by(|a, b| (&a.1, a.0).cmp(&(&b.1, b.0)));
            used_by.dedup();
            rows.push(MacroRow {
                name: name.clone(),
                home: home.clone(),
                kind: Kind::of(&def.value),
                used_by,
            });
        }
    }
    rows.sort_by_cached_key(|row| {
        let name = row.name.to_lowercase();
        (row.used_by.is_empty(), name, row.home.clone())
    });
    rows
}

/// Whether the mouse itself runs the macro on every button that has it. `false` with no button.
pub fn runs_on_mouse(row: &MacroRow, profiles: &Profiles) -> bool {
    let uses = uses(profiles, &row.home, &row.name);
    !uses.is_empty() && uses.iter().all(|u| u.route == Some(Route::Native))
}

/// Every profile, and whether the macro can move there: not onto one that has the name.
pub fn move_targets(row: &MacroRow, profiles: &Profiles) -> Vec<(ProfileId, bool)> {
    let targets = profiles.list.iter().map(|summary| {
        let id = &summary.id;
        let free = *id == row.home || find_def(profiles, id, &row.name).is_none();
        (id.clone(), free)
    });
    targets.collect()
}

/// The bindings that can't run it from `to`: those outside `to` and its descendants.
pub fn move_losses(row: &MacroRow, to: &ProfileId, profiles: &Profiles) -> Vec<(u8, ProfileId)> {
    let under = |id: &ProfileId| {
        let detail = profiles.details.get(id);
        detail.is_some_and(|d| d.reply.resolved.chain.contains(to))
    };
    let lost = row.used_by.iter().filter(|(_, profile)| !under(profile));
    lost.cloned().collect()
}

/// Each use as "G9 in Shooter".
pub fn used_text(used_by: &[(u8, ProfileId)], profiles: &Profiles) -> Vec<String> {
    let text = used_by
        .iter()
        .map(|(button, profile)| format!("G{button} in {}", name_of(&profiles.list, profile)));
    text.collect()
}

/// "New macro", numbered past any macro of that name.
pub fn new_name(profiles: &Profiles) -> String {
    let rows = macro_list(profiles);
    let taken = |name: &str| rows.iter().any(|row| row.name == name);
    let numbered = (2..).map(|n| format!("New macro {n}"));
    let mut names = std::iter::once("New macro".to_owned()).chain(numbered);
    // One of any `rows.len() + 1` names is free.
    names.find(|name| !taken(name)).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    // Not `super::*` alone: keep the names plain.
    use super::{
        Kind, MacroRow, Part, edit_text, macro_list, move_losses, move_targets, runs_on_mouse,
        step_rows, typed_step, used_text, with_kind,
    };
    use crate::fake::FakeDaemon;
    use crate::model::{
        ButtonAction, MacroDef, MouseButton, ProfileId, Route, Step, model_key, parse_combo,
    };
    use crate::protocol::{Change, Inbound, MouseSetting, Profiles, Request, Update};

    fn id(id: &str) -> ProfileId {
        ProfileId::new(id).unwrap()
    }

    fn profiles(daemon: &FakeDaemon) -> Profiles {
        let found = daemon.snapshot().into_iter().find_map(|m| match m {
            Inbound::Update(Update::Profiles(p)) => Some(*p),
            _ => None,
        });
        found.expect("a profiles update")
    }

    /// Gives `profile` a macro of its own called "Reload burst".
    fn own_reload(daemon: &mut FakeDaemon, profile: &str) {
        daemon.handle(Request::Change(Change::SetMacro {
            profile: id(profile),
            name: "Reload burst".into(),
            def: Some(MacroDef::Once { steps: Vec::new() }),
        }));
    }

    fn row(profiles: &Profiles, home: &str, name: &str) -> MacroRow {
        let mut rows = macro_list(profiles).into_iter();
        let found = rows.find(|r| r.home == id(home) && r.name == name);
        found.expect("a macro row")
    }

    /// The field is one line: it would drop these, and send the text without them.
    #[test]
    fn text_with_a_newline_or_tab_is_not_edited() {
        for text in ["gg\n", "a\rb", "\tx"] {
            assert_eq!(edit_text(&Step::Text(text.into())), None, "{text:?}");
        }
        assert_eq!(edit_text(&Step::Text("gg".into())), Some("gg".into()));
    }

    #[test]
    fn rows_are_keyed_by_profile_and_name() {
        let mut daemon = FakeDaemon::seeded();
        let seeded = profiles(&daemon);
        let names: Vec<_> = macro_list(&seeded).into_iter().map(|r| r.name).collect();
        // The one a button runs first, as screen 15 lists them, then by name.
        assert_eq!(
            names,
            [
                "Reload burst",
                "Craft stack",
                "Hold sprint",
                "Ping spam",
                "Signature"
            ]
        );
        let reload = row(&seeded, "default", "Reload burst");
        assert_eq!(
            (reload.kind, &reload.used_by[..]),
            (Kind::WhileHeld, &[(9, id("shooter"))][..])
        );
        assert_eq!(used_text(&reload.used_by, &seeded), ["G9 in Shooter"]);

        // A child's same name is its own row, and its button now runs that one.
        own_reload(&mut daemon, "shooter");
        let after = profiles(&daemon);
        assert_eq!(macro_list(&after).len(), 6);
        assert_eq!(
            row(&after, "shooter", "Reload burst").used_by,
            [(9, id("shooter"))]
        );
        assert_eq!(row(&after, "default", "Reload burst").used_by, []);
    }

    #[test]
    fn a_button_on_both_layers_is_listed_once() {
        let mut daemon = FakeDaemon::seeded();
        let bind = |button, gshift| MouseSetting::Button {
            button,
            gshift,
            action: Some(ButtonAction::Macro("Signature".into())),
        };
        daemon.handle(Request::Change(Change::SetMouse {
            profile: id("racing"),
            mouse: model_key("G502 LIGHTSPEED"),
            settings: vec![bind(4, false), bind(9, false), bind(4, true)],
        }));
        let all = profiles(&daemon);
        let used = row(&all, "default", "Signature").used_by;
        assert_eq!(used, [(4, id("racing")), (9, id("racing"))]);
    }

    #[test]
    fn moving_a_macro_warns_when_a_button_loses_it() {
        let all = profiles(&FakeDaemon::seeded());
        let reload = row(&all, "default", "Reload burst");
        assert_eq!(
            move_losses(&reload, &id("racing"), &all),
            [(9, id("shooter"))]
        );
        // Shooter is under Games.
        assert_eq!(move_losses(&reload, &id("games"), &all), []);
        assert_eq!(move_losses(&reload, &id("shooter"), &all), []);
    }

    #[test]
    fn a_profile_with_that_name_cannot_be_chosen() {
        let mut daemon = FakeDaemon::seeded();
        own_reload(&mut daemon, "racing");
        let all = profiles(&daemon);
        let targets = move_targets(&row(&all, "default", "Reload burst"), &all);
        assert_eq!(targets.len(), all.list.len());
        let may = |to: &str| targets.iter().find(|t| t.0 == id(to)).unwrap().1;
        assert_eq!(
            (may("racing"), may("games"), may("default")),
            (false, true, true)
        );
    }

    #[test]
    fn runs_on_the_mouse_only_if_every_use_does() {
        let mut daemon = FakeDaemon::seeded();
        let all = profiles(&daemon);
        // The fake runs macros in software until a screen says otherwise.
        assert!(!runs_on_mouse(&row(&all, "default", "Reload burst"), &all));
        daemon.routes.insert("g9".into(), Route::Native);
        let all = profiles(&daemon);
        assert!(runs_on_mouse(&row(&all, "default", "Reload burst"), &all));
        // One that no button runs claims nothing.
        assert!(!runs_on_mouse(&row(&all, "default", "Signature"), &all));
    }

    #[test]
    fn once_with_only_text_steps_is_text() {
        let text = || Step::Text("gg".into());
        let once = |steps| Kind::of(&MacroDef::Once { steps });
        assert_eq!(once(vec![text(), text()]), Kind::Text);
        assert_eq!(once(vec![text(), Step::Wait(5)]), Kind::NoRepeat);
        assert_eq!(once(vec![]), Kind::NoRepeat);
        let toggle = MacroDef::Toggle {
            steps: vec![text()],
        };
        assert_eq!(Kind::of(&toggle), Kind::Toggle);
    }

    #[test]
    fn changing_kind_keeps_the_steps() {
        let steps = vec![Step::Wait(1), Step::Click(MouseButton::Left)];
        let held = MacroDef::WhileHeld {
            steps: steps.clone(),
        };
        let toggle = with_kind(&held, Kind::Toggle).unwrap();
        assert_eq!(
            toggle,
            MacroDef::Toggle {
                steps: steps.clone()
            }
        );
        // What repeated while held still does; what ran once runs on the press.
        let sequence = with_kind(&held, Kind::Sequence).unwrap();
        let want = MacroDef::Sequence {
            press: vec![],
            hold: steps.clone(),
            release: vec![],
        };
        assert_eq!(sequence, want);
        let MacroDef::Sequence { press, .. } = with_kind(&toggle, Kind::Sequence).unwrap() else {
            panic!("not a sequence");
        };
        assert_eq!(press, steps);
        let three = MacroDef::Sequence {
            press: vec![Step::Wait(1)],
            hold: vec![Step::Wait(2)],
            release: vec![Step::Wait(3)],
        };
        let all = vec![Step::Wait(1), Step::Wait(2), Step::Wait(3)];
        assert_eq!(
            with_kind(&three, Kind::NoRepeat),
            Some(MacroDef::Once { steps: all })
        );

        // Nothing to change, and steps that aren't text can't become Text.
        assert_eq!(with_kind(&held, Kind::WhileHeld), None);
        assert_eq!(with_kind(&held, Kind::Text), None);
        let words = MacroDef::Once {
            steps: vec![Step::Text("gg".into())],
        };
        assert_eq!(with_kind(&words, Kind::NoRepeat), None);
        // An empty one gets a text step to type into, or it couldn't read as Text.
        let empty = MacroDef::Once { steps: vec![] };
        let typed = MacroDef::Once {
            steps: vec![Step::Text(String::new())],
        };
        assert_eq!(with_kind(&empty, Kind::Text), Some(typed));
    }

    #[test]
    fn sequence_shows_press_hold_release() {
        let def = MacroDef::Sequence {
            press: vec![Step::Wait(1)],
            hold: vec![Step::Wait(2), Step::Wait(3)],
            release: vec![Step::Wait(4)],
        };
        let rows: Vec<_> = step_rows(&def)
            .into_iter()
            .map(|r| (r.part, r.index))
            .collect();
        assert_eq!(
            rows,
            [
                (Part::Press, 0),
                (Part::Hold, 0),
                (Part::Hold, 1),
                (Part::Release, 0)
            ]
        );
    }

    #[test]
    fn typed_steps_are_read_or_dropped() {
        let combo = |text| parse_combo(text).unwrap();
        let down = Step::Down(combo("r"));
        assert_eq!(
            typed_step(&down, "ctrl+r"),
            Some(Step::Down(combo("ctrl+r")))
        );
        assert_eq!(typed_step(&down, "nonsense"), None);
        assert_eq!(typed_step(&Step::Wait(40), " 55 ms "), Some(Step::Wait(55)));
        for bad in ["", "-1", "70000", "soon"] {
            assert_eq!(typed_step(&Step::Wait(40), bad), None, "{bad}");
        }
        let text = Step::Text("a".into());
        assert_eq!(typed_step(&text, " b "), Some(Step::Text(" b ".into())));
    }
}
