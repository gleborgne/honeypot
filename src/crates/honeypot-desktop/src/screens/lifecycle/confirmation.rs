//! The confirmation dialog of the destructive actions.

use gpui_kit::*;

use super::{Confirm, run, show_error};
use crate::app::Shell;
use honeypot_client::*;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};

// ---------------------------------------------------------------- confirmation

fn confirm_texts(confirm: &Confirm) -> (SharedString, SharedString, SharedString) {
    match confirm {
        Confirm::CancelStep => (
            tr("ui.lifecycle.confirm.cancel_step_title"),
            tr("ui.lifecycle.confirm.cancel_step_body"),
            tr("ui.lifecycle.confirm.cancel_step_go"),
        ),
        Confirm::CancelExecution => (
            tr("ui.calm.confirm.stop_title"),
            tr("ui.calm.confirm.stop_body"),
            tr("ui.calm.confirm.stop_go"),
        ),
        Confirm::StopTeam { .. } => (
            tr("ui.team.stop.title"),
            tr("ui.team.stop.body"),
            tr("ui.team.head.stop"),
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
    let Some(confirm) = shell.cockpit.life.confirm.take() else {
        return;
    };
    let task = (shell.cockpit.selected.as_ref()).and_then(|id| shell.store.board_task(id));
    let shown = task.and_then(|task| shell.cockpit.shown_run(task));
    let read = || shell.cockpit.exec.as_ref().map(|e| e.id.clone());
    let shown = shown.map(|run| run.id).or_else(read);
    // What was asked about, not what is on screen by now.
    let of_team = match &confirm {
        Confirm::StopTeam { run } => Some(run.clone()),
        _ => None,
    };
    let Some(exec) = of_team.or(shown) else {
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
        // The whole task stops: a run left behind would still wait for the human.
        Confirm::CancelExecution => {
            let live = shell.thread.runs.iter().filter(|run| run.live);
            let beside = live.map(|run| run.execution.clone());
            let beside = beside.filter(|run| *run != exec);
            let runs: Vec<_> = std::iter::once(exec.clone()).chain(beside).collect();
            run(
                shell,
                "cancel-execution",
                window,
                cx,
                move |client| client.cancel_executions(&runs),
                show_error,
            )
        }
        Confirm::StopTeam { .. } => run(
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
    let busy = shell.cockpit.life.busy.is_some();
    let close = dialog_close("confirm-x", !busy);
    let close = if busy {
        close
    } else {
        close.on_click(cx.listener(|this, _, _, cx| {
            this.cockpit.life.confirm = None;
            cx.notify();
        }))
    };
    let go = button("confirm-go", go, BtnKind::Danger);
    let go = if busy {
        disabled(go)
    } else {
        go.on_click(cx.listener(|this, _, window, cx| confirmed(this, window, cx)))
    };
    let panel = modal_panel(520.)
        .child(dialog_title(title, close))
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
                .child(go),
        );
    Some(modal("lifecycle-confirm-scrim", panel))
}
