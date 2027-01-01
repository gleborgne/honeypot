//! Who moves the app: the person, or the answer to something they asked before.
//!
//! Going to another screen closes what covers the page, because the person who goes there is done
//! with it. An answer comes when it can, while they may write something else: it never closes
//! anything. The page it opens waits until nothing covers the screen.
//!
//! [`ask`] is the way to run a job off the UI thread: what it does with the result is known to be
//! an answer, with nothing to say at each place.

use gpui_kit::*;

use super::Shell;

type Turn = Box<dyn FnOnce(&mut Shell, &mut Window, &mut Context<Shell>)>;

#[derive(Default)]
pub(super) struct Answers {
    /// What runs now is the answer to something asked before, not a gesture.
    running: bool,
    /// The page to open once nothing covers the screen. The last one asked for.
    next: Option<Turn>,
}

/// Runs `job` off the UI thread, then `done` with its result, as an answer.
pub(crate) fn ask<T: Send + 'static>(
    window: &mut Window,
    cx: &mut Context<Shell>,
    job: impl FnOnce() -> T + Send + 'static,
    done: impl FnOnce(&mut Shell, T, &mut Window, &mut Context<Shell>) + 'static,
) {
    let running = cx.background_executor().spawn(async move { job() });
    cx.spawn_in(window, async move |this, cx| {
        let result = running.await;
        let _ = this.update_in(cx, |shell, window, cx| {
            shell.answer(|shell| done(shell, result, window, cx));
        });
    })
    .detach();
}

impl Shell {
    /// Does `act` as an answer: it moves no page under what the person has open.
    pub(super) fn answer<R>(&mut self, act: impl FnOnce(&mut Self) -> R) -> R {
        let before = std::mem::replace(&mut self.answers.running, true);
        let result = act(self);
        self.answers.running = before;
        result
    }

    pub(super) fn is_answer(&self) -> bool {
        self.answers.running
    }

    /// To call before the page changes, with what changes it. `true`: an answer asks for it while
    /// something covers the screen, so `turn` is done later and the caller stops there.
    pub(crate) fn waits_to_turn(
        &mut self,
        window: &Window,
        cx: &App,
        turn: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> bool {
        // Whoever moves now, what waited is older.
        self.answers.next = None;
        let waits = self.answers.running && self.is_covered(window, cx);
        if waits {
            self.answers.next = Some(Box::new(turn));
        }
        waits
    }

    /// Opens the page that waited, once nothing covers the screen.
    pub(super) fn turn_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.answers.next.is_none() || self.is_covered(window, cx) {
            return;
        }
        if let Some(turn) = self.answers.next.take() {
            self.answer(|shell| turn(shell, window, cx));
            cx.notify();
        }
    }

    /// The person has a dialog, a sheet or a menu open. Those that hold words are asked too: just
    /// opened, they are not drawn yet.
    fn is_covered(&self, window: &Window, cx: &App) -> bool {
        crate::focus::overlay_open(self, window, cx)
            || self.new_task.is_open()
            || self.points.writing()
            || self.prepare.dialog_open()
            || self.sheets.is_open()
            || self.settings.dialog
    }
}
