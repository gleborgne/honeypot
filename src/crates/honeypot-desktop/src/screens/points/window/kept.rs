//! What is being written, on the disk: the words are there again after the app was closed, even
//! with the window open, with what they were to become. The pictures last as long as the app.

use std::time::{Duration, Instant};

use gpui_kit::*;
use honeypot_core::{MachineId, ProjectId, TaskId};

use super::{Draft, NoteWindow};
use crate::prefs::{self, KeptSpot, NoteDraft};
use honeypot_client::description as links;
use honeypot_view::points::For;
use honeypot_view::quick_note::{Mode, Spot};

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
        spot: kept.spot.map(|spot| Spot {
            machine: spot.machine.map(MachineId::from),
            project: spot.project.map(ProjectId::from),
        }),
        text: kept.text,
        pictures: Vec::new(),
    })
}

impl NoteWindow {
    /// `None`: nothing is written, or it was sent.
    fn words_to_keep(&self, cx: &App) -> Option<NoteDraft> {
        // A link to a picture that is not kept would show nothing.
        let text = (self.field.added().iter()).fold(self.field.typed(cx), |text, (name, _)| {
            links::remove_link_lines(&text, name)
        });
        let written = self.done.is_none() && !text.trim().is_empty();
        written.then(|| NoteDraft {
            text,
            new_task: self.mode == Mode::Task,
            task: self.task.as_ref().map(ToString::to_string),
            private: self.keep == For::Me,
            spot: self.spot_to_keep().map(|spot| KeptSpot {
                machine: spot.machine.map(|id| id.to_string()),
                project: spot.project.map(|id| id.to_string()),
            }),
        })
    }

    /// Called often: writes only what changed, off the UI thread, and again what was refused.
    pub(super) fn keep_words(&mut self, cx: &mut Context<Self>) {
        if self.kept_at.elapsed() < PACE {
            return;
        }
        self.kept_at = Instant::now();
        if !prefs::set_note_draft(self.words_to_keep(cx)) {
            self.say_unsaved(false, cx);
            return;
        }
        if self.writing {
            return;
        }
        self.writing = true;
        let running = cx.background_executor().spawn(async { prefs::flush() });
        cx.spawn(async move |this, cx| {
            let result = running.await;
            let _ = this.update(cx, |this, cx| {
                this.writing = false;
                this.say_unsaved(result.is_err(), cx);
            });
        })
        .detach();
    }

    fn say_unsaved(&mut self, unsaved: bool, cx: &mut Context<Self>) {
        if self.unsaved != unsaved {
            self.unsaved = unsaved;
            cx.notify();
        }
    }

    /// The window closes. `false`: the words are not on the disk and nobody was told.
    pub(super) fn keep_now(&mut self, cx: &mut Context<Self>) -> bool {
        let words = self.words_to_keep(cx);
        let any = words.is_some();
        prefs::set_note_draft(words);
        let told = self.unsaved;
        self.say_unsaved(prefs::flush().is_err() && any, cx);
        told || !self.unsaved
    }
}
