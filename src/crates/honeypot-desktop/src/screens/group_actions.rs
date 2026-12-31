//! The menu "…" of a group of finished or closed tasks: "Close all", "Delete all". One question
//! for the whole group, which says what would be lost; then the tasks go one after the other, and
//! the dialog says what was kept or refused.

pub mod cleanup;

use std::sync::Arc;

use gpui_kit::*;
use honeypot_core::{MachineId, TaskId};

use crate::app::Shell;
use crate::screens::context_menu::{by_right_click, placed};
use crate::screens::pickers::{Menu, menu_box, toggle};
use crate::screens::{close_task, delete_task, description, link_picker, task_filter, thread};
use honeypot_client::board::DeletionPreview;
use honeypot_client::{ClientError, ClientResult, ReleaseOutcome};
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf, trn};
use honeypot_ui::theme::{self, c};
use honeypot_view::board::{Group, Row};
use honeypot_view::group_actions::{Batch, BatchTask, GroupAction, Outcome, group_actions};

/// The button "…" of a group with its menu; `None` when the group offers nothing. `rows`: the tasks
/// that stand under its title, and no other one goes.
pub fn more(shell: &Shell, group: Group, rows: &[Row], cx: &mut Context<Shell>) -> Option<Div> {
    let actions = group_actions(group);
    if actions.is_empty() {
        return None;
    }
    let is_open = shell.open_menu == Some(Menu::Group(group));
    let title = tr(group.title_key()).to_string();
    let more = icon_button(
        SharedString::from(format!("group-more-{group:?}")),
        AppIcon::More,
        trf("ui.group_actions.more", &[("group", title)]),
        IconBtnKind::Ghost,
    )
    .on_click(cx.listener(move |this, _, _, cx| {
        // The line under it folds the group.
        cx.stop_propagation();
        toggle(this, Menu::Group(group), cx);
    }));
    let menu = is_open.then(|| {
        let tasks: Vec<TaskId> = rows.iter().map(|row| row.task.id.clone()).collect();
        let items = actions
            .iter()
            .map(|action| item(group, *action, tasks.clone(), cx));
        let list = menu_box("group-menu").w(px(220.)).children(items);
        placed(shell, Menu::Group(group), list, None)
    });
    Some(div().relative().flex_none().child(more).children(menu))
}

/// A right click on the title of the group opens the same menu.
pub fn on_title(title: Stateful<Div>, group: Group, cx: &mut Context<Shell>) -> Stateful<Div> {
    match group_actions(group) {
        [] => title,
        _ => by_right_click(title, Menu::Group(group), cx),
    }
}

fn item(
    group: Group,
    action: GroupAction,
    tasks: Vec<TaskId>,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    let (id, sign, label) = match action {
        GroupAction::Close => ("close", AppIcon::Archive, "ui.group_actions.close"),
        GroupAction::Delete => ("delete", AppIcon::Trash, "ui.group_actions.delete"),
    };
    let row = link_picker::tree_row(format!("group-menu-{id}"), 0, sign, tr(label), "", true)
        .min_h(px(38.))
        .text_size(theme::text_body())
        .on_click(cx.listener(move |this, _, window, cx| {
            cx.stop_propagation();
            this.open_menu = None;
            ask(this, &[group], action, &tasks, window, cx);
            cx.notify();
        }));
    match action {
        GroupAction::Close => row,
        GroupAction::Delete => row.text_color(c(theme::DANGER)),
    }
}

/// Asks about these tasks, as they are now: one that left the group meanwhile stays out of it.
fn ask(
    shell: &mut Shell,
    groups: &[Group],
    action: GroupAction,
    tasks: &[TaskId],
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    if let Some(batch) = shell.group_batch.as_mut() {
        batch.minimized = false;
        return;
    }
    let board = task_filter::board_of(shell, None);
    let mut rows: Vec<Row> = Vec::new();
    for group in groups {
        rows.extend_from_slice(board.rows(*group));
    }
    rows.retain(|row| tasks.contains(&row.task.id));
    shell.cleanup = None;
    shell.group_batch = Batch::new(action, &rows);
    if action == GroupAction::Delete {
        look(shell, window, cx);
    }
}

/// Asks the service what each deletion would lose.
fn look(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(batch) = &shell.group_batch else {
        return;
    };
    let mut lots: Vec<(Option<MachineId>, Vec<TaskId>)> = Vec::new();
    for task in &batch.tasks {
        let at = shell.machine_of(&task.id);
        match lots.iter_mut().find(|(machine, _)| *machine == at) {
            Some((_, ids)) => ids.push(task.id.clone()),
            None => lots.push((at, vec![task.id.clone()])),
        }
    }
    for (machine, ids) in lots {
        description::spawn_on(
            Arc::clone(&shell.store.side(machine.as_ref()).client),
            window,
            cx,
            move |client| {
                ids.into_iter()
                    .map(|id| {
                        let preview = client.deletion_preview(&id);
                        (id, preview)
                    })
                    .collect::<Vec<_>>()
            },
            looked,
        );
    }
}

fn looked(
    shell: &mut Shell,
    previews: Vec<(TaskId, ClientResult<DeletionPreview>)>,
    _: &mut Window,
    cx: &mut Context<Shell>,
) {
    // Closed meanwhile, or another question: its own tasks only.
    let Some(batch) = shell.group_batch.as_mut().filter(|b| !b.started) else {
        return;
    };
    for (id, preview) in previews {
        match preview {
            Ok(preview) => {
                if let Some(task) = batch.tasks.iter_mut().find(|task| task.id == id) {
                    task.preview = Some(preview);
                }
            }
            Err(error) => batch.set_outcome(&id, Outcome::Failed(error.to_string())),
        }
    }
    cx.notify();
}

fn start(shell: &mut Shell, safe_only: bool, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(mut batch) = shell.group_batch.take() else {
        return;
    };
    let ready = !batch.started && !batch.is_looking();
    batch.start(safe_only, |id| thread::runs_in(shell, id, cx));
    shell.group_batch = Some(batch);
    if !ready {
        return;
    }
    go_on(shell, window, cx);
    cx.notify();
}

/// Closes or deletes the next task, then the one after it.
fn go_on(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(mut batch) = shell.group_batch.take() else {
        return;
    };
    let action = batch.action;
    let task = batch.next_ready(|id| thread::runs_in(shell, id, cx));
    shell.group_batch = Some(batch);
    let Some(task) = task else {
        return over(shell, window, cx);
    };
    // Its folders can go only when no shell stands in them.
    let stopped = thread::stop_all(shell, &task.id, cx);
    let id = task.id.clone();
    description::spawn_on(
        Arc::clone(&shell.store.at(&id).client),
        window,
        cx,
        move |client| {
            stopped();
            match action {
                GroupAction::Close => match client.close_task(&task.project, &task.id) {
                    Ok(report) => Outcome::Done(report),
                    Err(error) => Outcome::Failed(error.to_string()),
                },
                GroupAction::Delete => {
                    let token = task.preview.map(|p| p.token).unwrap_or_default();
                    match client.delete_task(&task.id, &token) {
                        Ok(report) => match report.leftover {
                            Some(folder) => Outcome::Leftover(folder),
                            None => Outcome::Done(Vec::new()),
                        },
                        Err(ClientError::Api { code, .. }) if code == "deletion_unconfirmed" => {
                            Outcome::Changed
                        }
                        Err(error) => Outcome::Failed(error.to_string()),
                    }
                }
            }
        },
        move |shell, outcome, window, cx| {
            let gone = matches!(outcome, Outcome::Done(_) | Outcome::Leftover(_));
            if action == GroupAction::Delete && gone {
                shell.prepare.forget(&id);
                shell.store.forget_task(&id);
            }
            if let Some(batch) = shell.group_batch.as_mut() {
                batch.set_outcome(&id, outcome);
            }
            go_on(shell, window, cx);
            cx.notify();
        },
    );
}

/// All are answered: the dialog stays only when it has something to say.
fn over(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    shell.store.refresh();
    let Some(batch) = &shell.group_batch else {
        return;
    };
    let deleted = batch.action == GroupAction::Delete;
    if !batch.minimized && batch.to_report().next().is_none() {
        shell.group_batch = None;
    }
    let open = shell.cockpit.selected.clone();
    if let Some(open) = open.filter(|id| deleted && shell.store.board_task(id).is_none()) {
        delete_task::leave(shell, &open, None, window, cx);
    }
}

/// Keep the running batch alive independently of its panel.
pub fn close(shell: &mut Shell) -> bool {
    let Some(batch) = shell.group_batch.as_mut().filter(|b| !b.minimized) else {
        return false;
    };
    if batch.is_busy() || batch.is_looking() {
        batch.minimized = true;
    } else {
        shell.group_batch = None;
    }
    true
}

fn progress(batch: &Batch) -> SharedString {
    trf(
        "ui.group_actions.progress",
        &[
            ("n", batch.position().to_string()),
            ("total", batch.selected.to_string()),
        ],
    )
}

pub fn status(shell: &Shell, cx: &mut Context<Shell>) -> Option<Stateful<Div>> {
    let batch = shell.group_batch.as_ref().filter(|b| b.minimized)?;
    let label = if batch.is_busy() {
        let action = tr(match batch.action {
            GroupAction::Delete => "ui.group_actions.deleting",
            GroupAction::Close => "ui.group_actions.closing",
        });
        SharedString::from(format!("{action} · {}", progress(batch)))
    } else if batch.is_looking() {
        tr("ui.group_actions.looking")
    } else if batch.started {
        tr("ui.group_actions.review")
    } else {
        tr("ui.group_actions.ready")
    };
    Some(focusable(
        div()
            .id("batch-status")
            .flex()
            .flex_none()
            .items_center()
            .gap_1()
            .px_2()
            .h(px(24.))
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(label.clone())
            .text_color(c(theme::ACCENT_TEXT_ON_SOFT))
            .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
            .children((batch.is_busy() || batch.is_looking()).then(|| spinner("batch-running")))
            .child(label)
            .on_click(cx.listener(|this, _, _, cx| {
                if let Some(batch) = &mut this.group_batch {
                    batch.minimized = false;
                }
                cx.notify();
            })),
    ))
}

pub(super) fn investigate(
    id: &TaskId,
    preview: Option<&DeletionPreview>,
    cx: &mut Context<Shell>,
) -> Div {
    let id = id.clone();
    let targets = preview
        .into_iter()
        .flat_map(|p| &p.at_risk)
        .map(|w| format!("{} · {}", w.repo, w.target))
        .collect::<Vec<_>>()
        .join("\n");
    let prompt = trf("ui.group_actions.prompt", &[("targets", targets)]).to_string();
    div().flex().child(
        button(
            SharedString::from(format!("investigate-{id}")),
            tr("ui.group_actions.investigate"),
            BtnKind::Secondary,
        )
        .on_click(cx.listener(move |this, _, window, cx| {
            if !delete_task::close(this)
                && let Some(batch) = &mut this.group_batch
            {
                batch.minimized = true;
                if !batch.started
                    && batch
                        .tasks
                        .iter()
                        .any(|t| t.id == id && t.outcome.is_none())
                {
                    batch.set_outcome(&id, Outcome::Kept);
                }
            }
            thread::investigate(this, &id, prompt.clone(), window, cx);
        })),
    )
}

fn small_title(text: String) -> Div {
    div().font_weight(FontWeight::MEDIUM).child(text)
}

/// The tasks that go. What each would lose stands under its title.
fn question(batch: &Batch, shell: &Shell, cx: &mut Context<Shell>) -> Div {
    let mut column = div().flex().flex_col().gap_3();
    column = column.child(tr(match batch.action {
        GroupAction::Close => "ui.group_actions.close_explain",
        GroupAction::Delete => "ui.group_actions.delete_explain",
    }));
    if batch.tasks.iter().any(BatchTask::loses_work) {
        column = column.child(
            div()
                .text_color(c(theme::DANGER))
                .font_weight(FontWeight::SEMIBOLD)
                .child(tr("ui.group_actions.lost")),
        );
    }
    // What loses work comes first: nobody scrolls down to look for it.
    let (lossy, plain): (Vec<_>, Vec<_>) = batch.tasks.iter().partition(|t| t.loses_work());
    let lines = lossy.into_iter().chain(plain).map(|task| {
        let line = div()
            .flex()
            .flex_col()
            .flex_none()
            .gap_1()
            .px_2()
            .py_1()
            .rounded(theme::radius_small())
            .child(small_title(task.title.clone()));
        let line = match &task.outcome {
            Some(Outcome::Failed(error)) => line.child(
                div()
                    .text_color(c(theme::DANGER))
                    .child(trf("ui.group_actions.skipped", &[("error", error.clone())])),
            ),
            Some(Outcome::Kept) => line.child(muted(tr("ui.group_actions.kept"))),
            _ => line,
        };
        let line = match task.preview.as_ref().filter(|_| task.loses_work()) {
            Some(preview) => line
                .bg(c(theme::DANGER_BG))
                .text_color(c(theme::DANGER))
                .children((!preview.running.is_empty()).then(|| tr("ui.delete_task.running")))
                .children(preview.at_risk.iter().map(delete_task::risk)),
            None => line,
        };
        line.children(
            (!batch.started && batch.action == GroupAction::Delete && !task.safe())
                .then(|| investigate(&task.id, task.preview.as_ref(), cx)),
        )
    });
    let list = list("group-batch-tasks").children(lines);
    let terminals = batch
        .tasks
        .iter()
        .any(|task| thread::runs_in(shell, &task.id, cx));
    let requests = batch
        .tasks
        .iter()
        .filter_map(|task| task.preview.as_ref())
        .any(|preview| !preview.pull_requests.is_empty());
    column
        .child(list)
        .children(terminals.then(|| tr("ui.group_actions.terminals")))
        .children(requests.then(|| muted(tr("ui.delete_task.pull_requests"))))
}

fn list(id: &'static str) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .flex_col()
        .gap_1()
        .max_h(px(320.))
        .overflow_y_scroll()
        .text_size(theme::text_secondary())
}

/// What was kept, or refused, task by task.
fn report(batch: &Batch, cx: &mut Context<Shell>) -> Stateful<Div> {
    let lines = batch.to_report().map(|(task, outcome)| {
        let line = div()
            .flex()
            .flex_col()
            .flex_none()
            .gap_1()
            .py_1()
            .child(small_title(task.title.clone()));
        let refused = |text: SharedString| div().text_color(c(theme::DANGER)).child(text);
        let line = match outcome {
            Outcome::Done(lines) => line.children(
                lines
                    .iter()
                    .filter(|line| line.outcome != ReleaseOutcome::Freed)
                    .map(close_task::report_line),
            ),
            Outcome::Leftover(folder) => line
                .child(tr("ui.delete_task.leftover"))
                .child(mono_block(folder.clone())),
            Outcome::Kept => line.child(muted(tr("ui.group_actions.kept"))).children(
                task.preview
                    .iter()
                    .flat_map(|p| &p.at_risk)
                    .map(delete_task::risk),
            ),
            Outcome::Changed => line.child(refused(tr("ui.group_actions.changed"))),
            Outcome::Failed(error) => line.child(refused(error.clone().into())),
        };
        line.children(
            (batch.action == GroupAction::Delete
                && matches!(
                    outcome,
                    Outcome::Changed | Outcome::Failed(_) | Outcome::Kept
                ))
            .then(|| investigate(&task.id, task.preview.as_ref(), cx)),
        )
    });
    list("group-batch-report").children(lines)
}

fn waiting(text: SharedString) -> Div {
    div()
        .flex()
        .items_center()
        .gap_2()
        .child(spinner("group-batch-wait"))
        .child(muted(text))
}

/// The dialog, over the screen.
pub fn render(shell: &Shell, cx: &mut Context<Shell>) -> Option<AnyElement> {
    let batch = shell.group_batch.as_ref().filter(|b| !b.minimized)?;
    let (busy, over) = (batch.is_busy(), batch.started && batch.is_over());
    let (ask_key, done_key) = match batch.action {
        GroupAction::Close => ("ui.group_actions.close_title", "ui.group_actions.closed"),
        GroupAction::Delete => ("ui.group_actions.delete_title", "ui.group_actions.deleted"),
    };
    let title = if over {
        trn(done_key, batch.gone())
    } else {
        trn(ask_key, batch.tasks.len())
    };
    let hide = |this: &mut Shell, _: &ClickEvent, _: &mut Window, cx: &mut Context<Shell>| {
        close(this);
        cx.notify();
    };
    let x = dialog_close("group-batch-x", true).on_click(cx.listener(hide));
    let mut panel = modal_panel(640.).child(dialog_title(title, x));
    panel = if over {
        panel.children(
            batch
                .to_report()
                .next()
                .is_some()
                .then(|| report(batch, cx)),
        )
    } else if batch.is_looking() {
        panel.child(waiting(tr("ui.group_actions.looking")))
    } else {
        panel.child(question(batch, shell, cx))
    };
    if busy {
        panel = panel.child(waiting(progress(batch)));
    }
    let cancel = button(
        "group-batch-cancel",
        tr(if busy || batch.is_looking() {
            "ui.group_actions.hide"
        } else if over {
            "ui.common.close"
        } else {
            "ui.common.cancel"
        }),
        BtnKind::Secondary,
    );
    let mut buttons = div()
        .flex()
        .justify_end()
        .gap_2()
        .child(cancel.on_click(cx.listener(hide)));
    if !over && !busy {
        let (sign, label) = match batch.action {
            GroupAction::Close => (AppIcon::Archive, "ui.group_actions.close"),
            GroupAction::Delete => (AppIcon::Trash, "ui.group_actions.delete"),
        };
        let go = button_with_icon("group-batch-go", sign, tr(label), BtnKind::Danger);
        let ready = !busy && !batch.is_looking() && !batch.is_over();
        if ready && batch.action == GroupAction::Delete {
            let count = batch
                .tasks
                .iter()
                .filter(|t| t.safe() && !thread::runs_in(shell, &t.id, cx))
                .count();
            if count > 0 && count < batch.tasks.len() {
                buttons = buttons.child(
                    button(
                        "batch-safe",
                        trf("ui.group_actions.safe", &[("n", count.to_string())]),
                        BtnKind::Secondary,
                    )
                    .on_click(cx.listener(|this, _, window, cx| start(this, true, window, cx))),
                );
            }
        }
        buttons = buttons.child(if ready {
            go.on_click(cx.listener(|this, _, window, cx| start(this, false, window, cx)))
        } else {
            disabled(go)
        });
    }
    Some(modal("group-batch", panel.child(buttons)))
}
