//! What a slot on the mouse holds against what saving would write: the settings that differ, or
//! why nothing could be compared. Read-only; the daemon works the rows out.

use std::time::{Duration, SystemTime};

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use tavo_core::OnboardDiff;

use crate::assets::MONO_FONT;
use crate::model::ago;
use crate::theme::ActivePalette as _;

/// What the list leaves out, whatever the profile says: the slot holds no lighting; it does hold a
/// G-Shift layer, which isn't decoded here.
pub(crate) const NOT_STORED: &str =
    "Lighting isn't stored on the mouse, and the G-Shift layer isn't compared";

/// What the list is about, before it's drawn. "Matches" is the last thing to say: anything the
/// daemon couldn't compare, and any bytes it doesn't read, come first.
#[derive(Debug, PartialEq)]
enum Verdict {
    CannotCompare(String),
    Rows,
    UnreadBytes,
    Matches,
}

fn verdict(d: &OnboardDiff) -> Verdict {
    if let Some(why) = &d.cannot_compare {
        Verdict::CannotCompare(why.clone())
    } else if !d.rows.is_empty() {
        Verdict::Rows
    } else if d.unread_bytes_differ {
        Verdict::UnreadBytes
    } else {
        Verdict::Matches
    }
}

/// The line above the list.
pub(crate) fn summary(d: &OnboardDiff) -> String {
    match verdict(d) {
        Verdict::CannotCompare(why) => format!("Can't compare: {why}"),
        Verdict::Rows => match d.rows.len() {
            1 => "1 setting differs".into(),
            n => format!("{n} settings differ"),
        },
        Verdict::UnreadBytes => "Differs in bytes tavo doesn't read".into(),
        Verdict::Matches => "Matches the mouse".into(),
    }
}

/// "23 more settings match", under a list of rows.
pub(crate) fn matching_line(d: &OnboardDiff) -> Option<String> {
    if verdict(d) != Verdict::Rows {
        return None;
    }
    match d.matching {
        0 => None,
        1 => Some("1 more setting matches".into()),
        n => Some(format!("{n} more settings match")),
    }
}

/// "read 3 min ago": how old what the list was worked out from is.
pub(crate) fn read_line(d: &OnboardDiff, now: SystemTime) -> Option<String> {
    let at = SystemTime::UNIX_EPOCH + Duration::from_secs(d.read_at?);
    Some(format!("read {}", ago(at, now)))
}

/// What this profile can't put on the slot, then what no profile can.
pub(crate) fn notes(d: &OnboardDiff) -> Vec<String> {
    let mut notes = d.not_stored.clone();
    notes.push(NOT_STORED.to_owned());
    notes
}

/// The diff as a three-column list (setting, profile, on the mouse) under a summary line.
#[derive(IntoElement)]
pub struct OnboardDiffList {
    diff: OnboardDiff,
    now: SystemTime,
}

impl OnboardDiffList {
    pub fn new(diff: &OnboardDiff, now: SystemTime) -> Self {
        Self {
            diff: diff.clone(),
            now,
        }
    }
}

impl RenderOnce for OnboardDiffList {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = cx.palette();
        let d = &self.diff;
        let mono = || {
            div()
                .font_family(MONO_FONT)
                .text_size(px(12.))
                .line_height(px(16.))
        };
        let verdict = verdict(d);
        let (id, colour) = match verdict {
            Verdict::CannotCompare(_) => ("diff-cannot", p.yellow),
            Verdict::Rows => ("diff-summary", p.text),
            Verdict::UnreadBytes => ("diff-unread", p.yellow),
            Verdict::Matches => ("diff-matches", p.green),
        };
        let cell = |text: String, colour| mono().min_w_0().flex_1().text_color(colour).child(text);
        let header = || {
            let label = |text: &'static str| {
                mono()
                    .min_w_0()
                    .flex_1()
                    .text_color(p.muted_text)
                    .child(text)
            };
            div()
                .flex()
                .gap(px(12.))
                .pb(px(2.))
                .border_b_1()
                .border_color(p.border)
                .child(label("Setting"))
                .child(label("Profile"))
                .child(label("On the mouse"))
        };
        let rows = d.rows.iter().enumerate().map(|(i, row)| {
            div()
                .id(("diff-row", i))
                .test_support()
                .flex()
                .gap(px(12.))
                .child(cell(row.setting.clone(), p.list_text))
                .child(cell(row.profile.clone(), p.text))
                .child(cell(row.mouse.clone(), p.text))
        });
        let listed = verdict == Verdict::Rows;
        div()
            .id("onboard-diff")
            .test_support()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(
                mono()
                    .id(id)
                    .test_support()
                    .text_color(colour)
                    .child(summary(d)),
            )
            .when(listed, |list| {
                list.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .child(header())
                        .children(rows),
                )
            })
            .children(matching_line(d).map(|line| mono().text_color(p.muted_text).child(line)))
            .child(
                div()
                    .id("diff-note")
                    .test_support()
                    .flex()
                    .flex_col()
                    .children(
                        notes(d)
                            .into_iter()
                            .map(|note| mono().text_color(p.muted_text).child(note)),
                    ),
            )
            .children(
                read_line(d, self.now).map(|line| mono().text_color(p.muted_text).child(line)),
            )
    }
}
