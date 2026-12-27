//! What was just done with a point, said for a few seconds with "Undo".

use std::time::Instant;

use gpui_kit::*;
use honeypot_core::TaskId;

use crate::app::Shell;
use crate::screens::close_task::{self, Closed};
use honeypot_client::{ClientResult, ServiceClient};
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_view::close_task::{closed_text, has_details};
use honeypot_view::points::{Done, Undoing};
use honeypot_view::review::After;

pub struct Told {
    task: TaskId,
    done: Done,
    /// The private point to delete once this can no longer be undone.
    held: Option<String>,
    /// A task to open: its button, then the task.
    open: Option<(String, TaskId)>,
    /// The task was just closed: it can be reopened, and what was kept can be read.
    closed: Option<Closed>,
    /// Nothing is left to check on the Board.
    last: bool,
}

impl Told {
    pub fn new(task: &TaskId, done: Done) -> Self {
        Self {
            task: task.clone(),
            done,
            held: None,
            open: None,
            closed: None,
            last: false,
        }
    }

    pub fn held(mut self, private: &str) -> Self {
        self.held = Some(private.to_owned());
        self
    }

    pub fn opens(mut self, label: String, task: TaskId) -> Self {
        self.open = Some((label, task));
        self
    }
}

/// Says it. What was still to undo before is settled.
pub fn tell(shell: &mut Shell, told: Told, window: &mut Window, cx: &mut Context<Shell>) {
    if told.done.text.is_empty() {
        return;
    }
    if let Some(before) = shell.points.notice.start(told, Instant::now()) {
        settle(shell, before, window, cx);
    }
    cx.notify();
}

/// Says what another screen did with the points of a task, with a task to open.
pub fn say(
    shell: &mut Shell,
    task: &TaskId,
    text: String,
    opens: Option<(String, TaskId)>,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let told = Told::new(task, Done { text, undo: None });
    let told = match opens {
        Some((label, other)) => told.opens(label, other),
        None => told,
    };
    tell(shell, told, window, cx);
}

/// Says that a task is closed, then what its approval did (`after`): the end is cut first.
pub fn say_closed(
    shell: &mut Shell,
    closed: Closed,
    after: Option<After>,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let mut text = closed_text(&closed.title, &closed.lines);
    let mut open = None;
    if let Some(after) = after {
        text = format!("{text} {}", after.text);
        open = after.opens;
    }
    let mut told = Told::new(&closed.task, Done { text, undo: None });
    (told.open, told.closed) = (open, Some(closed));
    tell(shell, told, window, cx);
}

/// The point just handled was the last one to check. `false`: nothing is being said.
pub fn was_last(shell: &mut Shell) -> bool {
    let told = shell.points.notice.current_mut();
    told.map(|told| told.last = true).is_some()
}

/// Too late to undo: a private point is deleted for good.
fn settle(shell: &mut Shell, told: Told, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(id) = told.held else {
        return;
    };
    let task = told.task;
    let key = (task.clone(), id.clone());
    let client = std::sync::Arc::clone(&shell.store.at(&task).client);
    crate::screens::description::spawn_on(
        client,
        window,
        cx,
        move |client| client.delete_private_point(&task, &id),
        move |shell, result, _, cx| {
            // Refused, the point comes back in the list.
            shell.points.leaving.remove(&key);
            if let Err(error) = result {
                shell.store.error = Some(error.into());
            } else if let Some(read) = shell.points.read.get_mut(&key.0) {
                read.private.retain(|point| point.id != key.1);
            }
            cx.notify();
        },
    );
}

/// Every tick of the app: what is over goes.
pub fn follow(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    if let Some(told) = shell.points.notice.due(Instant::now()) {
        settle(shell, told, window, cx);
        cx.notify();
    }
}

fn call(client: &dyn ServiceClient, task: &TaskId, undo: &Undoing) -> ClientResult<()> {
    match undo {
        Undoing::Restore(id) => client.restore_point(task, *id).map(drop),
        Undoing::Judge(id, judgement) => client.judge_point(task, *id, judgement).map(drop),
        Undoing::TakeBack(ids) => {
            (ids.iter()).try_for_each(|id| client.take_back_point(task, *id).map(drop))
        }
        Undoing::Promise(back) => {
            (back.iter()).try_for_each(|(ids, to)| client.promise_points(task, ids, *to).map(drop))
        }
        Undoing::Delete(id) => client.delete_point(task, *id).map(drop),
        Undoing::DeletePrivate(id) => client.delete_private_point(task, id).map(drop),
        Undoing::NotSentYet => Ok(()),
    }
}

fn undo(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(told) = shell.points.notice.undo() else {
        return;
    };
    let Some(undo) = told.done.undo else {
        return;
    };
    let task = told.task;
    let said = Done {
        text: undo.undone,
        undo: None,
    };
    if let Some(id) = told.held {
        shell.points.leaving.remove(&(task.clone(), id));
        tell(shell, Told::new(&task, said), window, cx);
        return;
    }
    let (id, of) = (task.clone(), undo.call);
    shell.call_to(
        shell.machine_of(&task),
        window,
        cx,
        move |client| call(client, &id, &of),
        move |shell, (), window, cx| tell(shell, Told::new(&task, said), window, cx),
    );
    cx.notify();
}

/// In the free part of the status bar, whatever the page: over no button, and nothing moves.
pub fn render(shell: &Shell, cx: &mut Context<Shell>) -> Option<impl IntoElement + use<>> {
    let told = shell.points.notice.current()?;
    let back = told.done.undo.as_ref().map(|words| {
        said_action("point-undo", words.label.clone())
            .child(words.label.clone())
            .on_click(cx.listener(|shell, _, window, cx| undo(shell, window, cx)))
    });
    let open = told.open.as_ref().map(|(label, task)| {
        let task = task.clone();
        said_action("point-task-open", label.clone())
            .child(label.clone())
            .on_click(cx.listener(move |shell, _, window, cx| {
                let _ = shell.points.notice.undo();
                shell.open_task(&task, window, cx);
            }))
    });
    let details = told
        .closed
        .as_ref()
        .filter(|closed| has_details(&closed.lines));
    let details = details.map(|_| {
        let label = tr("ui.close_task.details");
        said_action("task-closed-details", label.clone())
            .child(label)
            .on_click(cx.listener(|shell, _, _, cx| {
                if let Some(closed) = shell.points.notice.undo().and_then(|told| told.closed) {
                    close_task::show_report(shell, closed);
                }
                cx.notify();
            }))
    });
    let reopen = told.closed.as_ref().map(|_| {
        let label = tr("ui.close_task.reopen");
        said_action("task-closed-reopen", label.clone())
            .child(label)
            .on_click(cx.listener(|shell, _, window, cx| {
                if let Some(closed) = shell.points.notice.undo().and_then(|told| told.closed) {
                    close_task::reopen(shell, closed.project, closed.task, window, cx);
                }
                cx.notify();
            }))
    });
    let mut text = told.done.text.clone();
    if told.last {
        text = format!("{text}. {}", tr("ui.since.all_checked"));
    }
    let actions = back.into_iter().chain(open).chain(details).chain(reopen);
    Some(said_line("point-said", text, actions))
}
