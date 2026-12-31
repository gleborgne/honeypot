//! "Close the task" (spec §8). A finished task closes at once: closing can be undone and never
//! destroys work, so the status bar says it, with "Reopen". One dialog at most, for what has to be
//! known first: a command still running in the task, or a review approved on the way, with what
//! changed since and what becomes of its open points. Closed tasks have their own group on the
//! Board and in the task list, where they can be reopened or deleted.
//!
//! The service does the work and decides what is safe to delete: the UI only asks and shows.

use gpui_kit::*;
use honeypot_core::{ExecutionId, ExecutionStatus, OpenChoice, ProjectId, RequestId, TaskId};

use crate::app::{Route, Shell};
use crate::screens::decisions::sending;
use crate::screens::points;
use crate::screens::review::{self, hand_edits};
use crate::screens::thread;
use honeypot_client::board::BoardTask;
use honeypot_client::*;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::theme::{self, c};
use honeypot_view::close_task::{CloseLook, has_moved};
use honeypot_view::review::{OpenLine, is_approved};

/// A task to close, or closed: `lines` is what the service freed and kept.
#[derive(Debug, Clone)]
pub struct Closed {
    pub project: ProjectId,
    pub task: TaskId,
    pub title: String,
    pub lines: Vec<ReleasedLine>,
}

impl Closed {
    pub fn new(task: &BoardTask, lines: Vec<ReleasedLine>) -> Self {
        Self {
            project: project_of(task),
            task: task.id.clone(),
            title: task.title.clone(),
            lines,
        }
    }
}

/// The last review of the task, approved on the way: the human did not open it.
pub struct Approving {
    request: RequestId,
    execution: ExecutionId,
    /// What waits there; `None` while it is read.
    look: Option<CloseLook>,
    /// The service held the approval back: what is shown is not what was shown first.
    moved: bool,
    /// It was held back for its open points.
    points: bool,
    /// The agents changed no file: there is nothing to approve in the words.
    unchanged: bool,
}

impl Approving {
    /// Nothing was changed, by the agents or since: the user only closes the task.
    fn only_closes(&self) -> bool {
        self.unchanged
            && self
                .look
                .as_ref()
                .is_none_or(|look| look.edits().is_empty())
    }

    fn title(&self) -> &'static str {
        match self.only_closes() {
            true => "ui.close_task.title",
            false => "ui.close_task.title_approve",
        }
    }

    fn explained(&self) -> SharedString {
        match self.only_closes() {
            true => tr("ui.close_task.explain_unchanged"),
            false => tr("ui.close_task.explain_approve"),
        }
    }

    fn confirm(&self) -> SharedString {
        match self.only_closes() {
            true => tr("ui.close_task.confirm"),
            false => tr("ui.review.quick.approve_close"),
        }
    }
}

/// The one dialog: a question before closing, or the report when the human asks for it.
pub struct CloseTaskDialog {
    pub of: Closed,
    pub approve: Option<Approving>,
    /// The request is on its way.
    pub busy: bool,
    /// Shows what the service freed and kept, instead of asking.
    pub report: bool,
    /// Why the service refused; shown in the dialog.
    pub error: Option<String>,
}

impl CloseTaskDialog {
    pub fn new(of: Closed) -> Self {
        Self {
            of,
            approve: None,
            busy: false,
            report: false,
            error: None,
        }
    }
}

/// A task can be closed once its latest execution is over (only one runs at a time).
pub fn can_close(status: Option<ExecutionStatus>) -> bool {
    status.is_some_and(api::is_final)
}

/// The "Close the task" button of a finished task's header; `None` while it runs. `square`: with
/// a border, as its neighbours.
pub fn close_button(
    card: &TaskCard,
    status: ExecutionStatus,
    square: bool,
    cx: &mut Context<Shell>,
) -> Option<Stateful<Div>> {
    if !can_close(Some(status)) {
        return None;
    }
    let (id, sign, label) = ("close-task", AppIcon::Archive, tr("ui.close_task.button"));
    let button = if square {
        super::lifecycle::square(id, sign, label)
    } else {
        icon_button(id, sign, label, IconBtnKind::Ghost)
    };
    let (project, task, title) = (card.project.clone(), card.id.clone(), card.title.clone());
    Some(button.on_click(cx.listener(move |this, _, window, cx| {
        ask(this, &project, &task, &title, window, cx);
    })))
}

/// Closes a finished task, at once unless a command still runs in one of its terminals.
pub fn ask(
    shell: &mut Shell,
    project: &ProjectId,
    task: &TaskId,
    title: &str,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let of = Closed {
        project: project.clone(),
        task: task.clone(),
        title: title.to_owned(),
        lines: Vec::new(),
    };
    if thread::runs_in(shell, task, cx) {
        shell.close_task = Some(CloseTaskDialog::new(of));
    } else {
        points::say(shell, task, closing(&of), None, window, cx);
        close(shell, of, window, cx);
    }
    cx.notify();
}

/// Opens the dialog of a task whose last review is approved without being opened, and reads what
/// waits there: everything there is to know is in this one dialog.
pub fn ask_approved(
    shell: &mut Shell,
    review: &Decision,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let mut dialog = CloseTaskDialog::new(Closed {
        project: review.project.clone(),
        task: review.task.clone(),
        title: review.task_title.clone(),
        lines: Vec::new(),
    });
    dialog.approve = Some(Approving {
        request: review.id.clone(),
        execution: review.execution.clone(),
        look: None,
        moved: false,
        points: false,
        unchanged: super::decisions::is_unchanged(review),
    });
    shell.close_task = Some(dialog);
    read(shell, window, cx);
}

/// What was freed and what was kept, when the human asks for it.
pub fn show_report(shell: &mut Shell, closed: Closed) {
    let mut dialog = CloseTaskDialog::new(closed);
    dialog.report = true;
    shell.close_task = Some(dialog);
}

fn closing(of: &Closed) -> String {
    trf("ui.close_task.closing", &[("task", of.title.clone())]).to_string()
}

fn why(error: &ClientError) -> String {
    match error {
        // The connection was not there: nothing left.
        ClientError::Loading => tr("ui.sent.no_reply").to_string(),
        error => error.to_string(),
    }
}

/// The dialog of this task, if it is still the one on screen.
fn dialog_of<'a>(shell: &'a mut Shell, task: &TaskId) -> Option<&'a mut CloseTaskDialog> {
    let dialog = shell.close_task.as_mut();
    dialog.filter(|dialog| &dialog.of.task == task && !dialog.report)
}

fn leave(shell: &mut Shell, task: &TaskId) {
    if dialog_of(shell, task).is_some() {
        shell.close_task = None;
    }
}

/// Reads the review that waits: its code and its points, together.
fn read(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(dialog) = shell.close_task.as_mut() else {
        return;
    };
    let Some(approving) = dialog.approve.as_mut() else {
        return;
    };
    dialog.error = None;
    approving.look = None;
    let (run, request) = (approving.execution.clone(), approving.request.clone());
    let (task, asked) = (dialog.of.task.clone(), request.clone());
    shell.call_to(
        shell.machine_asking(&request),
        window,
        cx,
        move |client| {
            Ok(client.review_code(&run).map(|code| {
                // Not readable: the service still refuses to leave points open without a word.
                let guide = client.review_guide(&run, Some(&asked)).unwrap_or_default();
                CloseLook::new(code, guide)
            }))
        },
        move |shell, result, window, cx| {
            let known = shell.store.board_task(&task).cloned();
            let Some(dialog) = dialog_of(shell, &task) else {
                return;
            };
            let approving = dialog.approve.as_mut();
            let Some(approving) = approving.filter(|a| a.request == request) else {
                return;
            };
            match result {
                Ok(look) => {
                    let choices = known.and_then(|known| look.choices(&known));
                    let lost = approving.points && choices.is_none();
                    approving.look = Some(look);
                    // Its points are open and cannot be shown here: they are chosen in the review.
                    if lost && review::choose(shell, request.as_str(), true, window, cx) {
                        leave(shell, &task);
                    }
                }
                Err(error) => dialog.error = Some(why(&error)),
            }
            cx.notify();
        },
    );
    cx.notify();
}

/// The button of the dialog.
fn go(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(dialog) = shell.close_task.as_mut().filter(|dialog| !dialog.busy) else {
        return;
    };
    match &dialog.approve {
        Some(Approving { look: None, .. }) => read(shell, window, cx),
        Some(approving) => {
            let words = approving.confirm();
            approve(shell, None, words, window, cx)
        }
        None => {
            (dialog.busy, dialog.error) = (true, None);
            let of = dialog.of.clone();
            close(shell, of, window, cx);
        }
    }
    cx.notify();
}

fn close(shell: &mut Shell, mut of: Closed, window: &mut Window, cx: &mut Context<Shell>) {
    // Its folders can go only when no shell stands in them.
    let stopped = thread::stop_all(shell, &of.task, cx);
    let (project, task) = (of.project.clone(), of.task.clone());
    shell.call_to(
        shell.machine_of(&of.task),
        window,
        cx,
        move |client| {
            stopped();
            // A refusal is said in the dialog: the banner is cleared by the reload.
            Ok(client.close_task(&project, &task))
        },
        move |shell, result, window, cx| {
            shell.store.refresh();
            match result {
                Ok(lines) => {
                    leave(shell, &of.task);
                    of.lines = lines;
                    points::say_closed(shell, of, None, window, cx);
                }
                Err(error) => {
                    let said = Some(why(&error));
                    if let Some(dialog) = dialog_of(shell, &of.task) {
                        (dialog.busy, dialog.error) = (false, said);
                    } else if shell.close_task.is_some() {
                        shell.store.error = Some(error.into());
                    } else {
                        let mut dialog = CloseTaskDialog::new(of);
                        dialog.error = said;
                        shell.close_task = Some(dialog);
                    }
                }
            }
            cx.notify();
        },
    );
}

/// Approves the review, then closes its task. `words`: what was pressed.
fn approve(
    shell: &mut Shell,
    open: Option<OpenChoice>,
    words: SharedString,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let dialog = shell.close_task.as_ref().filter(|dialog| !dialog.busy);
    let Some((of, approving)) = dialog.and_then(|d| Some((d.of.clone(), d.approve.as_ref()?)))
    else {
        return;
    };
    let Some(look) = &approving.look else {
        return;
    };
    let (decision, request) = (look.decision(open), approving.request.clone());
    if !sending::start(shell, request.as_str(), words) {
        return;
    }
    if let Some(dialog) = shell.close_task.as_mut() {
        (dialog.busy, dialog.error) = (true, None);
    }
    // Sent back, the task goes on: its terminals stay.
    let frees = open != Some(OpenChoice::SendBack);
    let stopped = frees.then(|| thread::stop_all(shell, &of.task, cx));
    let (task, id) = (of.task.clone(), request.clone());
    shell.call_to(
        shell.machine_of(&of.task),
        window,
        cx,
        move |client| {
            if let Some(stopped) = stopped {
                stopped();
            }
            Ok(client.approve_task(&task, &id, &decision))
        },
        move |shell, result, window, cx| {
            match result {
                Ok(done) => approved(shell, of, &request, done, window, cx),
                Err(error) => held_back(shell, &of.task, &request, &error, window, cx),
            }
            shell.store.refresh();
            cx.notify();
        },
    );
    cx.notify();
}

fn approved(
    shell: &mut Shell,
    mut of: Closed,
    request: &RequestId,
    done: ApprovedTask,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    // Said from what was decided, before anything is read again.
    let known = shell.store.board_task(&of.task).cloned();
    let look = dialog_of(shell, &of.task).and_then(|dialog| dialog.approve.take()?.look);
    let after = look
        .zip(known)
        .map(|(look, known)| look.after(&known, &done.decided));
    sending::finish(shell, request.as_str(), None, window, cx);
    leave(shell, &of.task);
    if !done.decided.goes_on() {
        of.lines = done.resources;
        points::say_closed(shell, of, after, window, cx);
    } else if let Some(after) = after {
        points::say(shell, &of.task, after.text, after.opens, window, cx);
    }
}

/// The service refused. What moved is read again in the same dialog: never a second one.
fn held_back(
    shell: &mut Shell,
    task: &TaskId,
    request: &RequestId,
    error: &ClientError,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    // The review is approved, its run was still ending: only closing is left to do again.
    let done = is_approved(error);
    let refused = (!done).then_some(error);
    sending::finish(shell, request.as_str(), refused, window, cx);
    let moved = has_moved(error);
    if moved {
        // Not a failure to say on the card: the dialog shows what is new.
        shell.decisions.forget_sent(request.as_str());
    }
    let Some(dialog) = dialog_of(shell, task) else {
        return;
    };
    dialog.busy = false;
    dialog.error = Some(why(error));
    if done {
        dialog.approve = None;
    } else if let Some(approving) = dialog.approve.as_mut() {
        if moved {
            approving.moved = true;
            approving.points = sending::opens_points(error);
            read(shell, window, cx);
        } else if let Some(look) = approving.look.as_mut() {
            look.refused(error);
        }
    }
}

/// Opens the review instead: nothing was approved.
fn see_review(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    if let Some(dialog) = shell.close_task.take() {
        shell.go(Route::Review(dialog.of.task), window, cx);
    }
}

/// "Reopen" on the row of a closed task, which opens the task.
pub fn reopen_icon(task: &BoardTask, cx: &mut Context<Shell>) -> Stateful<Div> {
    let (project, id) = (project_of(task), task.id.clone());
    icon_button(
        SharedString::from(format!("reopen-task-{id}")),
        AppIcon::Reopen,
        tr("ui.icons.reopen"),
        IconBtnKind::Ghost,
    )
    .on_click(cx.listener(move |this, _, window, cx| {
        cx.stop_propagation();
        reopen(this, project.clone(), id.clone(), window, cx);
    }))
}

pub fn project_of(task: &BoardTask) -> ProjectId {
    task.project()
        .cloned()
        .unwrap_or_else(|| api::NO_PROJECT.into())
}

pub fn reopen(
    shell: &mut Shell,
    project: ProjectId,
    task: TaskId,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    shell.call_to(
        shell.machine_of(&task),
        window,
        cx,
        move |client| client.reopen_task(&project, &task),
        |shell, (), _, cx| {
            shell.store.refresh();
            cx.notify();
        },
    );
}

pub(super) fn report_line(line: &ReleasedLine) -> Div {
    let kind = tr(&format!("ui.close_task.kind.{}", line.kind));
    let (text, color, mark) = match line.outcome {
        ReleaseOutcome::Freed => (
            trf(
                "ui.close_task.freed",
                &[("kind", kind.to_string()), ("target", line.target.clone())],
            ),
            theme::SUCCESS_TEXT,
            AppIcon::CircleCheck,
        ),
        ReleaseOutcome::Kept => (
            trf(
                "ui.close_task.kept",
                &[
                    ("kind", kind.to_string()),
                    ("target", line.target.clone()),
                    (
                        "reason",
                        tr(&format!(
                            "ui.close_task.reason.{}",
                            line.reason.as_deref().unwrap_or("unmerged")
                        ))
                        .to_string(),
                    ),
                ],
            ),
            theme::ACCENT_TEXT_ON_SOFT,
            AppIcon::Kept,
        ),
        ReleaseOutcome::Failed => (
            trf(
                "ui.close_task.failed",
                &[
                    ("kind", kind.to_string()),
                    ("target", line.target.clone()),
                    ("error", line.error.clone().unwrap_or_default()),
                ],
            ),
            theme::DANGER,
            AppIcon::CircleX,
        ),
    };
    div()
        .flex()
        .gap_2()
        .text_size(theme::text_secondary())
        .text_color(c(color))
        .child(div().flex_none().pt(px(2.)).child(icon(mark, ICON_SMALL)))
        .child(div().flex_1().min_w_0().child(text))
}

/// The dialog, over the screen.
pub fn render(shell: &Shell, window: &Window, cx: &mut Context<Shell>) -> AnyElement {
    let Some(dialog) = shell.close_task.as_ref() else {
        return div().into_any_element();
    };
    let title_key = if dialog.report {
        "ui.close_task.title_done"
    } else if let Some(approving) = &dialog.approve {
        approving.title()
    } else {
        "ui.close_task.title"
    };
    let close = dialog_close("close-task-x", !dialog.busy);
    let panel = modal_panel(560.).child(dialog_title(
        trf(title_key, &[("task", dialog.of.title.clone())]),
        match dialog.busy {
            true => close,
            false => close.on_click(cx.listener(|this, _, _, cx| dismiss(this, cx))),
        },
    ));
    let panel = match dialog.report {
        true => report(panel, &dialog.of.lines, cx),
        false => question(shell, dialog, panel, window, cx),
    };
    modal("close-task-scrim", panel)
}

fn dismiss(shell: &mut Shell, cx: &mut Context<Shell>) {
    shell.close_task = None;
    cx.notify();
}

fn report(panel: Div, lines: &[ReleasedLine], cx: &mut Context<Shell>) -> Div {
    let ok = button("close-task-ok", tr("ui.close_task.ok"), BtnKind::Primary)
        .on_click(cx.listener(|this, _, _, cx| dismiss(this, cx)));
    let list = div().flex().flex_col().gap_1();
    let list = match lines.is_empty() {
        true => list.child(muted(tr("ui.close_task.nothing"))),
        false => list.children(lines.iter().map(report_line)),
    };
    panel
        .child(muted(tr("ui.close_task.done")))
        .child(list)
        .child(div().flex().justify_end().child(ok))
}

fn waits(id: &'static str, words: impl IntoElement) -> Div {
    div()
        .flex()
        .items_center()
        .gap_2()
        .text_color(c(theme::TEXT_SUBTLE))
        .child(spinner(id))
        .child(words)
}

fn question(
    shell: &Shell,
    dialog: &CloseTaskDialog,
    panel: Div,
    window: &Window,
    cx: &mut Context<Shell>,
) -> Div {
    let approving = dialog.approve.as_ref();
    let look = approving.and_then(|approving| approving.look.as_ref());
    let known = shell.store.board_task(&dialog.of.task);
    let choices = look
        .zip(known)
        .and_then(|(look, known)| look.choices(known));
    let edits = look.map(CloseLook::edits).filter(|edits| !edits.is_empty());
    let moved = approving.is_some_and(|approving| approving.moved && look.is_some());
    let reading = approving.is_some() && look.is_none() && dialog.error.is_none();

    let mut panel = panel
        .children(approving.map(|approving| div().child(approving.explained())))
        .children(
            thread::runs_in(shell, &dialog.of.task, cx)
                .then(|| div().child(tr("ui.terminal.with_task"))),
        )
        .children(moved.then(|| {
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .child(tr("ui.close_task.moved"))
        }))
        .children(reading.then(|| waits("close-task-reading", tr("ui.close_task.reading"))))
        .children(thread::unsent_remarks(shell, &dialog.of.task).map(|text| div().child(text)))
        .children(edits.map(|edits| {
            hand_edits::frame()
                .child(hand_edits::title(edits))
                .child(hand_edits::list(edits, window))
                .child(muted(tr("ui.close_task.edits")))
        }));
    if let Some(open) = &choices {
        let rows = open.choices.iter().map(|line| row(line, dialog.busy, cx));
        let title = div()
            .font_weight(FontWeight::SEMIBOLD)
            .child(open.title.clone());
        panel = panel
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(title)
                    .child(muted(tr("ui.close_task.choose")))
                    .children(open.note.clone().map(muted)),
            )
            .child(div().flex().flex_col().gap_2().children(rows));
    }
    if let Some(error) = &dialog.error {
        panel = panel.child(
            div()
                .px_3()
                .py_2()
                .rounded(theme::radius_tiny())
                .bg(c(theme::DANGER_BG))
                .text_color(c(theme::DANGER))
                .child(error.clone()),
        );
    }
    if dialog.busy {
        panel = panel.child(waits("close-task-busy", tr("ui.close_task.busy")));
    }

    let cancel = button(
        "close-task-cancel",
        tr("ui.close_task.cancel"),
        BtnKind::Secondary,
    );
    let cancel = match dialog.busy {
        true => disabled(cancel),
        false => cancel.on_click(cx.listener(|this, _, _, cx| dismiss(this, cx))),
    };
    let see = (edits.is_some() || choices.is_some()).then(|| {
        let see = button(
            "close-task-see",
            tr("ui.close_task.see"),
            BtnKind::Secondary,
        );
        match dialog.busy {
            true => disabled(see),
            false => see.on_click(cx.listener(|this, _, window, cx| see_review(this, window, cx))),
        }
    });
    // With points open, each choice is a button of its own.
    let confirm = choices.is_none().then(|| {
        let (sign, label) = match approving {
            Some(_) if look.is_none() && !reading => (AppIcon::Refresh, tr("ui.pr.retry")),
            Some(approving) => (AppIcon::Check, approving.confirm()),
            None => (AppIcon::Archive, tr("ui.close_task.confirm")),
        };
        let confirm = button_with_icon("close-task-go", sign, label, BtnKind::Primary);
        match dialog.busy || reading {
            true => disabled(confirm),
            false => confirm.on_click(cx.listener(|this, _, window, cx| go(this, window, cx))),
        }
    });
    panel.child(
        div()
            .flex()
            .flex_wrap()
            .justify_end()
            .gap_2()
            .child(cancel)
            .children(see)
            .children(confirm),
    )
}

/// One choice for the points still open: it approves and closes, or sends the work back.
fn row(line: &OpenLine, off: bool, cx: &mut Context<Shell>) -> Stateful<Div> {
    let made = review::open_line(line);
    if off {
        return disabled(made);
    }
    let (choice, words) = (line.choice, SharedString::from(line.label.clone()));
    made.cursor_pointer()
        .hover(|s| s.bg(c(theme::SURFACE_SOFT)))
        .on_click(cx.listener(move |this, _, window, cx| {
            approve(this, Some(choice), words.clone(), window, cx);
        }))
}

#[cfg(test)]
mod tests {
    use super::{ExecutionStatus, can_close};

    #[test]
    fn only_finished_tasks_close() {
        assert!(!can_close(None));
        assert!(!can_close(Some(ExecutionStatus::Running)));
        assert!(!can_close(Some(ExecutionStatus::WaitingReview)));
        for status in [
            ExecutionStatus::Succeeded,
            ExecutionStatus::Failed,
            ExecutionStatus::Cancelled,
            ExecutionStatus::Interrupted,
        ] {
            assert!(can_close(Some(status)));
        }
    }
}
