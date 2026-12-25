//! What is being written, on the disk: the words are there again after the app was closed, even
//! with the window open. The pictures and a project picked by hand last as long as the app.

use std::time::{Duration, Instant};

use gpui_kit::*;
use honeypot_core::TaskId;

use super::{Draft, NoteWindow};
use crate::prefs::{self, NoteDraft};
use honeypot_view::points::For;
use honeypot_view::quick_note::Mode;

/// Between two writings while the human types.
const PACE: Duration = Duration::from_secs(1);

/// The words of the last run of the app.
pub(super) fn last_run() -> Option<Draft> {
    prefs::note_draft().map(|kept| Draft {
        mode: match kept.new_task {
            true => Mode::Task,
            false => Mode::Point,
        },
        task: kept.task.map(TaskId::from),
        keep: match kept.private {
            true => For::Me,
            false => For::Task,
        },
        spot: None,
        text: kept.text,
        pictures: Vec::new(),
    })
}

/// Keeps the words of `draft`, or forgets them once they were sent.
pub(super) fn write(draft: Option<&Draft>) {
    let words = draft.filter(|draft| !draft.text.trim().is_empty());
    prefs::set_note_draft(words.map(|draft| NoteDraft {
        text: draft.text.clone(),
        new_task: draft.mode == Mode::Task,
        task: draft.task.as_ref().map(ToString::to_string),
        private: draft.keep == For::Me,
    }));
}

impl NoteWindow {
    /// Called often: writes only what changed.
    pub(super) fn keep_words(&mut self, cx: &App) {
        if self.kept_at.elapsed() < PACE {
            return;
        }
        self.kept_at = Instant::now();
        write(self.unsent(cx).as_ref());
    }
}
