//! `--screen` demos that open the app (with `--mock`) with a dialog or a menu already on screen,
//! so every overlay can be looked at and captured without clicking. Each hook only sets the
//! state a click would set; the screens draw it as usual.
//!
//! The names are listed in the module doc of `main.rs`. Some are aliases of the demos of the
//! screens themselves (`project-delete`, `orch-new`…), under a `dialog-` name.

use gpui_kit::*;
use honeypot_core::{ProjectId, RequestId, TaskId};

use crate::app::{Route, Shell};
use crate::client::{ReleaseOutcome, ReleasedLine};
use crate::components::tooltip_body;
use crate::i18n::{tr, trf};
use crate::screens::close_task::CloseTaskDialog;
use crate::screens::inbox;
use crate::screens::launch::LaunchDialog;
use crate::screens::lifecycle::Confirm;

/// The dialog demos this module opens itself, with the screen they open on.
const OWN: &[(&str, &str)] = &[
    ("dialog-close-task", "cockpit"),
    ("dialog-close-task-report", "cockpit"),
    ("dialog-launch", "kanban"),
    ("dialog-cancel-step", "cockpit"),
    ("dialog-cancel-execution", "cockpit"),
    ("dialog-rewind", "cockpit"),
    ("dialog-force-rewind", "cockpit"),
    ("dialog-review-rollback", "review"),
    ("menu-project", "cockpit"),
    ("tooltips", "cockpit"),
    // Decide fast and safely: the decision card on the task screen, the review asking for
    // changes, a permission and a failure chosen in the inbox.
    ("task-waiting", "cockpit"),
    ("task-failed-fix", "cockpit"),
    ("review-changes", "review"),
    ("inbox-permission", "inbox"),
    ("inbox-failure", "inbox"),
];

/// `dialog-` names of the dialogs a screen demo already opens.
const ALIASES: &[(&str, &str)] = &[
    ("dialog-remove-project", "project-delete"),
    ("dialog-remove-project-busy", "project-delete-busy"),
    ("dialog-revoke-permission", "project-revoke"),
    ("dialog-unsaved-guard", "project-guard"),
    ("dialog-unsaved-guard-agent", "agents-guard"),
    ("dialog-unsaved-guard-orch", "orch-guard"),
    ("dialog-catalog-new", "orch-new"),
    ("dialog-catalog-new-agent", "agents-new"),
    ("dialog-catalog-delete", "orch-delete"),
    ("dialog-catalog-delete-agent", "agents-delete"),
];

/// The screen demo a `--screen` name stands for: an alias gives its target, anything else
/// stays as it is.
pub fn canonical(name: &str) -> &str {
    ALIASES
        .iter()
        .find(|(alias, _)| *alias == name)
        .map_or(name, |(_, target)| target)
}

/// The route a dialog demo opens on; `None` when `name` is not one of them.
pub fn route(name: &str) -> Option<Route> {
    let (_, screen) = OWN.iter().find(|(own, _)| *own == name)?;
    Route::from_name(screen)
}

/// A running task of the mock (the cockpit confirmations act on it).
const RUNNING: &str = "t-azure";
/// A finished task of the mock (closed by "Close the task").
const FINISHED: &str = "t-docs";
/// A task of the mock not started yet (launched by the launch dialog).
const TO_DO: &str = "t-sort";

/// Opens the dialog of a demo, once the shell exists. Does nothing for other names.
pub fn apply(shell: &mut Shell, name: &str, window: &mut Window, cx: &mut Context<Shell>) {
    match name {
        "dialog-close-task" | "dialog-close-task-report" => {
            let task = TaskId::from(FINISHED);
            shell.open_task(&task, window, cx);
            let title = shell
                .store
                .task(&task)
                .map(|t| t.title.clone())
                .unwrap_or_default();
            shell.close_task = Some(CloseTaskDialog {
                project: ProjectId::from("honeypot"),
                task,
                title,
                busy: false,
                report: (name == "dialog-close-task-report").then(report),
            });
        }
        "dialog-launch" => {
            shell.launch = Some(LaunchDialog::for_task(&TaskId::from(TO_DO), &shell.store));
        }
        "dialog-cancel-step"
        | "dialog-cancel-execution"
        | "dialog-rewind"
        | "dialog-force-rewind" => {
            shell.open_task(&TaskId::from(RUNNING), window, cx);
            let (step, label) = ("validation-plan".to_owned(), "validation-plan".to_owned());
            shell.cockpit.life.confirm = Some(match name {
                "dialog-cancel-step" => Confirm::CancelStep,
                "dialog-cancel-execution" => Confirm::CancelExecution,
                "dialog-rewind" => Confirm::Rewind { step, label },
                _ => Confirm::ForceRewind { step, label },
            });
        }
        // `Route::Review` loads the review, which resets the question: ask it after.
        "dialog-review-rollback" => shell.review.confirm_rollback = true,
        "menu-project" => shell.open_project_menu(window, cx),
        // A task waiting for a permission, and a failed step: their card on the task screen.
        "task-waiting" => shell.open_task(&TaskId::from("t-dates"), window, cx),
        "task-failed-fix" => shell.open_task(&TaskId::from("t-cache"), window, cx),
        // The agent reviewer of the mock asks for changes: open the message field.
        "review-changes" => crate::screens::review::ask_changes(shell, window, cx),
        "inbox-permission" => inbox::select(shell, RequestId::from("req-perm")),
        "inbox-failure" => inbox::select(shell, RequestId::from("req-failure")),
        "tooltips" => shell.tooltip_gallery = true,
        _ => return,
    }
    cx.notify();
}

/// `--screen tooltips`: tooltips of each kind side by side, against the right edge of the
/// window, as GPUI draws them. A tooltip only shows under the real pointer, which a capture
/// cannot move; this draws the same label.
pub fn tooltip_gallery(_shell: &Shell) -> AnyElement {
    let samples: Vec<Vec<SharedString>> = vec![
        // An icon button: one short line.
        vec![tr("ui.icons.close")],
        // A nav item: the screen, the decisions waiting, the shortcut.
        vec![
            tr("ui.review.approve"),
            trf("ui.header.decisions_waiting", &[("n", "2".into())]),
            "Ctrl+2".into(),
        ],
        // The service chip: a title, an address, a long path, a version, a hint.
        vec![
            tr("ui.service.running"),
            trf(
                "ui.header.service_url",
                &[("url", "http://127.0.0.1:7420".into())],
            ),
            trf(
                "ui.header.service_root",
                &[(
                    "path",
                    r"C:\Users\guillaume\OneDrive - Entreprise\Documents\HoneyPot\racine".into(),
                )],
            ),
            trf("ui.header.app_version", &[("version", "0.1.0".into())]),
            tr("ui.header.service_open"),
        ],
        // A button with a hint sentence.
        vec![tr("ui.review.approve"), tr("ui.review.approve_hint")],
        // One long sentence.
        vec![tr("ui.close_task.keeps")],
    ];
    let mut column = div()
        .absolute()
        .top(px(140.))
        .right(px(16.))
        .flex()
        .flex_col()
        .items_end()
        .gap_4();
    for lines in samples {
        column = column.child(tooltip_body(&lines));
    }
    column.into_any_element()
}

/// What "Close the task" reports in the demo: one line of each outcome.
fn report() -> Vec<ReleasedLine> {
    let line = |kind: &str, target: &str, outcome, reason: Option<&str>, error: Option<&str>| {
        ReleasedLine {
            kind: kind.into(),
            repo: Some("honeypot-core".into()),
            target: target.into(),
            outcome,
            reason: reason.map(Into::into),
            error: error.map(Into::into),
        }
    };
    vec![
        line(
            "worktree",
            "~/.honeypot/worktrees/honeypot-core/t-docs",
            ReleaseOutcome::Freed,
            None,
            None,
        ),
        line(
            "branch",
            "hp/t-docs",
            ReleaseOutcome::Kept,
            Some("unmerged"),
            None,
        ),
        line(
            "worktree",
            "~/.honeypot/worktrees/honeypot-ui/t-docs",
            ReleaseOutcome::Failed,
            None,
            Some("Access is denied. (os error 5)"),
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::{ALIASES, OWN, canonical, route};
    use crate::app::Route;

    #[test]
    fn every_demo_opens_a_screen() {
        for (name, _) in OWN {
            assert!(route(name).is_some(), "{name}");
        }
        for (alias, _) in ALIASES {
            assert!(Route::from_name(canonical(alias)).is_some(), "{alias}");
        }
        assert_eq!(canonical("project"), "project");
    }
}
