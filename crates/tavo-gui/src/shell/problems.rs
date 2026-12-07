//! What is wrong with the config files: the list, and the popover the sidebar's tag opens.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use gpui_kit::*;
use tavo_ipc::{ConfigSeverity, ConfigStatus};

use crate::assets::MONO_FONT;
use crate::model::ProfileId;
use crate::pages::settings::open_folder;
use crate::theme::ActivePalette as _;
use crate::widgets::{Button, Icon, IconName, popover_surface};

/// One entry of the list.
#[derive(Debug, Clone, PartialEq)]
pub struct Problem {
    /// The file, relative to the config folder; `None` for a problem with the folder.
    pub file: Option<String>,
    pub line: Option<u32>,
    pub message: String,
    /// The file's full path.
    pub path: Option<PathBuf>,
}

/// The folder's problems, then each file's errors. A warning leaves its file in use, so it isn't
/// one.
pub fn problems(config: &ConfigStatus) -> Vec<Problem> {
    let folder = config.problems.iter().map(|message| Problem {
        file: None,
        line: None,
        message: message.clone(),
        path: None,
    });
    let files = config.files.iter().flat_map(|file| {
        let path = PathBuf::from(&file.path);
        let name = path.strip_prefix(&config.config_dir).unwrap_or(&path);
        let name = name.to_string_lossy().replace('\\', "/");
        let errors = file.diagnostics.iter();
        let errors = errors.filter(|d| d.severity == ConfigSeverity::Error);
        errors.map(move |d| Problem {
            file: Some(name.clone()),
            line: Some(d.line),
            message: d.message.clone(),
            path: Some(path.clone()),
        })
    });
    folder.chain(files).collect()
}

/// The first error in `profile`'s file.
pub fn profile_error(config: &ConfigStatus, profile: &ProfileId) -> Option<Problem> {
    let mut path = Path::new(&config.config_dir).join("profiles");
    path.push(format!("{profile}.toml"));
    let mut all = problems(config).into_iter();
    all.find(|p| p.path.as_ref() == Some(&path))
}

fn title(count: usize) -> String {
    match count {
        1 => "1 problem".into(),
        count => format!("{count} problems"),
    }
}

/// 21: the list, each file with the way to it.
pub(super) fn panel<C: Fn(&mut Window, &mut App) + 'static>(
    list: Vec<Problem>,
    close: C,
    cx: &App,
) -> impl IntoElement + use<C> {
    let p = cx.palette().clone();
    let close = Rc::new(close);
    let rows = list.iter().cloned().enumerate().map(|(ix, problem)| {
        let place = problem.file.map(|file| {
            let line = problem.line.map(|line| {
                div()
                    .flex_none()
                    .text_color(p.muted_text)
                    .child(format!(":{line}"))
            });
            div()
                .flex()
                .font_family(MONO_FONT)
                .text_size(px(12.))
                .line_height(px(16.))
                .child(div().min_w_0().truncate().child(file))
                .children(line)
        });
        let open = problem.path.map(|path| {
            Button::new(("problem-open", ix), "Open file")
                .on_click(move |_, _, cx| open_folder(path.clone(), cx))
        });
        div()
            .flex()
            .items_start()
            .gap(px(8.))
            .px(px(16.))
            .py(px(8.))
            .border_t_1()
            .border_color(p.border)
            .child(
                div()
                    .mt(px(1.))
                    .child(Icon::new(IconName::CircleAlert).color(p.red)),
            )
            .child(
                div().flex_1().min_w_0().children(place).child(
                    div()
                        .text_size(px(13.))
                        .line_height(px(18.))
                        .text_color(p.muted_text)
                        .child(problem.message),
                ),
            )
            .children(open)
    });
    let rows: Vec<_> = rows.collect();
    let close = Button::icon_only("problems-close", IconName::Close)
        .compact()
        .tooltip("Close (Esc)")
        .on_click(move |_, window, cx| close(window, cx));
    popover_surface(cx)
        .id("problems")
        .test_support()
        .w(px(440.))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .px(px(16.))
                .pt(px(12.))
                .pb(px(8.))
                .child(
                    div()
                        .text_size(px(15.))
                        .line_height(px(20.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(title(list.len())),
                )
                // Its 24 box hangs out, so the 16 icon ends 16 from the edge.
                .child(
                    div()
                        .h(px(20.))
                        .flex()
                        .items_center()
                        .mr(px(-4.))
                        .child(close),
                ),
        )
        .child(
            div()
                .id("problem-list")
                .max_h(px(400.))
                .overflow_y_scroll()
                .children(rows),
        )
        .child(
            div()
                .px(px(16.))
                .py(px(10.))
                .border_t_1()
                .border_color(p.border)
                .text_size(px(12.))
                .line_height(px(18.))
                .text_color(p.muted_text)
                .child("The last good settings stay in use until the file is fixed."),
        )
}

#[cfg(test)]
mod tests {
    // Not `super::*`: gpui's names would shadow `#[test]`.
    use std::path::PathBuf;
    use std::sync::Arc;

    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        AnyWindowHandle, AppContext as _, ElementId, Modifiers, TestAppContext, VisualTestContext,
        px, size,
    };
    use tavo_ipc::{ConfigDiagnostic, ConfigSeverity};

    use super::{problems, profile_error, title};
    use crate::fake::FakeDaemon;
    use crate::model::{Opening, ProfileId, View};
    use crate::pages::settings::Opened;
    use crate::pages::testing::{self, press, sent, type_over};
    use crate::protocol::{DeviceKind, Presence, Request};
    use crate::shell::PageFocus;

    fn id(s: &str) -> ProfileId {
        ProfileId::new(s).unwrap()
    }

    /// Shooter's file takes no edits, and a pin names a profile that isn't there.
    fn broken() -> FakeDaemon {
        let mut daemon = FakeDaemon::seeded();
        daemon.break_shooter(true);
        daemon.break_settings(false);
        daemon
    }

    fn on(view: View) -> Opening {
        Opening {
            view,
            ..Opening::default()
        }
    }

    /// (shown, disabled) of an element.
    fn find(
        window: AnyWindowHandle,
        id: impl Into<ElementId>,
        cx: &mut TestAppContext,
    ) -> (bool, Option<bool>) {
        let id = id.into();
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            let found = window.try_find(id);
            (found.is_some(), found.and_then(|f| f.disabled()))
        })
        .unwrap()
    }

    fn shown(window: AnyWindowHandle, id: impl Into<ElementId>, cx: &mut TestAppContext) -> bool {
        find(window, id, cx).0
    }

    fn click(window: AnyWindowHandle, id: impl Into<ElementId>, cx: &mut TestAppContext) {
        let id = id.into();
        cx.update_window(window, |_, window, cx| window.click(id, cx))
            .unwrap();
        cx.run_until_parked();
    }

    /// The stops `key` (Tab, or Shift+Tab) makes inside the page, in one round of the window.
    fn page_stops(window: AnyWindowHandle, key: &str, cx: &mut TestAppContext) -> usize {
        // As held on a keyboard: it says which way a disabled input passes focus on.
        let held = match key {
            "shift-tab" => Modifiers::shift(),
            _ => Modifiers::none(),
        };
        VisualTestContext::from_window(window, cx).simulate_modifiers_change(held);
        let page = cx.update(|cx| cx.global::<PageFocus>().0.clone());
        let mut seen = Vec::new();
        let mut inside = 0;
        for _ in 0..100 {
            press(window, key, cx);
            // A frame, for a disabled input to pass focus on.
            cx.update_window(window, |_, window, cx| window.render_frame(cx))
                .unwrap();
            cx.run_until_parked();
            let (focused, in_page) = cx
                .update_window(window, |_, window, cx| {
                    let focused = window.focused(cx);
                    let in_page = focused.as_ref().is_some_and(|f| page.contains(f, window));
                    (focused, in_page)
                })
                .unwrap();
            if seen.contains(&focused) {
                return inside;
            }
            seen.push(focused);
            inside += usize::from(in_page);
        }
        panic!("Tab never came round");
    }

    #[test]
    fn counts_errors_and_folder_problems() {
        let mut daemon = FakeDaemon::seeded();
        daemon.break_shooter(false);
        daemon.break_settings(false);
        let found = problems(&daemon.config);
        let said: Vec<_> = (found.iter())
            .map(|p| (p.file.as_deref(), p.line, p.message.as_str()))
            .collect();
        let shooter = (
            Some("profiles/shooter.toml"),
            Some(14),
            r#"unknown key "dpi_stage""#,
        );
        let settings = (
            Some("settings.toml"),
            Some(3),
            r#"pinned profile "racer" doesn't exist"#,
        );
        assert_eq!(said, [shooter, settings]);
        assert_eq!(title(found.len()), "2 problems");
        assert_eq!(title(1), "1 problem");

        // A warning doesn't count; a folder problem does, and has no place in a file.
        daemon.config.files[0].diagnostics.insert(
            0,
            ConfigDiagnostic {
                severity: ConfigSeverity::Warning,
                line: 2,
                column: 1,
                path: String::new(),
                message: "unknown setting".into(),
            },
        );
        daemon.config.problems.push("the folder is gone".into());
        let found = problems(&daemon.config);
        assert_eq!(found.len(), 3);
        assert_eq!((found[0].file.as_deref(), found[0].line), (None, None));
        let error = profile_error(&daemon.config, &id("shooter")).expect("shooter's");
        assert_eq!(error.line, Some(14));
        assert_eq!(profile_error(&daemon.config, &id("racing")), None);
    }

    #[gpui_kit::test]
    fn broken_profile_is_read_only_everywhere(cx: &mut TestAppContext) {
        let rate = ElementId::NamedChild(Arc::new("report-rate".into()), "500".into());
        // Per page: what is clicked, and the Tab stops left in it. Buttons keeps its two
        // views (Test buttons, Base and G-Shift), Profiles its header and search; each has the
        // banner's "Open file".
        let pages: [(View, Vec<ElementId>, usize); 4] = [
            (
                View::Buttons,
                vec![
                    "button-action".into(),
                    "button-value".into(),
                    "button-reset".into(),
                    ("callout", 1usize).into(),
                ],
                4,
            ),
            (
                View::Dpi,
                vec![
                    ("dpi-input", 1usize).into(),
                    ("dpi-default", 1usize).into(),
                    ("dpi-delete", 1usize).into(),
                    ("dpi-dot", 2usize).into(),
                    "dpi-add".into(),
                    "change-on-buttons".into(),
                    rate,
                ],
                1,
            ),
            (
                View::Lighting,
                vec![
                    "hex-logo".into(),
                    "period-logo".into(),
                    "preset-logo-1".into(),
                    "override-primary".into(),
                ],
                1,
            ),
            (
                View::Profiles,
                vec![
                    "profile-name".into(),
                    "profile-parent".into(),
                    "profile-delete".into(),
                    ("link-when", 0usize).into(),
                    "add-app".into(),
                    "never-switch".into(),
                    "pin-profile".into(),
                    "lock-lighting".into(),
                    "disable-lighting".into(),
                    ("reset", 0usize).into(),
                    ("override", 13usize).into(),
                ],
                5,
            ),
        ];
        let mut first = true;
        for (view, controls, stops) in pages {
            if !std::mem::take(&mut first) {
                cx.update(|cx| cx.refresh_windows());
            }
            let (window, mut requests, _daemon) = testing::open_on(&broken(), on(view), None, cx);
            assert!(shown(window, "read-only-banner", cx), "{view:?}");
            assert_eq!(find(window, "save-to-mouse", cx).1, Some(true), "{view:?}");
            for control in controls {
                click(window, control.clone(), cx);
                type_over(window, "9", cx);
                for key in ["down", "enter"] {
                    press(window, key, cx);
                }
                assert_eq!(sent(&mut requests), [], "{view:?} {control:?}");
            }
            assert!(shown(window, "read-only-banner", cx), "{view:?} left");
            press(window, "escape", cx);
            for key in ["tab", "shift-tab"] {
                assert_eq!(page_stops(window, key, cx), stops, "{view:?} {key}");
            }
        }
    }

    #[gpui_kit::test]
    fn a_broken_profiles_macro_is_read_only(cx: &mut TestAppContext) {
        let mut daemon = FakeDaemon::seeded();
        daemon.break_shooter(true);
        // The macro listed first is Default's.
        let file = &mut daemon.config.files[0];
        file.path = file.path.replace("shooter", "default");
        let (window, mut requests, _daemon) = testing::open_on(&daemon, on(View::Macros), None, cx);
        assert!(shown(window, "read-only-banner", cx));
        let kind = ElementId::NamedChild(Arc::new("macro-kind".into()), "Toggle".into());
        let controls: [ElementId; 6] = [
            "macro-name".into(),
            "macro-into".into(),
            kind,
            "step-delete-steps-0".into(),
            "add-step-steps".into(),
            "delete-macro".into(),
        ];
        for control in controls {
            click(window, control.clone(), cx);
            type_over(window, "9", cx);
            for key in ["down", "enter"] {
                press(window, key, cx);
            }
            assert_eq!(sent(&mut requests), [], "{control:?}");
        }
        press(window, "escape", cx);
        for key in ["tab", "shift-tab"] {
            // The banner's "Open file".
            assert_eq!(page_stops(window, key, cx), 1, "{key}");
        }
    }

    #[gpui_kit::test]
    fn a_healthy_profile_has_no_banner(cx: &mut TestAppContext) {
        let (window, _requests, _daemon) = testing::open(on(View::Buttons), cx);
        assert!(!shown(window, "read-only-banner", cx));
        assert!(!shown(window, "problems-tag", cx));
        assert!(!shown(window, "asleep-hint", cx));
        assert_ne!(find(window, "save-to-mouse", cx).1, Some(true));
    }

    #[gpui_kit::test]
    fn open_file_asks_for_the_file_and_opens_nothing(cx: &mut TestAppContext) {
        let (window, mut requests, _daemon) =
            testing::open_on(&broken(), on(View::Buttons), None, cx);
        click(window, "banner-open", cx);
        click(window, "problems-tag", cx);
        click(window, ("problem-open", 1usize), cx);
        let config = PathBuf::from(r"D:\Example\tavo\config");
        let asked = cx.update(|cx| cx.global::<Opened>().0.clone());
        let wanted = [
            config.join("profiles").join("shooter.toml"),
            config.join("settings.toml"),
        ];
        assert_eq!(asked, wanted);
        assert_eq!(sent(&mut requests), []);
    }

    /// With one device the block opens the device list; the tag in it opens the problems.
    #[gpui_kit::test]
    fn the_tag_opens_the_problems_not_the_devices(cx: &mut TestAppContext) {
        let mut daemon = broken();
        daemon.devices.retain(|d| d.kind == DeviceKind::Mouse);
        let (window, _requests, _daemon) = testing::open_on(&daemon, on(View::Buttons), None, cx);
        assert!(!shown(window, "problems", cx));
        for close in ["escape", "button", "outside"] {
            click(window, "problems-tag", cx);
            assert!(shown(window, "problems", cx), "{close}");
            assert!(!shown(window, ("device", 0usize), cx), "{close}");
            match close {
                "escape" => press(window, "escape", cx),
                "button" => click(window, "problems-close", cx),
                _ => click(window, "save-to-mouse", cx),
            }
            assert!(!shown(window, "problems", cx), "{close}");
        }
        // By keyboard too.
        let focused = |cx: &mut TestAppContext| {
            cx.update_window(window, |_, window, cx| {
                window.render_frame(cx);
                window.find("problems-tag").focused() == Some(true)
            })
            .unwrap()
        };
        for _ in 0..100 {
            if focused(cx) {
                break;
            }
            press(window, "tab", cx);
        }
        assert!(focused(cx), "Tab reaches the tag");
        press(window, "enter", cx);
        assert!(shown(window, "problems", cx));
        assert!(!shown(window, ("device", 0usize), cx), "keyboard");
        press(window, "escape", cx);

        click(window, "device-block", cx);
        assert!(
            shown(window, ("device", 0usize), cx),
            "the block still switches"
        );
    }

    #[gpui_kit::test]
    fn broken_settings_file_disables_settings_rows(cx: &mut TestAppContext) {
        let mut daemon = FakeDaemon::seeded();
        daemon.break_settings(true);
        // Locked elsewhere, so that Lighting offers "Unlock".
        daemon.settings.app.lighting_lock = Some(id("games"));
        let off = Some(true);

        let tall = Some(size(px(1280.), px(1700.)));
        let (window, _requests, _daemon) = testing::open_on(&daemon, on(View::Settings), tall, cx);
        assert_eq!(find(window, "auto-switch", cx).1, off);
        // Not a file setting.
        assert_ne!(find(window, "autostart", cx).1, off);
        assert_eq!(find(window, "pin", cx).1, off, "the sidebar's pin");

        cx.update(|cx| cx.refresh_windows());
        let (window, _requests, _daemon) = testing::open_on(&daemon, on(View::Profiles), None, cx);
        assert_eq!(find(window, "pin-profile", cx).1, off);
        assert_eq!(find(window, "lock-lighting", cx).1, off);
        assert_ne!(find(window, "never-switch", cx).1, off, "the profile's own");

        cx.update(|cx| cx.refresh_windows());
        let (window, _requests, _daemon) = testing::open_on(&daemon, on(View::Lighting), None, cx);
        assert_eq!(find(window, "lighting-unlock", cx).1, off);
    }

    #[gpui_kit::test]
    fn asleep_dims_battery_and_disables_save(cx: &mut TestAppContext) {
        let mut daemon = FakeDaemon::seeded();
        daemon.devices[0].presence = Presence::Asleep;
        let line = crate::shell::switcher::battery_line(&daemon.devices[0], 15);
        assert!(line.expect("a reading").is_dim());
        let (window, mut requests, _daemon) =
            testing::open_on(&daemon, on(View::Buttons), None, cx);
        assert!(shown(window, "asleep-hint", cx));
        assert!(!shown(window, "read-only-banner", cx));
        assert_eq!(find(window, "save-to-mouse", cx).1, Some(true));
        // The settings are files: they still take edits.
        click(window, "button-reset", cx);
        assert!(matches!(sent(&mut requests)[..], [Request::Edit(_)]));
    }
}
