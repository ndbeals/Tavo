//! 27: what is worth a notice, told from how the daemon's state changed.

use crate::model::{ActiveReason, OnboardState, ProfileId, name_of};
use crate::session::State;

#[derive(Debug, Clone, PartialEq)]
pub enum Notice {
    /// The daemon switched profiles by itself.
    Switched {
        profile: String,
        app: Option<String>,
    },
    BatteryLow {
        device: String,
        percent: u8,
    },
    BatteryCritical {
        device: String,
        percent: Option<u8>,
    },
    /// Something failed: a write to the mouse the daemon gave up on, or a request of ours.
    WriteFailed(String),
    /// The profile that became active differs from what its on-board slot holds. `base`: it is
    /// `default`, which runs in host mode, so its slot only fills what it leaves unset (and is what
    /// the mouse runs without tavo).
    OutOfDate {
        profile: String,
        base: bool,
    },
}

/// The notices the change from `prev` to `next` is worth. A part heard of for the first time is
/// no change.
pub fn notices(prev: &State, next: &State) -> Vec<Notice> {
    let mut out = Vec::new();
    let Some(profiles) = &next.profiles else {
        return out;
    };
    let before = prev.profiles.as_ref().map(|p| &p.active.id);
    if before.is_some_and(|id| *id != profiles.active.id) {
        let active = &profiles.active;
        let name = name_of(&profiles.list, &active.id);
        // A pick or a pin is the user's own doing.
        let by_itself = matches!(active.reason, ActiveReason::App | ActiveReason::Default);
        if by_itself && profiles.settings.gui.notice_on_switch {
            let app = profiles.active_app.clone();
            out.push(Notice::Switched {
                profile: name.clone(),
                app: app.filter(|_| active.reason == ActiveReason::App),
            });
        }
        let listed = profiles.list.iter().find(|p| p.id == active.id);
        let onboard = listed.and_then(|p| p.onboard);
        if onboard.is_some_and(|on| on.state == OnboardState::OutOfDate) {
            let base = active.id == ProfileId::default_id();
            out.push(Notice::OutOfDate {
                profile: name,
                base,
            });
        }
    }
    let warn = profiles.settings.daemon.battery_warn_percent;
    for device in &next.devices {
        let had = prev.devices.iter().find(|d| d.info.id == device.info.id);
        let had = had.and_then(|d| d.battery.as_ref());
        let (Some(had), Some(has)) = (had, &device.battery) else {
            continue;
        };
        let (had, has) = (&had.battery, &has.battery);
        let name = || device.info.name.clone();
        if has.critical {
            if !had.critical {
                out.push(Notice::BatteryCritical {
                    device: name(),
                    percent: has.percent,
                });
            }
        } else if let (Some(was), Some(percent)) = (had.percent, has.percent)
            && was > warn
            && percent <= warn
        {
            out.push(Notice::BatteryLow {
                device: name(),
                percent,
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use tavo_ipc::{OnboardState, OnboardStatus};

    use super::*;
    use crate::fake::FakeDaemon;
    use crate::model::ProfileId;
    use crate::protocol::{Inbound, Update};

    /// The seeded daemon's state: Shooter active for its app, the mouse at 78%.
    fn state() -> State {
        let mut state = State::default();
        for message in FakeDaemon::seeded().snapshot() {
            match message {
                Inbound::Update(Update::Devices(devices)) => state.devices = devices,
                Inbound::Update(Update::Profiles(profiles)) => state.profiles = Some(*profiles),
                _ => {}
            }
        }
        state
    }

    fn active(mut state: State, id: &str, reason: ActiveReason) -> State {
        let profiles = state.profiles.as_mut().unwrap();
        profiles.active.id = ProfileId::new(id).unwrap();
        profiles.active.reason = reason;
        profiles.active_app = (reason == ActiveReason::App).then(|| "Example.exe".into());
        state
    }

    fn battery(percent: u8, critical: bool) -> State {
        let mut state = state();
        let reading = state.devices[0].battery.as_mut().unwrap();
        reading.battery.percent = Some(percent);
        reading.battery.critical = critical;
        state
    }

    fn switched(profile: &str, app: Option<&str>) -> Notice {
        Notice::Switched {
            profile: profile.into(),
            app: app.map(Into::into),
        }
    }

    #[test]
    fn switch_notice_respects_the_setting() {
        let before = active(state(), "default", ActiveReason::Default);
        let mut after = active(state(), "shooter", ActiveReason::App);
        let expected = [switched("Shooter", Some("Example.exe"))];
        assert_eq!(notices(&before, &after), expected);
        // Back to the fallback when the app loses focus.
        let fallback = [switched("Default", None)];
        assert_eq!(notices(&after, &before), fallback);
        after
            .profiles
            .as_mut()
            .unwrap()
            .settings
            .gui
            .notice_on_switch = false;
        assert_eq!(notices(&before, &after), []);
    }

    #[test]
    fn no_switch_notice_for_a_manual_pick_or_pin() {
        for reason in [ActiveReason::Manual, ActiveReason::Pinned] {
            let after = active(state(), "strategy", reason);
            assert_eq!(notices(&state(), &after), [], "{reason:?}");
        }
    }

    #[test]
    fn battery_low_fires_once_per_crossing() {
        let low = |percent| Notice::BatteryLow {
            device: "G502 LIGHTSPEED".into(),
            percent,
        };
        let step = |from, to| notices(&battery(from, false), &battery(to, false));
        assert_eq!(step(16, 15), [low(15)]);
        assert_eq!(step(15, 14), []);
        assert_eq!(step(14, 20), []);
        assert_eq!(step(20, 15), [low(15)]);
    }

    #[test]
    fn critical_flag_fires_whatever_the_percent() {
        let critical = |percent| Notice::BatteryCritical {
            device: "G502 LIGHTSPEED".into(),
            percent: Some(percent),
        };
        let step = |from, to| notices(&battery(from, false), &battery(to, true));
        assert_eq!(step(80, 78), [critical(78)]);
        // Crossing the warning level at the same time says it once.
        assert_eq!(step(16, 4), [critical(4)]);
        assert_eq!(notices(&battery(5, true), &battery(4, true)), []);
    }

    #[test]
    fn nothing_on_the_first_snapshot() {
        let mut low = active(battery(4, true), "racing", ActiveReason::App);
        assert_eq!(notices(&State::default(), &low), []);
        // The devices and the profiles arrive one at a time.
        let devices_only = State {
            devices: low.devices.clone(),
            ..State::default()
        };
        assert_eq!(notices(&State::default(), &devices_only), []);
        assert_eq!(notices(&devices_only, &low), []);
        low.devices.clear();
        assert_eq!(notices(&State::default(), &low), []);
    }

    #[test]
    fn out_of_date_profile_becoming_active_warns() {
        let mut after = active(state(), "racing", ActiveReason::Manual);
        let warn = Notice::OutOfDate {
            profile: "Racing".into(),
            base: false,
        };
        assert_eq!(notices(&state(), &after), [warn]);
        // Not again while it stays active.
        assert_eq!(notices(&after, &after.clone()), []);
        let list = &mut after.profiles.as_mut().unwrap().list;
        let racing = list.iter_mut().find(|p| p.name == "Racing").unwrap();
        racing.onboard = Some(OnboardStatus {
            slot: 3,
            state: OnboardState::Saved,
            saved_at: None,
        });
        assert_eq!(notices(&state(), &after), []);
    }

    #[test]
    fn default_out_of_date_is_the_base() {
        let mut after = active(state(), "default", ActiveReason::Manual);
        let list = &mut after.profiles.as_mut().unwrap().list;
        let default = list
            .iter_mut()
            .find(|p| p.id.as_str() == "default")
            .unwrap();
        default.onboard = Some(OnboardStatus {
            slot: 1,
            state: OnboardState::OutOfDate,
            saved_at: None,
        });
        let warn = Notice::OutOfDate {
            profile: "Default".into(),
            base: true,
        };
        assert_eq!(notices(&state(), &after), [warn]);
    }
}
