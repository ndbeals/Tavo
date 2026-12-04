//! Undo history: whole-config steps, merged the way a continuous edit merges, with a limit of 100
//! steps.
//!
//! Nothing here prints a config: `Debug` shows labels and counts only.

use std::collections::VecDeque;
use std::fmt;
use std::sync::Arc;

use super::core::Config;

/// The most steps kept. A new one pushes out the oldest.
const MAX_STEPS: usize = 100;

/// One undoable change: the whole config before and after it.
pub struct Step {
    /// What the user sees, such as "Edited profiles/main.toml".
    pub label: String,
    /// What the change was about. A continuous change merges into the open step only if that step
    /// has the same target. `None` never merges.
    pub target: Option<String>,
    pub before: Arc<Config>,
    pub after: Arc<Config>,
}

/// Only the label: a config is large, and not worth printing.
impl fmt::Debug for Step {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Step")
            .field("label", &self.label)
            .finish_non_exhaustive()
    }
}

#[derive(Default)]
pub struct History {
    undo: VecDeque<Step>,
    redo: Vec<Step>,
    /// Whether the last step can still take a continuous change.
    open: bool,
}

impl History {
    /// Adds a step of its own (a hand edit, one change at a time). Clears redo, and ends the open
    /// step.
    pub fn push(&mut self, step: Step) {
        self.redo.clear();
        self.open = false;
        self.add(step);
    }

    /// Adds a continuous change (a drag, typing). It merges into the last step if that one is
    /// open and has the same target: the merged step keeps its first `before` and takes the new
    /// `after` and label. Clears redo.
    pub fn record(&mut self, step: Step) {
        self.redo.clear();
        if self.open
            && let Some(target) = &step.target
            && let Some(last) = self.undo.back_mut()
            && last.target.as_ref() == Some(target)
        {
            last.label = step.label;
            last.after = step.after;
            return;
        }
        self.open = step.target.is_some();
        self.add(step);
    }

    /// Ends the open step, so the next change starts a new one.
    pub fn close(&mut self) {
        self.open = false;
    }

    /// Every config the steps hold, undo and redo.
    #[cfg(test)]
    pub fn configs(&self) -> impl Iterator<Item = &Config> {
        let steps = self.undo.iter().chain(&self.redo);
        steps.flat_map(|step| [&*step.before, &*step.after])
    }

    /// Whether there's something to undo, and whether there's something to redo.
    pub fn status(&self) -> (bool, bool) {
        (!self.undo.is_empty(), !self.redo.is_empty())
    }

    /// The newest step that can be undone.
    pub fn next_undo(&self) -> Option<&Step> {
        self.undo.back()
    }

    /// The newest step that can be redone.
    pub fn next_redo(&self) -> Option<&Step> {
        self.redo.last()
    }

    /// Moves the newest undo step to redo, once its change has been made and saved. Ends the
    /// open step.
    pub fn undone(&mut self) {
        self.open = false;
        if let Some(step) = self.undo.pop_back() {
            self.redo.push(step);
        }
    }

    /// Moves the newest redo step back to undo, once its change has been made and saved. Ends
    /// the open step, and keeps the rest of redo.
    pub fn redone(&mut self) {
        self.open = false;
        if let Some(step) = self.redo.pop() {
            self.add(step);
        }
    }

    /// Renames the newest undo step.
    pub fn relabel_newest(&mut self, label: String) {
        if let Some(step) = self.undo.back_mut() {
            step.label = label;
        }
    }

    /// Drops the newest undo step, without undoing it, and says what it was called. Ends the open
    /// step, and keeps redo.
    pub fn skip(&mut self) -> Option<String> {
        self.open = false;
        self.undo.pop_back().map(|step| step.label)
    }

    /// The newest step that can be undone.
    #[cfg(test)]
    pub(super) fn last(&self) -> Option<&Step> {
        self.undo.back()
    }

    fn add(&mut self, step: Step) {
        self.undo.push_back(step);
        while self.undo.len() > MAX_STEPS {
            self.undo.pop_front();
        }
    }
}

impl fmt::Debug for History {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("History")
            .field("undo", &self.undo.len())
            .field("redo", &self.redo.len())
            .field("open", &self.open)
            .finish()
    }
}
