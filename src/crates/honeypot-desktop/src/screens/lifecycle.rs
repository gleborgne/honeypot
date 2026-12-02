//! The lifecycle of an execution in the cockpit (§8): the action bar, the confirmations of the
//! destructive actions, the "why" panel (failure, interruption, paused quota), the task's
//! description and history, and the startup notice of the interrupted executions.
//!
//! The decisions (which action, which reason) come from `viewmodel`; this module only draws them
//! and sends the calls.

use gpui_kit::*;
use honeypot_core::{ExecutionId, ExecutionStatus};

use crate::app::{Route, Shell};
use crate::client::*;
use crate::components::*;
use crate::i18n::{tr, trf, trn};
use crate::screens::launch::LaunchDialog;
use crate::store::Store;
use crate::theme::{self, c};
use crate::viewmodel::{self, PrimaryAction};

/// A destructive action waiting for its confirmation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Confirm {
    CancelStep,
    CancelExecution,
    /// Go back to the checkpoint `step`; `label` names it.
    Rewind {
        step: String,
        label: String,
    },
    /// The service refused the go back: the branch is shared. Force it?
    ForceRewind {
        step: String,
        label: String,
    },
}

#[derive(Debug, Default)]
pub struct LifecycleState {
    /// An older execution of the task being read (`None` = the latest).
    pub viewing: Option<ExecutionId>,
    pub confirm: Option<Confirm>,
    /// The action being sent (its button shows "Working…" and ignores clicks).
    pub busy: Option<&'static str>,
    /// The last refused action, shown in the action bar until the next one.
    pub error: Option<String>,
    pub info: Option<TaskInfo>,
    pub quotas: Vec<QuotaState>,
    /// The startup notice of the interrupted executions was dismissed.
    pub notice_dismissed: bool,
}

impl LifecycleState {
    /// A new task is selected: back to its latest execution, nothing pending.
    pub fn reset(&mut self) {
        self.viewing = None;
        self.confirm = None;
        self.busy = None;
        self.error = None;
        self.info = None;
    }

    /// Reads the task's description and history, and the quotas. Keeps the old values while the
    /// cache loads.
    pub fn reload(&mut self, task: &honeypot_core::TaskId, store: &mut Store) {
        let info = store.client.task_info(task);
        if let Some(info) = store.keep(info) {
            self.info = Some(info);
        }
        let quotas = store.client.quotas();
        if let Some(quotas) = store.keep(quotas) {
            self.quotas = quotas;
        }
    }
}

/// Sends a lifecycle call: the button `key` shows "Working…" meanwhile; a refusal stays in the
/// action bar (and, for a blocked go back, opens the force confirmation).
fn run(
    shell: &mut Shell,
    key: &'static str,
    window: &mut Window,
    cx: &mut Context<Shell>,
    job: impl FnOnce(&dyn ServiceClient) -> ClientResult<()> + Send + 'static,
    refused: impl FnOnce(&mut Shell, ClientError) + 'static,
) {
    if shell.cockpit.life.busy.is_some() {
        return;
    }
    shell.cockpit.life.busy = Some(key);
    shell.cockpit.life.error = None;
    cx.notify();
    shell.call(
        window,
        cx,
        move |client| Ok(job(client)),
        move |shell, result, _, cx| {
            shell.cockpit.life.busy = None;
            if let Err(error) = result {
                refused(shell, error);
            }
            cx.notify();
        },
    );
}

fn show_error(shell: &mut Shell, error: ClientError) {
    shell.cockpit.life.error = Some(error.to_string());
}

/// The main action of a view, icon and label; it shows "Working…" while its action runs.
fn action_button(
    shell: &Shell,
    id: &'static str,
    name: AppIcon,
    label: SharedString,
    kind: BtnKind,
) -> Stateful<Div> {
    let busy = shell.cockpit.life.busy;
    if busy == Some(id) {
        return button_with_icon(id, name, tr("ui.lifecycle.action.working"), kind)
            .opacity(0.6)
            .cursor_default();
    }
    let b = button_with_icon(id, name, label, kind);
    if busy.is_some() {
        b.opacity(0.4).cursor_default()
    } else {
        b
    }
}

/// A secondary action as an icon button with its label as tooltip; greyed out while an
/// action runs (its tooltip then says "Working…").
fn action_icon(
    shell: &Shell,
    id: &'static str,
    name: AppIcon,
    label: SharedString,
    kind: IconBtnKind,
) -> Stateful<Div> {
    match shell.cockpit.life.busy {
        Some(busy) if busy == id => {
            icon_button_disabled(id, name, tr("ui.lifecycle.action.working"))
        }
        Some(_) => icon_button_disabled(id, name, label),
        None => icon_button(id, name, label, kind),
    }
}

pub fn open_result(shell: &mut Shell, result: Result<(), String>) {
    if let Err(detail) = result {
        shell.cockpit.life.error =
            Some(trf("ui.lifecycle.open_failed", &[("detail", detail)]).to_string());
    }
}

// ---------------------------------------------------------------- action bar

/// The actions on the execution: the likely next one first, then pause, cancel, edit, open the
/// worktree, and "Close" last.
pub fn action_bar(
    shell: &Shell,
    card: &TaskCard,
    exec: &ExecutionView,
    cx: &mut Context<Shell>,
) -> Div {
    let status = exec.status;
    let mut bar = div().flex().flex_wrap().items_center().gap_2();
    let waiting = shell
        .store
        .inbox
        .iter()
        .filter(|d| d.execution == exec.id)
        .count();
    let task = card.id.clone();
    match viewmodel::primary_action(status, waiting) {
        Some(PrimaryAction::Resume) => {
            let id = exec.id.clone();
            bar = bar.child(
                action_button(
                    shell,
                    "resume",
                    AppIcon::Play,
                    tr("ui.lifecycle.action.resume"),
                    BtnKind::Primary,
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    let id = id.clone();
                    run(
                        this,
                        "resume",
                        window,
                        cx,
                        move |client| client.control(&id, ControlAction::Resume),
                        show_error,
                    );
                })),
            );
        }
        Some(PrimaryAction::Answer(n)) => {
            bar = bar.child(
                button_with_icon(
                    "answer",
                    AppIcon::Question,
                    trf("ui.lifecycle.action.answer", &[("n", n.to_string())]),
                    BtnKind::Primary,
                )
                .on_click(cx.listener(|this, _, window, cx| this.go(Route::Inbox, window, cx))),
            );
        }
        Some(PrimaryAction::OpenReview) => {
            let task = task.clone();
            bar = bar.child(
                button_with_icon(
                    "open-review",
                    AppIcon::Diff,
                    tr("ui.cockpit.open_review"),
                    BtnKind::Primary,
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.go(Route::Review(task.clone()), window, cx)
                })),
            );
        }
        Some(PrimaryAction::Relaunch) => {
            let task = task.clone();
            bar = bar.child(
                button_with_icon(
                    "relaunch",
                    AppIcon::Relaunch,
                    tr("ui.lifecycle.action.relaunch"),
                    BtnKind::Primary,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.launch = Some(LaunchDialog::for_task(&task, &this.store));
                    cx.notify();
                })),
            );
        }
        None => {}
    }
    // The other actions are icon buttons with tooltips, the destructive ones last but "Close".
    let mut tools = div().flex().items_center().gap_0p5();
    if matches!(
        status,
        ExecutionStatus::Running | ExecutionStatus::WaitingAnswer | ExecutionStatus::WaitingReview
    ) {
        let id = exec.id.clone();
        tools = tools.child(
            action_icon(
                shell,
                "pause",
                AppIcon::Pause,
                tr("ui.cockpit.pause"),
                IconBtnKind::Ghost,
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                let id = id.clone();
                run(
                    this,
                    "pause",
                    window,
                    cx,
                    move |client| client.control(&id, ControlAction::Pause),
                    show_error,
                );
            })),
        );
    }
    if viewmodel::can_edit_task(Some(status)) {
        let task = task.clone();
        tools = tools.child(
            icon_button(
                "edit-task",
                AppIcon::Edit,
                tr("ui.cockpit.edit"),
                IconBtnKind::Ghost,
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                crate::screens::new_task::open_edit(this, &task, window, cx)
            })),
        );
    }
    if let Some(dir) = exec.workdirs.first().cloned() {
        let terminal = dir.clone();
        tools = tools
            .child(
                icon_button(
                    "open-ide",
                    AppIcon::Ide,
                    tr("ui.lifecycle.action.open_ide"),
                    IconBtnKind::Ghost,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    open_result(this, crate::opener::open_in_ide(&dir));
                    cx.notify();
                })),
            )
            .child(
                icon_button(
                    "open-terminal",
                    AppIcon::Terminal,
                    tr("ui.lifecycle.action.open_terminal"),
                    IconBtnKind::Ghost,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    open_result(this, crate::opener::open_terminal(&terminal));
                    cx.notify();
                })),
            );
    }
    if viewmodel::can_cancel_step(status) {
        tools = tools.child(
            action_icon(
                shell,
                "cancel-step",
                AppIcon::CancelStep,
                tr("ui.cockpit.cancel_step"),
                IconBtnKind::Danger,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.cockpit.life.confirm = Some(Confirm::CancelStep);
                cx.notify();
            })),
        );
    }
    if viewmodel::can_cancel_execution(status) {
        tools = tools.child(
            action_icon(
                shell,
                "cancel-execution",
                AppIcon::Stop,
                tr("ui.lifecycle.action.cancel_execution"),
                IconBtnKind::Danger,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.cockpit.life.confirm = Some(Confirm::CancelExecution);
                cx.notify();
            })),
        );
    }
    tools = tools.children(super::close_task::close_button(card, status, cx));
    bar.child(tools)
}

/// The refusal of the last action, under the header.
pub fn error_line(shell: &Shell, cx: &mut Context<Shell>) -> Option<Div> {
    let error = shell.cockpit.life.error.clone()?;
    Some(
        div()
            .flex()
            .items_center()
            .gap_3()
            .px_5()
            .py(px(6.))
            .bg(c(theme::DANGER_BG))
            .text_color(c(theme::DANGER))
            .text_size(px(theme::TEXT_SECONDARY))
            .child(icon(AppIcon::CircleAlert, ICON))
            .child(div().flex_1().child(error))
            .child(
                icon_button(
                    "dismiss-error",
                    AppIcon::Close,
                    tr("ui.lifecycle.notice.dismiss"),
                    IconBtnKind::Ghost,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.cockpit.life.error = None;
                    cx.notify();
                })),
            ),
    )
}

/// One clear time ("started 5 min ago" while it runs, else "for 12 min" in its status),
/// then "9 files · +214 −37", after the header meta.
pub fn header_meta(exec: &ExecutionView) -> String {
    let mut parts = Vec::new();
    if exec.status == ExecutionStatus::Running {
        parts.push(
            trf(
                "ui.cockpit.started_ago",
                &[("age", viewmodel::format_age(exec.minutes))],
            )
            .to_string(),
        );
    } else if let Some(minutes) = exec.status_minutes {
        parts.push(
            trf(
                "ui.lifecycle.meta.since",
                &[("duration", viewmodel::format_duration(minutes))],
            )
            .to_string(),
        );
    }
    parts.push(viewmodel::change_text(&exec.diff_stats));
    parts.join(" · ")
}

// ---------------------------------------------------------------- older execution

/// Shown instead of the action bar while an older execution is read.
pub fn older_banner(cx: &mut Context<Shell>) -> Div {
    div()
        .flex()
        .items_center()
        .gap_3()
        .px_5()
        .py_2()
        .bg(c(theme::SURFACE_MUTED))
        .border_b_1()
        .border_color(c(theme::BORDER))
        .child(
            div()
                .flex_1()
                .text_size(px(theme::TEXT_SECONDARY))
                .child(tr("ui.lifecycle.history.older_notice")),
        )
        .child(
            button(
                "back-to-latest",
                tr("ui.lifecycle.history.back_to_latest"),
                BtnKind::Secondary,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.cockpit.life.viewing = None;
                this.cockpit.reload(&mut this.store);
                cx.notify();
            })),
        )
}

// ---------------------------------------------------------------- why panel

/// Why the execution failed, stopped or waits, and what to do about it.
pub fn reason_panel(shell: &Shell, exec: &ExecutionView, cx: &mut Context<Shell>) -> Option<Div> {
    let (title, help) = viewmodel::reason_keys(exec.status)?;
    let danger = matches!(exec.status, ExecutionStatus::Failed);
    let (bg, border, fg) = if danger {
        (
            c(theme::DANGER_BG),
            c(theme::DANGER_BORDER),
            c(theme::DANGER),
        )
    } else {
        (
            theme::accent_soft(),
            c(theme::ACCENT),
            c(theme::ACCENT_TEXT_ON_SOFT),
        )
    };
    let reason = exec
        .reason
        .clone()
        .unwrap_or_else(|| tr("ui.lifecycle.reason.none").to_string());
    let mut panel = div()
        .flex()
        .flex_col()
        .gap_1()
        .mx_5()
        .mt_3()
        .p_3()
        .rounded(theme::radius())
        .bg(bg)
        .border_1()
        .border_color(border)
        .child(
            div()
                .text_size(px(theme::TEXT_META))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(fg)
                .child(tr(title)),
        )
        .child(
            div()
                .text_size(px(theme::TEXT_SECONDARY))
                .font_family(theme::MONO)
                .child(reason),
        );
    if let Some(help) = help {
        panel = panel.child(
            div()
                .text_size(px(theme::TEXT_META))
                .text_color(c(theme::TEXT_STRONG_MUTED))
                .child(tr(help)),
        );
    }
    if exec.status == ExecutionStatus::PausedQuota {
        for quota in shell.cockpit.life.quotas.iter().filter(|q| q.paused) {
            let name = quota.quota.clone();
            panel = panel.child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .mt_1()
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(theme::TEXT_SECONDARY))
                            .font_weight(FontWeight::MEDIUM)
                            .child(trf(
                                "ui.lifecycle.quota.paused",
                                &[("quota", quota.quota.clone())],
                            )),
                    )
                    .child(
                        action_button(
                            shell,
                            "retry-quota",
                            AppIcon::Refresh,
                            tr("ui.lifecycle.action.retry_now"),
                            BtnKind::Secondary,
                        )
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                let name = name.clone();
                                run(
                                    this,
                                    "retry-quota",
                                    window,
                                    cx,
                                    move |client| client.retry_quota(&name),
                                    show_error,
                                );
                            },
                        )),
                    ),
            );
        }
    }
    Some(panel)
}

// ---------------------------------------------------------------- side panel

/// The task's description, success criteria and ticket.
pub fn task_section(shell: &Shell, cx: &mut Context<Shell>) -> Div {
    let mut section = div()
        .flex()
        .flex_col()
        .gap_2()
        .child(section_label(tr("ui.lifecycle.task.title")));
    let Some(info) = shell.cockpit.life.info.as_ref() else {
        return section;
    };
    section = section.child(if info.description.trim().is_empty() {
        muted(tr("ui.lifecycle.task.no_description"))
    } else {
        div()
            .text_size(px(theme::TEXT_SECONDARY))
            .child(info.description.clone())
    });
    if !info.criteria.is_empty() {
        section = section.child(
            div()
                .text_size(px(theme::TEXT_META))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(c(theme::TEXT_SUBTLE))
                .child(tr("ui.lifecycle.task.criteria")),
        );
        for criterion in &info.criteria {
            section = section.child(
                div()
                    .flex()
                    .gap_1p5()
                    .text_size(px(theme::TEXT_SECONDARY))
                    .child(bullet())
                    .child(div().flex_1().min_w_0().child(criterion.clone())),
            );
        }
    }
    if let Some(ticket) = info.ticket.clone() {
        let link = ticket.starts_with("http://") || ticket.starts_with("https://");
        let mut row = div()
            .id("open-ticket")
            .text_size(px(theme::TEXT_META))
            .font_weight(FontWeight::MEDIUM)
            .text_color(c(theme::LINK))
            .child(if link {
                tr("ui.lifecycle.task.ticket").to_string()
            } else {
                ticket.clone()
            });
        if link {
            row = row
                .cursor_pointer()
                .hover(|s| s.text_color(c(theme::LINK_HOVER)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    open_result(this, crate::opener::open_url(&ticket));
                    cx.notify();
                }));
        }
        section = section.child(row);
    }
    let waiting = shell
        .cockpit
        .selected
        .as_ref()
        .map(|task| shell.store.inbox.iter().filter(|d| &d.task == task).count())
        .unwrap_or(0);
    if waiting > 0 {
        section = section.child(
            div()
                .id("open-inbox")
                .text_size(px(theme::TEXT_META))
                .font_weight(FontWeight::MEDIUM)
                .text_color(c(theme::LINK))
                .cursor_pointer()
                .hover(|s| s.text_color(c(theme::LINK_HOVER)))
                .on_click(cx.listener(|this, _, window, cx| this.go(Route::Inbox, window, cx)))
                .child(trn("ui.lifecycle.action.open_inbox", waiting)),
        );
    }
    section
}

/// Every execution of the task, newest first; a click reads an older one.
pub fn history_section(shell: &Shell, current: &ExecutionId, cx: &mut Context<Shell>) -> Div {
    let mut section = div()
        .flex()
        .flex_col()
        .gap_1()
        .child(section_label(tr("ui.lifecycle.history.title")));
    let Some(info) = shell.cockpit.life.info.as_ref() else {
        return section;
    };
    let total = info.executions.len();
    for (ix, run) in info.executions.iter().enumerate() {
        let latest = ix == 0;
        let selected = &run.id == current;
        let status = match run.status {
            Some(status) => tr(viewmodel::status_label_key(status)).to_string(),
            None => tr("ui.lifecycle.history.unknown_status").to_string(),
        };
        let dot = run.status.map(|s| viewmodel::status_colors(s).2);
        let mut title = trf(
            "ui.lifecycle.history.run",
            &[("n", (total - ix).to_string())],
        )
        .to_string();
        if latest {
            title = format!("{title} · {}", tr("ui.lifecycle.history.latest"));
        }
        let id = run.id.clone();
        let mut row = div()
            .id(SharedString::from(format!("run-{}", run.id)))
            .flex()
            .gap_2()
            .px_2()
            .py(px(6.))
            .rounded(theme::radius_small())
            .cursor_pointer()
            .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.cockpit.life.viewing = (!latest).then(|| id.clone());
                this.cockpit.life.confirm = None;
                this.cockpit.reload(&mut this.store);
                cx.notify();
            }))
            .child(div().mt(px(5.)).child(status_dot(dot)))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .child(
                        div()
                            .text_size(px(theme::TEXT_SECONDARY))
                            .font_weight(FontWeight::MEDIUM)
                            .child(title),
                    )
                    .child(
                        div()
                            .text_size(px(theme::TEXT_META))
                            .text_color(c(theme::TEXT_SUBTLE))
                            .child(viewmodel::join_meta([
                                status,
                                run.orchestration.clone(),
                                viewmodel::format_age(run.minutes_ago),
                            ])),
                    ),
            );
        if selected {
            row = row
                .bg(c(theme::SURFACE))
                .border_1()
                .border_color(c(theme::BORDER));
        }
        section = section.child(row);
    }
    section
}

/// "Go back here" on a checkpoint: asks first.
pub fn ask_rewind(shell: &mut Shell, step: String, label: String, cx: &mut Context<Shell>) {
    shell.cockpit.life.confirm = Some(Confirm::Rewind { step, label });
    cx.notify();
}

// ---------------------------------------------------------------- task list notice

/// "Executions stopped when the service did", at the top of the work area.
pub fn interrupted_notice(shell: &Shell, cx: &mut Context<Shell>) -> Option<Div> {
    if shell.cockpit.life.notice_dismissed {
        return None;
    }
    let tasks = viewmodel::interrupted_tasks(&shell.store.tasks);
    if tasks.is_empty() {
        return None;
    }
    let names = tasks
        .iter()
        .map(|t| t.title.clone())
        .collect::<Vec<_>>()
        .join(", ");
    let text = trf("ui.lifecycle.notice.interrupted", &[("tasks", names)]);
    // A compact neutral strip over the work area: it informs, it is not the user's turn.
    Some(
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap_2()
            .pl_5()
            .pr_2()
            .py_1()
            .bg(c(theme::SURFACE_SOFT))
            .border_b_1()
            .border_color(c(theme::BORDER))
            .text_size(px(theme::TEXT_META))
            .text_color(c(theme::TEXT_STRONG_MUTED))
            .child(icon_colored(
                AppIcon::CircleAlert,
                ICON_SMALL,
                theme::TEXT_SUBTLE,
            ))
            .child(with_tooltip(
                div()
                    .id("interrupted-text")
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(text.clone()),
                text,
            ))
            .child(
                icon_button(
                    "dismiss-interrupted",
                    AppIcon::Close,
                    tr("ui.lifecycle.notice.dismiss"),
                    IconBtnKind::Ghost,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.cockpit.life.notice_dismissed = true;
                    cx.notify();
                })),
            ),
    )
}

// ---------------------------------------------------------------- confirmation

fn confirm_texts(confirm: &Confirm) -> (SharedString, SharedString, SharedString) {
    match confirm {
        Confirm::CancelStep => (
            tr("ui.lifecycle.confirm.cancel_step_title"),
            tr("ui.lifecycle.confirm.cancel_step_body"),
            tr("ui.lifecycle.confirm.cancel_step_go"),
        ),
        Confirm::CancelExecution => (
            tr("ui.lifecycle.confirm.cancel_execution_title"),
            tr("ui.lifecycle.confirm.cancel_execution_body"),
            tr("ui.lifecycle.confirm.cancel_execution_go"),
        ),
        Confirm::Rewind { label, .. } => (
            trf(
                "ui.lifecycle.confirm.rewind_title",
                &[("step", label.clone())],
            ),
            trf(
                "ui.lifecycle.confirm.rewind_body",
                &[("step", label.clone())],
            ),
            tr("ui.lifecycle.confirm.rewind_go"),
        ),
        Confirm::ForceRewind { .. } => (
            tr("ui.lifecycle.confirm.force_title"),
            tr("ui.lifecycle.confirm.force_body"),
            tr("ui.lifecycle.confirm.force_go"),
        ),
    }
}

fn confirmed(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let (Some(confirm), Some(exec)) = (
        shell.cockpit.life.confirm.take(),
        shell.cockpit.exec.as_ref().map(|e| e.id.clone()),
    ) else {
        return;
    };
    match confirm {
        Confirm::CancelStep => run(
            shell,
            "cancel-step",
            window,
            cx,
            move |client| client.control(&exec, ControlAction::CancelStep),
            show_error,
        ),
        Confirm::CancelExecution => run(
            shell,
            "cancel-execution",
            window,
            cx,
            move |client| client.cancel_execution(&exec),
            show_error,
        ),
        Confirm::Rewind { step, label } => {
            let wanted = step.clone();
            run(
                shell,
                "rewind",
                window,
                cx,
                move |client| client.rewind(&exec, &wanted, false),
                move |shell, error| match &error {
                    ClientError::Api { code, .. } if code == "rollback_blocked" => {
                        shell.cockpit.life.confirm = Some(Confirm::ForceRewind { step, label });
                    }
                    _ => show_error(shell, error),
                },
            )
        }
        Confirm::ForceRewind { step, .. } => run(
            shell,
            "rewind",
            window,
            cx,
            move |client| client.rewind(&exec, &step, true),
            show_error,
        ),
    }
}

/// The confirmation dialog over the cockpit, if one is asked.
pub fn confirm_overlay(shell: &Shell, cx: &mut Context<Shell>) -> Option<AnyElement> {
    let confirm = shell.cockpit.life.confirm.as_ref()?;
    let (title, body, go) = confirm_texts(confirm);
    let panel = card()
        .w(px(520.))
        .p_5()
        .gap_4()
        .rounded(theme::radius_section())
        .shadow_lg()
        .child(dialog_title(
            title,
            dialog_close("confirm-x", true).on_click(cx.listener(|this, _, _, cx| {
                this.cockpit.life.confirm = None;
                cx.notify();
            })),
        ))
        .child(div().child(body))
        .child(
            div()
                .flex()
                .justify_end()
                .gap_2()
                .child(
                    button(
                        "confirm-keep",
                        tr("ui.lifecycle.confirm.keep"),
                        BtnKind::Secondary,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.cockpit.life.confirm = None;
                        cx.notify();
                    })),
                )
                .child(
                    button("confirm-go", go, BtnKind::Danger)
                        .on_click(cx.listener(|this, _, window, cx| confirmed(this, window, cx))),
                ),
        );
    Some(
        div()
            .id("lifecycle-confirm-scrim")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(theme::scrim())
            .occlude()
            .child(panel)
            .into_any_element(),
    )
}

// ---------------------------------------------------------------- kanban

/// "Relaunch" on an ended card of the kanban.
pub fn kanban_relaunch(card: &TaskCard, cx: &mut Context<Shell>) -> Option<Stateful<Div>> {
    let status = card.status?;
    if viewmodel::primary_action(status, 0) != Some(PrimaryAction::Relaunch) {
        return None;
    }
    let task = card.id.clone();
    Some(
        icon_button(
            SharedString::from(format!("relaunch-{}", card.id)),
            AppIcon::Relaunch,
            tr("ui.lifecycle.action.relaunch"),
            IconBtnKind::Ghost,
        )
        .on_click(cx.listener(move |this, _, _, cx| {
            cx.stop_propagation();
            this.launch = Some(LaunchDialog::for_task(&task, &this.store));
            cx.notify();
        })),
    )
}
