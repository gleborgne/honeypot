//! Keeps what is written on a review in the service, a moment after the last key.

use std::time::Duration;

use gpui_kit::*;
use honeypot_core::TaskId;

use super::{Guided, GuidedState, decide, reads};
use crate::app::Shell;

const QUIET: Duration = Duration::from_millis(600);

impl GuidedState {
    pub(super) fn of(&mut self, task: &TaskId) -> Option<&mut Guided> {
        match self.open.as_mut().filter(|open| &open.task == task) {
            Some(open) => Some(open),
            None => self.left.get_mut(task),
        }
    }

    pub(super) fn is_open(&self, task: &TaskId) -> bool {
        self.open.as_ref().is_some_and(|open| &open.task == task)
    }

    /// The reviews with something the service does not have.
    fn to_save(&self) -> Vec<TaskId> {
        let all = self.open.iter().chain(self.left.values());
        let ready = all.filter(|g| !g.saving && !g.sending && g.writing.to_save().is_some());
        ready.map(|guided| guided.task.clone()).collect()
    }
}

/// Plans a save when something was written. Called at each draw.
pub(super) fn keep(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    shell.review.pull(cx);
    let state = &mut shell.review.guided;
    if state.planned || state.to_save().is_empty() {
        return;
    }
    state.planned = true;
    let wait = cx.background_executor().timer(QUIET);
    cx.spawn_in(window, async move |this, cx| {
        wait.await;
        let _ = this.update_in(cx, |shell, window, cx| {
            shell.review.guided.planned = false;
            shell.review.pull(cx);
            for task in shell.review.guided.to_save() {
                save(shell, task, window, cx);
            }
        });
    })
    .detach();
}

fn save(shell: &mut Shell, task: TaskId, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(guided) = shell.review.guided.of(&task) else {
        return;
    };
    let Some(draft) = guided.writing.to_save() else {
        return;
    };
    guided.saving = true;
    let of = task.clone();
    let tried = draft.clone();
    reads::run(
        shell,
        &task.clone(),
        window,
        cx,
        move |client| client.save_review_draft(&of, &draft),
        move |shell, saved, window, cx| {
            let open = shell.review.guided.open.as_ref();
            let here = open.is_some_and(|open| open.task == task);
            if let Some(guided) = shell.review.guided.of(&task) {
                guided.saving = false;
            }
            match saved {
                Ok(saved) if here => {
                    (shell.review).rewrite(window, cx, |writing| writing.saved(saved));
                }
                saved => {
                    if let Some(guided) = shell.review.guided.of(&task) {
                        match saved {
                            Ok(saved) => guided.writing.saved(saved),
                            Err(error) => guided.writing.not_saved(tried, error),
                        }
                    }
                }
            }
            if here {
                decide::resume(shell, window, cx);
            }
        },
    );
}
