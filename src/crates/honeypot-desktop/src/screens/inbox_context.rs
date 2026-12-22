//! The evidence and the task behind a decision: beside it when the window has room, under it
//! otherwise. What backs the decision (the changed file, the diff, the failed output), then the
//! task's steps with the current one marked, the files changed so far, the latest log lines,
//! and the ways to open the task, its log and its changes.
//!
//! Read-only: everything comes from the client cache, which never blocks the UI thread.

use gpui_kit::*;
use honeypot_core::{StepState, TaskId};

use crate::app::{Route, Shell};
use crate::client::*;
use crate::components::*;
use crate::i18n::{tr, trf, trn};
use crate::screens::cockpit::Tab;
use crate::screens::pickers;
use crate::theme::{self, c};
use crate::viewmodel::{self, StepVisual};

/// How many log lines the panel shows (the latest ones).
const LOG_LINES: usize = 8;
/// How many changed files the panel lists before "N more files".
const FILES_SHOWN: usize = 8;

/// How many diff lines the evidence of a decision shows.
const EVIDENCE_DIFF_LINES: usize = 60;
/// How many log lines the evidence of a failed step shows (the test output, the error).
const EVIDENCE_LOG_LINES: usize = 24;

/// The evidence of a decision's task: beside the decision (`beside`, a scrolled column with a
/// border on its left) when the window has room, else a plain block under it.
pub fn panel(
    shell: &mut Shell,
    decision: &Decision,
    beside: bool,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let task = decision.task.clone();
    let result = shell.store.client.execution(&task);
    let execution = shell.store.keep(result);
    let mut content = div()
        .flex()
        .flex_col()
        .gap_5()
        .max_w(px(1200.))
        .child(heading(
            decision,
            execution.as_ref().and_then(|e| e.as_ref()),
            cx,
        ));
    match execution {
        None => content = content.child(muted(tr("ui.inbox.context.loading"))),
        Some(None) => content = content.child(muted(tr("ui.inbox.context.no_execution"))),
        Some(Some(exec)) => {
            let log = shell.store.client.log(&exec.id);
            let log = shell.store.keep(log);
            let diff = shell.store.client.diff(&exec.id);
            let diff = shell.store.keep(diff);
            let review = has_pending_review(shell, &task);
            content = content
                .children(evidence(decision, diff.as_ref(), log.as_deref()))
                .child(steps(&exec))
                .child(files(&task, diff.as_ref(), review, cx))
                .child(log_tail(&task, log.as_deref(), cx));
        }
    }
    if beside {
        div()
            .id("inbox-context")
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_y_scroll()
            .border_l_1()
            .border_color(c(theme::BORDER))
            .px_6()
            .py_6()
            .child(content)
            .into_any_element()
    } else {
        div()
            .pt_5()
            .border_t_1()
            .border_color(c(theme::BORDER))
            .child(content)
            .into_any_element()
    }
}

/// What backs the decision, from data the service sent: the change of the file a permission
/// is about, the diff under review, the output of a failed step.
fn evidence(decision: &Decision, diff: Option<&DiffData>, log: Option<&[LogEntry]>) -> Option<Div> {
    match &decision.body {
        DecisionBody::Permission { tool, input, .. } => {
            let facts = viewmodel::permission_facts(tool, input, None);
            let path = facts
                .target
                .filter(|_| facts.categories == [viewmodel::PermissionCategory::EditFiles])?;
            let file = viewmodel::diff_file_for(diff?, &path)?;
            Some(
                block(
                    tr("ui.inbox.evidence.file_so_far"),
                    Some(file.path.clone().into()),
                    None,
                )
                .child(diff_lines(file.lines.iter())),
            )
        }
        DecisionBody::DiffReview { .. } => {
            let diff = diff.filter(|d| !d.files.is_empty())?;
            let lines = viewmodel::flatten_diff(diff);
            Some(block(tr("ui.inbox.evidence.diff"), None, None).child(diff_lines(lines.iter())))
        }
        DecisionBody::StepFailure { .. } => {
            let log = log.filter(|l| !l.is_empty())?;
            Some(
                block(tr("ui.inbox.evidence.output"), None, None).child(log_lines(
                    &log[log.len().saturating_sub(EVIDENCE_LOG_LINES)..],
                )),
            )
        }
        _ => None,
    }
}

/// The first diff lines, in the cockpit's diff style.
fn diff_lines<'a>(lines: impl Iterator<Item = &'a DiffLine>) -> Div {
    let mut list = div()
        .flex()
        .flex_col()
        .rounded(theme::radius())
        .border_1()
        .border_color(c(theme::BORDER))
        .bg(c(theme::SURFACE))
        .overflow_hidden();
    for line in lines.take(EVIDENCE_DIFF_LINES) {
        list = list.child(crate::screens::cockpit::diff_row_element(line));
    }
    list
}

/// A diff review of this task waits in the inbox: "See the changes" opens the review screen.
fn has_pending_review(shell: &Shell, task: &TaskId) -> bool {
    shell
        .store
        .inbox
        .iter()
        .any(|d| &d.task == task && matches!(d.body, DecisionBody::DiffReview { .. }))
}

/// The task title, its orchestration and branch, and "open the task" on the right.
fn heading(decision: &Decision, exec: Option<&ExecutionView>, cx: &mut Context<Shell>) -> Div {
    let title = if decision.task_title.is_empty() {
        decision.task.to_string()
    } else {
        decision.task_title.clone()
    };
    let mut meta = div()
        .flex()
        .items_center()
        .gap_2()
        .min_w_0()
        .text_size(px(theme::TEXT_META))
        .text_color(c(theme::TEXT_SUBTLE))
        .font_family(theme::MONO);
    if let Some(exec) = exec {
        meta = meta.child(
            div()
                .flex_none()
                .child(pickers::launcher_name(&exec.orchestration).to_owned()),
        );
        if let Some(branch) = &exec.branch {
            meta = meta
                .child(icon_colored(
                    AppIcon::Branch,
                    ICON_SMALL,
                    theme::TEXT_SUBTLE,
                ))
                .child(div().min_w_0().truncate().child(branch.clone()));
        }
    }
    let open_task = decision.task.clone();
    div()
        .flex()
        .items_start()
        .gap_3()
        .child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .text_size(px(16.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(title),
                )
                .child(meta),
        )
        .child(
            button_with_icon(
                "inbox-context-open-task",
                AppIcon::OpenTask,
                tr("ui.inbox.link.task"),
                BtnKind::Secondary,
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                this.open_task(&open_task, window, cx);
            })),
        )
}

/// A titled block of the panel: a heading line (label, optional count, optional action on the
/// right) then its body.
fn block(label: SharedString, aside: Option<SharedString>, action: Option<Stateful<Div>>) -> Div {
    div().flex().flex_col().gap_2().child(
        div()
            .flex()
            .items_center()
            .gap_2()
            .min_h(px(28.))
            .child(section_label(label))
            .children(aside.map(muted))
            .child(div().flex_1())
            .children(action),
    )
}

/// The steps of the execution, one row each, the current one on a band.
fn steps(exec: &ExecutionView) -> Div {
    let total = exec.steps.len();
    let aside = (total > 0).then(|| {
        trf(
            "ui.inbox.context.step_of",
            &[
                ("n", (exec.current_step + 1).min(total).to_string()),
                ("total", total.to_string()),
            ],
        )
    });
    let mut list = div().flex().flex_col().gap_0p5();
    for (ix, step) in exec.steps.iter().enumerate() {
        list = list.child(step_row(step, ix, ix == exec.current_step));
    }
    block(tr("ui.inbox.context.steps"), aside, None).child(list)
}

fn step_row(step: &StepView, ix: usize, current: bool) -> Div {
    let visual = viewmodel::step_visual(step);
    let yours = step.state == StepState::WaitingHuman;
    let upcoming = matches!(visual, StepVisual::Todo) || (visual == StepVisual::Human && !yours);
    let mut row = div()
        .flex()
        .items_center()
        .gap_3()
        .px_2()
        .py_1()
        .rounded(theme::radius_small())
        .border_1()
        .border_color(gpui_kit::transparent_black())
        .child(marker(step, visual, yours, ix + 1))
        .child(
            div()
                .flex_none()
                .font_family(theme::MONO)
                .text_size(px(theme::TEXT_SECONDARY))
                .text_color(c(if upcoming {
                    theme::TEXT_SUBTLE
                } else {
                    theme::TEXT
                }))
                .font_weight(if current {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::NORMAL
                })
                .child(step.id.to_string()),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(theme::TEXT_META))
                .text_color(c(theme::TEXT_SUBTLE))
                .child(step.detail.clone()),
        );
    if current {
        // The current step: accent band when it waits for the user, blue when it runs.
        let state = div()
            .flex_none()
            .text_size(px(theme::TEXT_META))
            .font_weight(FontWeight::SEMIBOLD)
            .child(tr(step_state_key(step.state)));
        row = match (yours, visual) {
            (true, _) => row
                .bg(theme::accent_soft())
                .child(state.text_color(c(theme::ACCENT_TEXT_ON_SOFT))),
            (false, StepVisual::Running) => row
                .bg(c(theme::RUNNING_BG))
                .border_color(c(theme::RUNNING))
                .child(state.text_color(c(theme::RUNNING_TEXT))),
            (false, StepVisual::Failed) => row
                .bg(c(theme::DANGER_BG))
                .child(state.text_color(c(theme::DANGER))),
            _ => row
                .bg(c(theme::SURFACE))
                .border_color(c(theme::BORDER))
                .child(state.text_color(c(theme::TEXT_SUBTLE))),
        };
    }
    row
}

fn step_state_key(state: StepState) -> &'static str {
    match state {
        StepState::Queued => "ui.log.step_state.queued",
        StepState::Running => "ui.log.step_state.running",
        StepState::WaitingHuman => "ui.log.step_state.waiting_human",
        StepState::Succeeded => "ui.log.step_state.succeeded",
        StepState::Failed => "ui.log.step_state.failed",
        StepState::Skipped => "ui.log.step_state.skipped",
    }
}

/// The 20px round marker of a step, as in the cockpit timeline.
fn marker(step: &StepView, visual: StepVisual, yours: bool, number: usize) -> Div {
    let base = div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(20.))
        .rounded_full()
        .text_size(px(11.))
        .font_weight(FontWeight::SEMIBOLD);
    let human = step.kind == StepKind::HumanGate;
    match visual {
        StepVisual::Done => {
            base.bg(c(theme::SUCCESS_BG))
                .child(icon_colored(AppIcon::Check, 12., theme::SUCCESS))
        }
        StepVisual::Failed => {
            base.bg(c(theme::DANGER_BG))
                .child(icon_colored(AppIcon::Close, 12., theme::DANGER))
        }
        StepVisual::Running => base
            .bg(c(theme::RUNNING))
            .text_color(c(theme::SURFACE))
            .child(number.to_string()),
        StepVisual::Human if yours => {
            base.bg(c(theme::ACCENT))
                .child(icon_colored(AppIcon::HumanGate, 12., theme::TEXT))
        }
        _ if human => base
            .border_1()
            .border_color(c(theme::BORDER_STRONG))
            .child(icon_colored(AppIcon::HumanGate, 11., theme::TEXT_SUBTLE)),
        _ => base
            .border_1()
            .border_color(c(theme::BORDER_STRONG))
            .text_color(c(theme::TEXT_SUBTLE))
            .child(number.to_string()),
    }
}

/// Opens the changes: the review screen when a review waits, else the task's diff tab.
fn open_changes(
    shell: &mut Shell,
    task: &TaskId,
    review: bool,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    if review {
        shell.go(Route::Review(task.clone()), window, cx);
    } else {
        shell.open_details(task, Tab::Diff, window, cx);
    }
}

/// The files changed so far, with their +/− counts; a click opens the changes.
fn files(task: &TaskId, diff: Option<&DiffData>, review: bool, cx: &mut Context<Shell>) -> Div {
    let label = if review {
        tr("ui.inbox.context.open_review")
    } else {
        tr("ui.inbox.context.open_diff")
    };
    let open = task.clone();
    let action = button_with_icon(
        "inbox-context-diff",
        AppIcon::Diff,
        label,
        BtnKind::Secondary,
    )
    .on_click(
        cx.listener(move |this, _, window, cx| open_changes(this, &open, review, window, cx)),
    );
    let Some(diff) = diff else {
        return block(tr("ui.inbox.context.files_title"), None, None)
            .child(muted(tr("ui.inbox.context.loading")));
    };
    if diff.files.is_empty() {
        return block(tr("ui.inbox.context.files_title"), None, None)
            .child(muted(tr("ui.inbox.context.no_files")));
    }
    let totals = viewmodel::diff_totals(diff);
    let aside = trf(
        "ui.diff.stats",
        &[
            ("files", totals.files.to_string()),
            ("added", totals.added.to_string()),
            ("removed", totals.removed.to_string()),
        ],
    );
    let mut list = div()
        .flex()
        .flex_col()
        .rounded(theme::radius())
        .border_1()
        .border_color(c(theme::BORDER))
        .bg(c(theme::SURFACE))
        .overflow_hidden();
    for (ix, file) in diff.files.iter().take(FILES_SHOWN).enumerate() {
        let open = task.clone();
        let row = div()
            .id(("inbox-context-file", ix))
            .border_t(px(if ix > 0 { 1. } else { 0. }))
            .flex()
            .items_center()
            .gap_2()
            .px_3()
            .py_1p5()
            .cursor_pointer()
            .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
            .border_color(c(theme::BORDER))
            .text_size(px(theme::TEXT_SECONDARY))
            .child(icon_colored(
                AppIcon::FileWrite,
                ICON_SMALL,
                theme::TEXT_SUBTLE,
            ))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_family(theme::MONO)
                    .text_size(px(theme::TEXT_META))
                    .child(file.path.clone()),
            )
            .child(
                div()
                    .flex_none()
                    .font_family(theme::MONO)
                    .text_size(px(theme::TEXT_META))
                    .text_color(c(theme::SUCCESS))
                    .child(format!("+{}", file.added)),
            )
            .child(
                div()
                    .flex_none()
                    .w(px(40.))
                    .font_family(theme::MONO)
                    .text_size(px(theme::TEXT_META))
                    .text_color(c(theme::DANGER))
                    .child(format!("−{}", file.removed)),
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                open_changes(this, &open, review, window, cx)
            }));
        list = list.child(with_tooltip(focusable(row), file.path.clone().into()));
    }
    let hidden = diff.files.len().saturating_sub(FILES_SHOWN);
    if hidden > 0 {
        list = list.child(
            div()
                .px_3()
                .py_1p5()
                .border_t_1()
                .border_color(c(theme::BORDER))
                .child(muted(trn("ui.inbox.context.more_files", hidden))),
        );
    }
    block(
        tr("ui.inbox.context.files_title"),
        Some(aside),
        Some(action),
    )
    .child(list)
}

/// The latest lines of the execution log, then "open the full log".
fn log_tail(task: &TaskId, log: Option<&[LogEntry]>, cx: &mut Context<Shell>) -> Div {
    let open = task.clone();
    let action = button_with_icon(
        "inbox-context-log",
        AppIcon::Log,
        tr("ui.inbox.context.open_log"),
        BtnKind::Ghost,
    )
    .on_click(cx.listener(move |this, _, window, cx| {
        this.open_details(&open, Tab::Log, window, cx);
    }));
    let head = block(tr("ui.inbox.context.log"), None, Some(action));
    let Some(log) = log else {
        return head.child(muted(tr("ui.inbox.context.loading")));
    };
    if log.is_empty() {
        return head.child(muted(tr("ui.inbox.context.no_log")));
    }
    head.child(log_lines(&log[log.len().saturating_sub(LOG_LINES)..]))
}

/// Log lines in a bordered mono block: time, kind, text.
fn log_lines(entries: &[LogEntry]) -> Div {
    let mut lines = div()
        .flex()
        .flex_col()
        .gap_0p5()
        .px_3()
        .py_2()
        .rounded(theme::radius())
        .border_1()
        .border_color(c(theme::BORDER))
        .bg(c(theme::SURFACE))
        .font_family(theme::MONO)
        .text_size(px(theme::TEXT_LOG));
    for entry in entries {
        lines = lines.child(
            div()
                .flex()
                .gap_3()
                .min_w_0()
                .child(
                    div()
                        .flex_none()
                        .text_color(c(theme::PLACEHOLDER))
                        .child(entry.time.clone()),
                )
                .child(
                    div()
                        .flex_none()
                        .w(px(84.))
                        .truncate()
                        .text_color(c(viewmodel::log_kind_color(entry.kind)))
                        .child(tr(viewmodel::log_kind_key(entry.kind))),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(entry.text.clone()),
                ),
        );
    }
    lines
}
