//! The buttons that act on executions, the refusal line and the header's times.

use gpui_kit::*;
use honeypot_core::{ExecutionId, ExecutionStatus, MachineId, TaskId};

use super::{Confirm, open_result, run, show_error};
use crate::app::{Route, Shell};
use crate::screens::cockpit::ShownRun;
use crate::screens::launch::LaunchDialog;
use crate::screens::pull_request::copy_square;
use crate::screens::{close_task, delete_task, row_actions, thread};
use honeypot_client::*;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::theme::{self, c};
use honeypot_view::board;
use honeypot_view::pull_request;
use honeypot_view::tabs::Tab;
use honeypot_view::team::Leads;
use honeypot_view::thread::{report_offer, result_document};
use honeypot_view::viewmodel::{self, PrimaryAction};

/// Where the actions are shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BarLook {
    /// The technical page: with their labels, and the tools that open the worktree.
    Page,
    /// The head of the task: icons in squares. `leads`: what has the dark button of the page.
    Head { leads: Leads },
}

/// Side of the squares in the head of a task.
const SQUARE: f32 = 36.;

/// An action of the head of a task, as an icon.
pub fn square(id: &'static str, name: AppIcon, label: SharedString) -> Stateful<Div> {
    square_button(id, name, vec![label], SquareKind::Head).size(px(SQUARE))
}

/// The main action of a view, icon and label; it shows "Working…" while its action runs.
pub(super) fn action_button(
    shell: &Shell,
    id: &'static str,
    name: AppIcon,
    label: SharedString,
    kind: BtnKind,
) -> Stateful<Div> {
    let busy = shell.cockpit.life.busy;
    if busy == Some(id) {
        let working = button_with_icon(id, name, tr("ui.lifecycle.action.working"), kind);
        return disabled(working);
    }
    let b = button_with_icon(id, name, label, kind);
    if busy.is_some() { disabled(b) } else { b }
}

/// A secondary action: with its label on the technical page, an icon alone on the thread.
fn steer_button(
    shell: &Shell,
    id: &'static str,
    name: AppIcon,
    label: SharedString,
    kind: BtnKind,
    compact: bool,
) -> Stateful<Div> {
    if !compact {
        return action_button(shell, id, name, label, kind);
    }
    let b = square(id, name, label);
    if shell.cockpit.life.busy.is_some() {
        disabled(b)
    } else {
        b
    }
}

/// What there is to read once the work is done.
enum ResultOf {
    Document(String),
    Changes,
}

/// The summary, else the changed files. `None`: the task left nothing to read.
fn result_of(shell: &Shell, task: &TaskId) -> Option<ResultOf> {
    if let Some(name) = thread::summary_name(shell) {
        return Some(ResultOf::Document(name));
    }
    let task = shell.store.board_task(task)?;
    if task.glance.files.is_some_and(|files| files.count > 0) {
        return Some(ResultOf::Changes);
    }
    result_document(task).map(|name| ResultOf::Document(name.to_owned()))
}

fn see_result(
    task: &TaskId,
    result: ResultOf,
    kind: BtnKind,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    let task = task.clone();
    button_with_icon(
        "see-result",
        AppIcon::FileRead,
        tr(match result {
            ResultOf::Document(_) => "ui.report.read",
            ResultOf::Changes => "ui.lifecycle.action.see_result",
        }),
        kind,
    )
    .on_click(cx.listener(move |this, _, window, cx| {
        if this.route != Route::Thread {
            this.open_task(&task, window, cx);
        }
        match &result {
            ResultOf::Document(name) => thread::open_tab(this, Tab::Document(name.clone()), cx),
            ResultOf::Changes => thread::open_changes(cx),
        }
    }))
}

/// `small`: an icon alone, beside the main button of the head.
fn relaunch(task: &TaskId, kind: BtnKind, small: bool, cx: &mut Context<Shell>) -> Stateful<Div> {
    let task = task.clone();
    let label = tr("ui.lifecycle.action.relaunch");
    let button = match small {
        true => square("relaunch", AppIcon::Relaunch, label),
        false => button_with_icon("relaunch", AppIcon::Relaunch, label, kind),
    };
    button.on_click(cx.listener(move |this, _, _, cx| {
        this.launch = Some(LaunchDialog::for_task(&task, &this.store));
        cx.notify();
    }))
}

// ---------------------------------------------------------------- action bar

/// The actions on the execution: the likely next one first, then pause, cancel, edit, open the
/// worktree, and "Close" last.
pub fn action_bar(
    shell: &Shell,
    card: &TaskCard,
    exec: &ShownRun,
    look: BarLook,
    cx: &mut Context<Shell>,
) -> Div {
    let status = exec.status;
    let compact = look != BarLook::Page;
    let (asks, main) = match look {
        BarLook::Page | BarLook::Head { leads: Leads::Head } => (false, BtnKind::Primary),
        BarLook::Head {
            leads: Leads::Offer,
        } => (false, BtnKind::Secondary),
        BarLook::Head {
            leads: Leads::Asked,
        } => (true, BtnKind::Secondary),
    };
    let sized = |b: Stateful<Div>| if compact { b.h(px(SQUARE)) } else { b };
    let mut bar = div().flex().flex_wrap().items_center().gap_2();
    // Its machine does not answer: no order would reach it.
    if shell.store.silent_place(&card.id).is_some() {
        return bar;
    }
    let waiting = shell
        .store
        .inbox
        .iter()
        .filter(|d| d.execution == exec.id)
        .count();
    let task = card.id.clone();
    let unchanged = (shell.store.board_task(&task)).is_some_and(board::changed_nothing);
    // Steering, with labels: the likely next move first, then pause, skip the step, stop.
    // The decisions of this run already sit in the band above: no "Answer" here.
    match viewmodel::primary_action(status, waiting) {
        Some(PrimaryAction::Resume) => {
            let id = exec.id.clone();
            let label = if asks {
                "ui.thread.head.go_on"
            } else {
                "ui.lifecycle.action.resume"
            };
            bar = bar.child(
                sized(action_button(
                    shell,
                    "resume",
                    AppIcon::Play,
                    tr(label),
                    main,
                ))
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
        // The card of the request, under it, closes the task.
        Some(PrimaryAction::OpenReview) if unchanged => {
            let result = result_of(shell, &task);
            let see = result.map(|result| sized(see_result(&task, result, main, cx)));
            bar = bar.children(see);
        }
        Some(PrimaryAction::OpenReview) => {
            let task = task.clone();
            // Over the page, the card of the report has the dark button until it is read.
            let asked = shell.store.inbox.iter().find(|d| d.execution == exec.id);
            let report = (shell.store.board_task(&task)).and_then(|t| report_offer(t, asked));
            let main = match report {
                Some(report) if compact && report.first => BtnKind::Secondary,
                _ => main,
            };
            // In the head of the task, the word of its card.
            let label = match compact {
                true => "ui.board.act.review",
                false => "ui.cockpit.open_review",
            };
            bar = bar.child(
                sized(button_with_icon(
                    "open-review",
                    AppIcon::Diff,
                    tr(label),
                    main,
                ))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.go(Route::Review(task.clone()), window, cx)
                })),
            );
        }
        Some(PrimaryAction::SeeResult) => match result_of(shell, &task) {
            Some(result) => {
                bar = bar
                    .child(sized(see_result(&task, result, main, cx)))
                    .child(relaunch(&task, BtnKind::Secondary, compact, cx));
            }
            None => bar = bar.child(sized(relaunch(&task, main, false, cx))),
        },
        Some(PrimaryAction::Relaunch) => {
            bar = bar.child(sized(relaunch(&task, main, false, cx)));
        }
        Some(PrimaryAction::Answer(_)) | None => {}
    }
    // Nothing to pause while the task only waits for the human.
    let works = (shell.store.board_task(&card.id)).is_none_or(|task| board::at_work(task) > 0);
    let waits = viewmodel::waits_for_human(status);
    if status == ExecutionStatus::Running || (waits && works) {
        let id = exec.id.clone();
        bar = bar.child(
            steer_button(
                shell,
                "pause",
                AppIcon::Pause,
                tr("ui.calm.steer.pause"),
                BtnKind::Secondary,
                compact,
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
    if viewmodel::can_cancel_step(status) {
        bar = bar.child(
            steer_button(
                shell,
                "cancel-step",
                AppIcon::CancelStep,
                tr("ui.calm.steer.skip_step"),
                BtnKind::Secondary,
                compact,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.cockpit.life.confirm = Some(Confirm::CancelStep);
                cx.notify();
            })),
        );
    }
    if viewmodel::can_cancel_execution(status) {
        bar = bar.child(
            steer_button(
                shell,
                "cancel-execution",
                AppIcon::Stop,
                tr("ui.calm.steer.stop"),
                BtnKind::Danger,
                compact,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.cockpit.life.confirm = Some(Confirm::CancelExecution);
                cx.notify();
            })),
        );
    }
    if compact {
        if pull_request::is_offered(status) && !unchanged {
            bar = bar.child(copy_square(&card.id, cx));
        }
        bar = bar.children(row_actions::page_buttons(shell, &card.id, true, cx));
        bar = bar.children(close_task::close_button(card, status, true, cx));
        // Nobody works: it goes without being stopped first.
        let over = close_task::can_close(Some(status)) || (waits && !works);
        return bar.children(over.then(|| delete_task::delete_square(&card.id, &card.title, cx)));
    }
    // Opening, as icons: edit, IDE, terminal, folder; "Close" last.
    let mut tools = div().flex().items_center().gap_0p5();
    {
        let task = task.clone();
        tools = tools.child(
            icon_button(
                "edit-task",
                AppIcon::Edit,
                tr("ui.cockpit.edit"),
                IconBtnKind::Ghost,
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                this.open_task(&task, window, cx);
                thread::open_description(this, cx);
            })),
        );
    }
    let here = shell.store.is_here(&card.id);
    if let Some(dir) = exec.workdir.clone().filter(|_| here) {
        let terminal = dir.clone();
        let folder = dir.clone();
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
            )
            .child(
                icon_button(
                    "open-folder",
                    AppIcon::FolderOpen,
                    tr("ui.calm.open_folder"),
                    IconBtnKind::Ghost,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    open_result(this, crate::editor::open_folder(&folder));
                    cx.notify();
                })),
            );
    }
    tools = tools.children(row_actions::page_buttons(shell, &card.id, false, cx));
    tools = tools.children(close_task::close_button(card, status, false, cx));
    if close_task::can_close(Some(status)) {
        tools = tools.child(delete_task::delete_icon(&card.id, &card.title, cx));
    }
    bar.child(div().w(px(1.)).h(px(20.)).mx_1().bg(c(theme::BORDER)))
        .child(tools)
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
            .text_size(theme::text_secondary())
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
                .text_size(theme::text_secondary())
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

// ---------------------------------------------------------------- resume all

/// "Resume all" on a group of tasks to resume: resumes every stopped execution in it.
pub fn resume_all_button(
    shell: &Shell,
    id: &'static str,
    tasks: &[&TaskCard],
    cx: &mut Context<Shell>,
) -> Option<Stateful<Div>> {
    let mut runs: Vec<(Option<MachineId>, Vec<ExecutionId>)> = Vec::new();
    for task in tasks {
        let run = viewmodel::resumable(&[*task]);
        let at = shell.machine_of(&task.id);
        match runs.iter_mut().find(|(machine, _)| *machine == at) {
            Some((_, known)) => known.extend(run),
            None => runs.push((at, run)),
        }
    }
    if runs.iter().map(|(_, runs)| runs.len()).sum::<usize>() < 2 {
        return None;
    }
    Some(
        button_with_icon(id, AppIcon::Play, tr("ui.calm.resume_all"), BtnKind::Ghost).on_click(
            cx.listener(move |this, _, window, cx| {
                for (machine, executions) in runs.clone() {
                    this.call_to(
                        machine,
                        window,
                        cx,
                        move |client| {
                            Ok(executions
                                .iter()
                                .map(|id| client.control(id, ControlAction::Resume))
                                .collect::<Vec<_>>())
                        },
                        |this, results, _, cx| {
                            if let Some(Err(error)) = results.into_iter().find(Result::is_err) {
                                this.cockpit.life.error = Some(error.to_string());
                            }
                            cx.notify();
                        },
                    );
                }
            }),
        ),
    )
}
