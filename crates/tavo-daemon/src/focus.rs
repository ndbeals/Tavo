//! Which app is in front, for switching profiles.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use tokio::sync::watch;

/// Finds the app in front.
pub trait Focus: Send + Sync + 'static {
    /// The full path of the foreground window's process, e.g. `"C:\\Games\\cs2.exe"`; `None` when
    /// there is no foreground window or its process can't be looked at.
    fn focused_app(&self) -> Option<String>;
}

/// The daemon's one answer to "which app is in front", fed by the focus hook's events.
/// Until they arrive (or when the hook couldn't start) it asks its fallback each time.
pub struct FocusService {
    fallback: Box<dyn Focus>,
    hooked: AtomicBool,
    app: watch::Sender<Option<String>>,
}

impl FocusService {
    /// Starts from what `fallback` says now, not hooked.
    pub fn new(fallback: impl Focus) -> Arc<FocusService> {
        let app = watch::Sender::new(fallback.focused_app());
        Arc::new(FocusService {
            fallback: Box::new(fallback),
            hooked: AtomicBool::new(false),
            app,
        })
    }

    /// The app in front changed.
    pub fn set(&self, app: Option<String>) {
        self.app.send_if_modified(|now| {
            let changed = *now != app;
            *now = app;
            changed
        });
    }

    /// The app in front, as it changes.
    pub fn watch(&self) -> watch::Receiver<Option<String>> {
        self.app.subscribe()
    }

    /// Whether focus events arrive, so the last one set is the answer.
    pub fn hooked(&self, yes: bool) {
        self.hooked.store(yes, Ordering::Relaxed);
    }
}

impl Focus for FocusService {
    fn focused_app(&self) -> Option<String> {
        if self.hooked.load(Ordering::Relaxed) {
            self.app.borrow().clone()
        } else {
            self.fallback.focused_app()
        }
    }
}

/// Always the same app: for tests, and where there's no focus to follow.
#[cfg(any(test, not(windows)))]
pub struct FixedFocus(pub Option<String>);

#[cfg(any(test, not(windows)))]
impl Focus for FixedFocus {
    fn focused_app(&self) -> Option<String> {
        self.0.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SPOTIFY: &str = r"C:\Apps\Spotify.exe";
    const DISCORD: &str = r"C:\Apps\Discord.exe";

    #[test]
    fn fixed_focus_names_its_app() {
        let spotify = FixedFocus(Some(SPOTIFY.to_owned()));
        assert_eq!(spotify.focused_app().as_deref(), Some(SPOTIFY));
        assert_eq!(FixedFocus(None).focused_app(), None);
    }

    #[test]
    fn focus_service_reports_the_last_hooked_app() {
        let focus = FocusService::new(FixedFocus(Some(SPOTIFY.to_owned())));
        let mut seen = focus.watch();
        assert_eq!(focus.focused_app().as_deref(), Some(SPOTIFY));

        // Not hooked: the fallback is asked, whatever was set.
        focus.set(Some(DISCORD.to_owned()));
        assert_eq!(focus.focused_app().as_deref(), Some(SPOTIFY));

        focus.hooked(true);
        assert_eq!(focus.focused_app().as_deref(), Some(DISCORD));
        focus.set(None);
        assert_eq!(focus.focused_app(), None);
        assert!(seen.has_changed().unwrap());
        assert_eq!(*seen.borrow_and_update(), None);

        focus.hooked(false);
        assert_eq!(focus.focused_app().as_deref(), Some(SPOTIFY));
    }
}
