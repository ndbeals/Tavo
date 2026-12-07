//! The types pages work with, and pure helpers over them.

// The pages are still to read most of these; remove this once they do.
#![allow(unused_imports)]

use std::time::SystemTime;

pub use tavo_core::config::*;
pub use tavo_core::*;
pub use tavo_ipc::{
    ConfigDiagnostic, ConfigFileStatus, ConfigSeverity, ConfigStatus, HistoryStatus, OnboardState,
    OnboardStatus, ProfileReply, ProfileSummary, SaveReply,
};

pub use crate::protocol::*;

/// The page area's view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    Buttons,
    Dpi,
    Lighting,
    Macros,
    Profiles,
    Settings,
    Tester,
    /// The dev screen of every widget.
    #[cfg(any(test, feature = "fake"))]
    Widgets,
}

/// Something drawn open over the view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Overlay {
    None,
    DeviceDropdown,
    BatteryTooltip,
    Problems,
    /// A dev screen's dialog, by the screen's id.
    #[cfg_attr(not(any(test, feature = "fake")), allow(dead_code))]
    Dialog(&'static str),
    /// A dev screen's notices, by the screen's id.
    #[cfg_attr(not(any(test, feature = "fake")), allow(dead_code))]
    Notices(&'static str),
}

/// What the window shows when it opens.
#[derive(Debug, Clone, PartialEq)]
pub struct Opening {
    pub view: View,
    pub overlay: Overlay,
    /// The device selected, if not the first one.
    pub device: Option<DeviceId>,
}

impl Default for Opening {
    fn default() -> Self {
        Opening {
            view: View::Buttons,
            overlay: Overlay::None,
            device: None,
        }
    }
}

/// A profile's name, or its id if it isn't listed.
pub fn name_of(list: &[ProfileSummary], id: &ProfileId) -> String {
    let found = list.iter().find(|p| p.id == *id);
    found.map_or_else(|| id.to_string(), |p| p.name.clone())
}

/// "inherits from Games", or "base profile" for `default`.
pub fn inheritance(list: &[ProfileSummary], id: &ProfileId) -> String {
    if *id == ProfileId::default_id() {
        return "base profile".into();
    }
    let found = list.iter().find(|p| p.id == *id);
    if found.is_some_and(|p| p.standalone) {
        return "inherits from nothing".into();
    }
    let parent = found.and_then(|p| p.parent.clone());
    let parent = parent.unwrap_or_else(ProfileId::default_id);
    format!("inherits from {}", name_of(list, &parent))
}

/// Every profile with what a select calls it, in the list's order. A select tells its rows apart
/// by their text, so a shared name gets its id.
pub fn profile_labels(list: &[ProfileSummary]) -> Vec<(ProfileId, String)> {
    list.iter()
        .map(|profile| {
            let shared = list.iter().filter(|p| p.name == profile.name).count() > 1;
            let label = match shared {
                true => format!("{} ({})", profile.name, profile.id),
                false => profile.name.clone(),
            };
            (profile.id.clone(), label)
        })
        .collect()
}

/// How long ago `then` was, for the battery tooltip and the slot line. A time after `now` (the
/// clock was set back) is "just now".
pub fn ago(then: SystemTime, now: SystemTime) -> String {
    let minutes = now.duration_since(then).map_or(0, |d| d.as_secs()) / 60;
    match minutes {
        0 => "just now".into(),
        1..60 => format!("{minutes} min ago"),
        60..1440 => format!("{} h ago", minutes / 60),
        1440..2880 => "1 day ago".into(),
        _ => format!("{} days ago", minutes / 1440),
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, SystemTime};

    use super::*;

    #[test]
    fn ago_words() {
        let now = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000);
        let before = |secs| ago(now - Duration::from_secs(secs), now);
        assert_eq!(before(30), "just now");
        assert_eq!(before(3 * 60), "3 min ago");
        assert_eq!(before(2 * 3600), "2 h ago");
        assert_eq!(before(86_400), "1 day ago");
        assert_eq!(before(3 * 86_400), "3 days ago");
        assert_eq!(ago(now + Duration::from_secs(600), now), "just now");
    }
}
