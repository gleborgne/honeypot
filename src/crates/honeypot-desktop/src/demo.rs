//! `--screen` demos that open the app (with `--mock`) with a dialog or a menu already on screen,
//! so every overlay can be looked at and captured without clicking. Each hook only sets the
//! state a click would set; the screens draw it as usual.
//!
//! The names are in the module doc of `main.rs`; some alias a demo of a screen (`dialog-…`).

use std::collections::BTreeMap;

use gpui_kit::*;
use honeypot_core::{ProjectId, TaskId};

use crate::app::{Route, Shell};
use crate::screens::close_task::{self, CloseTaskDialog, Closed};
use crate::screens::cockpit::Tab;
use crate::screens::launch::LaunchDialog;
use crate::screens::lifecycle::Confirm;
use crate::service_process::{Failure, ServiceState};
use crate::tool_setup::Stage;
use honeypot_client::machine::MachineInfo;
use honeypot_client::mock::MockTeam;
use honeypot_client::mock::board::BIG_TASK;
use honeypot_client::{ClientError, HarnessHealth, LaunchOptions, ReleaseOutcome, ReleasedLine};
use honeypot_ui::components::tooltip_body;
use honeypot_ui::i18n::{tr, trf};

/// Start-up demos (first run, connection failed): the service is not running, or the first
/// run is not over. Shown before any route.
pub const STARTUP: &[&str] = &[
    "onboarding",
    "onboarding-tools-found",
    "onboarding-tools-missing",
    "onboarding-tools-checking",
    "onboarding-tools-off",
    "onboarding-installing",
    "onboarding-sign-in",
    "onboarding-setup-failed",
    "onboarding-root",
    "onboarding-root-existing",
    "onboarding-projects",
    "onboarding-projects-none",
    "onboarding-tastes",
    "onboarding-ready",
    "onboarding-ready-none",
    "onboarding-again",
    "connection-failed",
    "connection-failed-port",
    "connection-failed-no-service",
    "connection-failed-token",
    "connection-failed-other",
    "attached-unreachable",
    "attached-key",
    "attached-old-service",
    "attached-old-app",
];

/// What the mock shows for a `--screen`: the service state, and whether the first-launch guide
/// goes on although the service runs.
pub fn startup_service(screen: Option<&str>) -> (ServiceState, bool) {
    let failed = |f| (ServiceState::Failed(f), false);
    if matches!(screen, Some("board-cut" | "thread-cut")) {
        return failed(Failure::Lost);
    }
    let screen = screen.filter(|s| STARTUP.contains(s));
    match screen.unwrap_or_default() {
        "onboarding-again" => (ServiceState::Running { managed: true }, true),
        name if ["onboarding-projects", "onboarding-tastes", "onboarding-ready"]
            .iter()
            .any(|late| name.starts_with(late)) =>
        {
            (ServiceState::Running { managed: true }, true)
        }
        name if name.starts_with("onboarding") => (ServiceState::NeedsRoot, false),
        "connection-failed" | "connection-failed-port" => failed(Failure::Exited(
            "address 127.0.0.1:7420 already in use (os error 10048)".into(),
        )),
        "connection-failed-no-service" => failed(Failure::NoBinary),
        "connection-failed-token" => failed(Failure::TokenRefused),
        "connection-failed-other" => failed(Failure::Exited(
            "Invalid root folder: C:\\Users\\camille\\HoneyPot\\agents\\dev.yaml line 4: unknown harness `claud`".into(),
        )),
        "attached-unreachable" => failed(Failure::Unreachable("http://127.0.0.1:7421".into())),
        "attached-key" => failed(Failure::KeyRefused),
        "attached-old-service" => failed(Failure::ServiceTooOld("0.1.0".into())),
        "attached-old-app" => failed(Failure::AppTooOld("0.9.0".into())),
        _ => (ServiceState::Running { managed: false }, false),
    }
}

/// The other machine the mock is attached to, for the `attached-*` screens.
pub fn attached_machine(screen: Option<&str>) -> Option<MachineInfo> {
    screen?.starts_with("attached-").then(|| MachineInfo {
        id: "tower".into(),
        name: "tour-bureau".into(),
        os: "linux".into(),
    })
}

/// What the harness check answers in the mock (`None`: still checking). By default Claude Code
/// is installed and Codex is not, so screens can show the "missing harness" notice.
pub fn mock_harnesses(screen: Option<&str>) -> Option<Vec<HarnessHealth>> {
    let claude = |installed: bool| HarnessHealth {
        harness: "claude".into(),
        program: "claude".into(),
        installed,
        path: installed.then(|| r"C:\Users\camille\.local\bin\claude.exe".into()),
        version: installed.then(|| "2.1.4 (Claude Code)".into()),
        logged_in: Some(installed),
    };
    let codex = |installed: bool| HarnessHealth {
        harness: "codex".into(),
        program: "codex".into(),
        installed,
        path: installed.then(|| r"C:\Users\camille\AppData\Roaming\npm\codex.cmd".into()),
        version: installed.then(|| "codex-cli 0.48.0".into()),
        logged_in: Some(installed),
    };
    match screen.unwrap_or_default() {
        "onboarding-tools-checking" => None,
        "onboarding-tools-found" => Some(vec![claude(true), codex(true)]),
        "onboarding-tools-missing"
        | "onboarding-installing"
        | "onboarding-sign-in"
        | "onboarding-setup-failed"
        | "onboarding-ready-none" => Some(vec![claude(false), codex(false)]),
        _ => Some(vec![claude(true), codex(false)]),
    }
}

/// The setups under way in the guide.
pub fn mock_setups(screen: Option<&str>) -> BTreeMap<String, Stage> {
    let stages = match screen.unwrap_or_default() {
        "onboarding-installing" => vec![("claude", Stage::Installing)],
        "onboarding-sign-in" => vec![(
            "claude",
            Stage::SigningIn {
                url: Some("https://claude.ai/".into()),
                needs_code: true,
            },
        )],
        "onboarding-setup-failed" => vec![
            ("claude", Stage::SignInFailed),
            ("codex", Stage::InstallFailed("npm ERR! network".into())),
        ],
        _ => Vec::new(),
    };
    let named = stages.into_iter();
    named
        .map(|(name, stage)| (name.to_owned(), stage))
        .collect()
}

/// The dialog demos this module opens itself, with the screen they open on.
const OWN: &[(&str, &str)] = &[
    ("dialog-close-task", "cockpit"),
    ("dialog-approve-close-edits", "board"),
    ("dialog-approve-close-moving", "board"),
    ("dialog-approve-close-points", "board"),
    ("gauge", "board"),
    // The states of the Board.
    ("board-cases", "board"),
    ("board-story", "board"),
    ("board-told", "board"),
    ("board-told-refused", "board"),
    ("board-quiet", "board"),
    ("board-finished", "board"),
    ("board-points", "board"),
    ("board-preview", "board"),
    ("board-pinned", "board"),
    ("board-cut", "board"),
    ("board-digest", "board"),
    ("board-list", "board"),
    // Many tasks: do they stay fluid?
    ("board-40", "board"),
    ("board-120", "board"),
    ("board-list-40", "board"),
    ("board-list-120", "board"),
    ("board-list-blocked", "board"),
    ("board-list-empty", "board"),
    ("board-list-machines", "board"),
    ("thread-cut", "thread"),
    // A task whose account has nothing left, and the accounts that can take over.
    ("task-out-of-credit", "cockpit"),
    ("dialog-close-task-report", "cockpit"),
    ("dialog-launch", "board"),
    ("dialog-launch-suggested-title", "board"),
    ("dialog-launch-blocked", "board"),
    ("dialog-launch-refused", "board"),
    ("dialog-cancel-step", "cockpit"),
    ("dialog-cancel-execution", "cockpit"),
    ("dialog-rewind", "cockpit"),
    ("dialog-force-rewind", "cockpit"),
    ("dialog-review-rollback", "review"),
    ("dialog-hand-edits", "review"),
    ("menu-project", "board"),
    ("new-task", "board"),
    ("menu-links", "board"),
    // The tree of the groups.
    ("tree-open", "tree"),
    ("tree-menu", "tree"),
    ("tree-menu-group", "tree"),
    ("tree-move", "tree"),
    ("tree-moved", "tree"),
    ("tree-compose", "tree"),
    ("tree-naming", "tree"),
    ("tree-search", "tree"),
    ("tree-first", "tree"),
    ("tree-edit", "tree"),
    // A folder of the computer over the window, then dropped.
    ("drop-over", "board"),
    ("drop-one", "board"),
    ("drop-many", "board"),
    ("drop-file", "board"),
    ("drop-task", "board"),
    ("drop-group-over", "tree"),
    ("drop-group", "tree"),
    // Several machines.
    ("board-machines", "board"),
    ("new-task-machines", "board"),
    ("new-task-machines-menu", "board"),
    ("new-task-machines-code", "board"),
    ("new-task-machines-branch", "board"),
    ("new-task-machines-refused", "board"),
    ("new-task-machines-repos", "board"),
    ("thread-machine", "thread"),
    ("thread-machine-silent", "thread"),
    ("tooltips", "cockpit"),
    // The error banner with its detail, and the tasks put away.
    ("banner", "board"),
    ("board-closed", "board"),
    // The command palette, and the words that filter the tasks.
    ("palette", "board"),
    ("palette-search", "board"),
    ("palette-long", "board"),
    ("palette-none", "board"),
    ("palette-actions", "thread"),
    ("palette-review", "review"),
    ("board-filter", "board"),
    ("board-filter-none", "board"),
    ("thread-filter", "thread"),
    ("thread-filter-none", "thread"),
    ("thread-closed", "thread"),
    // Decide fast and safely: the decision card on the task screen, the review asking for
    // changes.
    ("task-waiting", "cockpit"),
    ("task-failed-fix", "cockpit"),
    ("review-changes", "review"),
    // Work through what waits, one request at a time: its first item, one of each kind, an answer
    // on its way, refused, too late, a new request, and the end.
    ("queue", "board"),
    ("queue-permission", "board"),
    ("queue-question", "board"),
    ("queue-failure", "board"),
    ("queue-stopped", "board"),
    ("queue-sending", "board"),
    ("queue-failed", "board"),
    ("queue-elsewhere", "board"),
    ("queue-new", "board"),
    ("queue-end", "board"),
    // Calm task screen: a task not started, the activity summary, the raw log filtered, and
    // the confirmation of "Stop".
    ("task-not-started", "cockpit"),
    ("task-not-started-points", "cockpit"),
    ("task-activity", "cockpit"),
    ("task-log-filtered", "cockpit"),
    ("dialog-stop-steer", "cockpit"),
    // Task description: the page with its images, the editor with the image strip, the
    // empty invitation, and a screenshot pasted in the new-task form.
    ("task-description", "cockpit"),
    ("task-description-edit", "cockpit"),
    ("task-description-empty", "cockpit"),
    ("dialog-new-task-paste", "board"),
    ("new-task-blocked", "board"),
    ("new-task-ticket", "board"),
    // The thread of a large task: the last words, one agent, the description, a document.
    ("thread-agent", "thread"),
    ("thread-agents-inbox", "thread"),
    ("thread-description", "thread"),
    ("thread-document", "thread"),
    ("thread-report", "thread"),
    ("thread-item", "thread"),
    // A document: a passage picked, a question being written about it, two versions compared, an
    // old one, its text being written, a newer version meanwhile, the private notes.
    ("document", "thread"),
    ("document-passage", "thread"),
    ("document-write", "thread"),
    ("document-compare", "thread"),
    ("document-old", "thread"),
    ("document-edit", "thread"),
    ("document-edit-conflict", "thread"),
    ("document-notes", "thread"),
    ("document-remarks", "thread"),
    // The points of a task: the list, one open, one being sent back or dropped, some ticked, the
    // ways to hand them over, the handled ones, a task with private ones, one with none.
    ("thread-points", "thread"),
    ("thread-points-open", "thread"),
    ("thread-points-redo", "thread"),
    ("thread-points-drop", "thread"),
    ("thread-points-send", "thread"),
    ("thread-points-ways", "thread"),
    ("thread-points-handled", "thread"),
    ("thread-points-private", "thread"),
    ("thread-points-empty", "thread"),
    // A point noted on lines of code, and one without a task.
    ("points-note", "thread"),
    ("points-note-quick", "thread"),
    // The team of a task, from the offer to the end.
    ("team-proposal", "thread"),
    ("team-proposal-idle", "thread"),
    ("team", "thread"),
    ("team-three", "thread"),
    ("team-failed", "thread"),
    ("team-supervisor", "thread"),
    ("team-versions", "thread"),
    ("team-alone", "thread"),
    ("team-over", "thread"),
    ("team-none", "thread"),
    ("thread-simple", "thread"),
    ("thread-done", "thread"),
    ("thread-tabs", "thread"),
    ("thread-panes", "thread"),
    ("thread-folded", "thread"),
    // The sections of its column: the files, the branches and the steps on them.
    ("thread-files", "thread"),
    ("thread-files-search", "thread"),
    ("thread-file", "thread"),
    ("thread-file-whole", "thread"),
    ("thread-file-markdown", "thread"),
    ("thread-file-edit", "thread"),
    ("thread-file-conflict", "thread"),
    ("thread-file-leave", "thread"),
    ("thread-logbook", "thread"),
    ("thread-logbook-edit", "thread"),
    ("thread-finished", "thread"),
    ("pull-request", "thread"),
    ("pull-request-writing", "thread"),
    ("pull-request-failed", "thread"),
    ("pull-request-kept", "thread"),
    ("thread-quiet", "thread"),
    ("thread-git", "thread"),
    ("thread-new-agent", "thread"),
    ("thread-git-commit", "thread"),
    ("thread-git-push", "thread"),
    ("thread-git-conflict", "thread"),
];

/// `dialog-` names of the dialogs a screen demo already opens.
const ALIASES: &[(&str, &str)] = &[
    ("attached-settings", "global-settings"),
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
pub const FINISHED: &str = "t-journal";
/// A task of the mock not started yet (launched by the launch dialog).
const TO_DO: &str = "t-sort";

/// The task of the mock several agents work on.
const TEAM: &str = "t-intervenants";

/// Opens the dialog of a demo, once the shell exists. Does nothing for other names.
pub fn apply(shell: &mut Shell, name: &str, window: &mut Window, cx: &mut Context<Shell>) {
    if STARTUP.contains(&name) {
        crate::screens::onboarding::demo(shell, name, cx);
        return;
    }
    crate::screens::app_update::demo(shell, name);
    if MockTeam::of_screen(name).is_some() {
        shell.open_task(&TaskId::from(TEAM), window, cx);
        return;
    }
    if [
        "new-task",
        "menu-links",
        "drop-task",
        "new-task-machines",
        "new-task-machines-menu",
        "new-task-machines-code",
        "new-task-machines-branch",
        "new-task-machines-refused",
        "new-task-machines-repos",
        "dialog-new-task-paste",
        "new-task-blocked",
        "new-task-ticket",
    ]
    .contains(&name)
    {
        crate::screens::new_task::open(shell, window, cx);
    }
    match name {
        "dialog-close-task" | "dialog-close-task-report" => {
            let task = TaskId::from(FINISHED);
            shell.open_task(&task, window, cx);
            let title = shell
                .store
                .task(&task)
                .map(|t| t.title.clone())
                .unwrap_or_default();
            let closed = Closed {
                project: ProjectId::from("honeypot"),
                task,
                title,
                lines: report(),
            };
            if name == "dialog-close-task-report" {
                close_task::show_report(shell, closed);
            } else {
                // The service did not answer: closing is offered again.
                let mut dialog = CloseTaskDialog::new(closed);
                dialog.error = Some(ClientError::Unavailable("127.0.0.1:7420".into()).to_string());
                shell.close_task = Some(dialog);
            }
        }
        name if name.starts_with("dialog-approve-close-") => {
            let of = match name {
                "dialog-approve-close-points" => "t-menu",
                _ => "t-theme",
            };
            let review = shell.store.inbox.iter().find(|d| d.task.as_str() == of);
            if let Some(review) = review.cloned() {
                close_task::ask_approved(shell, &review, window, cx);
            }
        }
        "new-task-machines" | "new-task-machines-menu" => {
            crate::screens::new_task::demo_machine(shell, name.ends_with("-menu"));
        }
        name if name.starts_with("new-task-machines-") => {
            crate::screens::new_task::demo_code(shell, name.ends_with("-repos"), window, cx);
            if name.ends_with("-branch") {
                crate::screens::launch_checks::demo_branches(shell, window, cx);
            }
        }
        name if name.starts_with("agent-review-") => {
            crate::screens::agent_review::demo(shell, name, window, cx);
        }
        "thread-machine" => shell.open_task(&TaskId::from(BIG_TASK), window, cx),
        "thread-machine-silent" => {
            shell.open_task(&TaskId::from(crate::machines::demo::SILENT), window, cx);
        }
        name if name.starts_with("machines-") => {
            crate::screens::machines::demo(shell, name, window, cx);
        }
        name if name.starts_with("keys-") => crate::screens::shortcuts::demo(shell, name, cx),
        "gauge" => crate::app::status_bar::demo(shell),
        "board-story"
        | "board-told"
        | "board-told-refused"
        | "board-quiet"
        | "board-points"
        | "board-digest"
        | "board-finished"
        | "board-preview"
        | "board-pinned"
        | "board-list"
        | "board-list-40"
        | "board-list-120"
        | "board-list-blocked"
        | "board-list-empty"
        | "board-list-machines" => {
            crate::screens::board::demo(shell, name, window, cx);
        }
        "dialog-launch" => {
            shell.launch = Some(LaunchDialog::for_task(&TaskId::from(TO_DO), &shell.store));
        }
        "dialog-launch-suggested-title" => {
            let task = TaskId::from(TO_DO);
            if let Some(card) = shell.store.board_task(&task).cloned() {
                if let Some(other) = shell
                    .store
                    .board
                    .iter()
                    .find(|t| t.id != task && t.projects == card.projects)
                {
                    use honeypot_client::board::TaskChange;
                    let _ = shell.store.client.change_task(
                        &other.id,
                        TaskChange {
                            title: Some(card.title),
                            ..TaskChange::default()
                        },
                    );
                }
                let _ = shell.store.client.add_point(
                    &task,
                    "Garder le tri choisi.\n\n![capture 3](attachments/capture-3.png)",
                    false,
                    None,
                );
                shell.store.refresh();
                shell.launch = Some(LaunchDialog::for_task(&task, &shell.store));
            }
        }
        // Several steps cannot work in its two repositories.
        "dialog-launch-blocked" => {
            let task = TaskId::from(honeypot_client::mock::board::GROUP_TASK);
            shell.launch = Some(LaunchDialog::for_task(&task, &shell.store));
        }
        // Waits for another task, already planned, and refused by the service at the first try.
        "dialog-launch-refused" => {
            let task = TaskId::from(TO_DO);
            let client = shell.store.client.clone();
            let _ = client.add_dependency(&task, &TaskId::from(RUNNING));
            let options = LaunchDialog::for_task(&task, &shell.store).options;
            let _ = client.schedule_task(&task, "18:00", options);
            shell.store.refresh();
            let error = honeypot_client::ClientError::Api {
                code: "plan_changed".into(),
                message: String::new(),
            };
            let dialog = LaunchDialog::for_task(&task, &shell.store);
            let options = LaunchOptions {
                mode: honeypot_client::WorkMode::CurrentBranch,
                ..dialog.options.clone()
            };
            shell.launch = Some(dialog.refused(options, &error));
        }
        "dialog-cancel-step"
        | "dialog-cancel-execution"
        | "dialog-stop-steer"
        | "dialog-rewind"
        | "dialog-force-rewind" => {
            shell.open_details(&TaskId::from(RUNNING), Tab::Activity, window, cx);
            let (step, label) = ("validation-plan".to_owned(), "validation-plan".to_owned());
            shell.cockpit.life.confirm = Some(match name {
                "dialog-cancel-step" => Confirm::CancelStep,
                "dialog-cancel-execution" | "dialog-stop-steer" => Confirm::CancelExecution,
                "dialog-rewind" => Confirm::Rewind { step, label },
                _ => Confirm::ForceRewind { step, label },
            });
        }
        // `Route::Review` loads the review, which resets the question: ask it after.
        "dialog-review-rollback" => shell.review.confirm_rollback = true,
        // Approved from the queue: the human did not see what was changed by hand.
        "dialog-hand-edits" => crate::screens::code_changed::demo(shell, window, cx),
        "menu-project" => shell.open_project_menu(window, cx),
        "menu-links" => crate::screens::link_picker::open(
            shell,
            crate::screens::pickers::Place::NewTask,
            window,
            cx,
        ),
        name if name.starts_with("drop-") => crate::screens::add_folder::demo(name, window, cx),
        name if name.starts_with("tree-") => {
            crate::screens::projects::demo(shell, name, window, cx)
        }
        name if name.starts_with("phones-") => {
            crate::screens::global_settings::phones::demo(shell, name, cx)
        }
        name if name.starts_with("dictation-") => crate::screens::dictation::demo(shell, name, cx),
        "thread-simple" => shell.open_task(&TaskId::from(RUNNING), window, cx),
        "thread-done" => shell.open_task(&TaskId::from(FINISHED), window, cx),
        "board-closed" | "thread-closed" => {
            let task = TaskId::from(FINISHED);
            let _ = shell.store.client.close_task(&"honeypot".into(), &task);
            shell.store.refresh();
            crate::prefs::set_group_open(honeypot_view::board::Group::Closed, true);
            if name == "thread-closed" {
                shell.open_task(&task, window, cx);
            }
        }
        "to-try" | "to-try-wrong" => crate::screens::to_try::demo(shell, name, window, cx),
        "palette" => crate::screens::command_palette::demo(shell, "", window, cx),
        "palette-search" => crate::screens::command_palette::demo(shell, "a", window, cx),
        "palette-long" => crate::screens::command_palette::demo(shell, "4812", window, cx),
        "palette-none" => crate::screens::command_palette::demo(shell, "zzz", window, cx),
        "palette-actions" | "palette-review" => {
            crate::screens::command_palette::demo(shell, ">", window, cx)
        }
        "board-filter" | "thread-filter" => shell.filter.write("a", window, cx),
        "board-filter-none" | "thread-filter-none" => {
            shell.set_project(Some("honeypot".into()), window, cx);
            shell.filter.write("zzz", window, cx)
        }
        name if ["thread-", "document", "points-note"]
            .iter()
            .any(|start| name.starts_with(start)) =>
        {
            crate::screens::thread::demo(shell, name, window, cx)
        }
        name if name.starts_with("queue") => {
            crate::screens::decision_queue::demo(shell, name, window, cx)
        }
        // A task waiting for a permission, and a failed step: their card on the task screen.
        "task-waiting" => shell.open_task(&TaskId::from("t-dates"), window, cx),
        "task-failed-fix" => shell.open_task(&TaskId::from("t-cache"), window, cx),
        "task-out-of-credit" => shell.open_task(&TaskId::from("t-docs"), window, cx),
        "task-not-started" => shell.open_task(&TaskId::from(TO_DO), window, cx),
        "task-activity" => {
            shell.open_details(&TaskId::from(RUNNING), Tab::Activity, window, cx);
        }
        // The raw log with only the commands and the errors.
        "task-log-filtered" => {
            shell.open_details(&TaskId::from(RUNNING), Tab::Log, window, cx);
            shell.cockpit.log_filter.commands = true;
            shell.cockpit.log_filter.errors = true;
        }
        // The agent reviewer of the mock asks for changes: open the message field.
        "review-changes" => crate::screens::review::ask_changes(shell, window, cx),
        "task-description" => {
            shell.open_details(&TaskId::from(RUNNING), Tab::Description, window, cx);
        }
        "task-description-edit" => {
            let task = TaskId::from(RUNNING);
            shell.open_details(&task, Tab::Description, window, cx);
            crate::screens::description::demo_write(shell, &task, window, cx);
        }
        // A task never started, with no description: the invitation sits in its sheet.
        "task-not-started-points" => {
            let task = TaskId::from(TO_DO);
            for text in [
                "Garder le tri choisi quand on revient sur la page.",
                "Montrer la flèche du tri sur la colonne.",
            ] {
                let _ = shell.store.client.add_point(&task, text, false, None);
            }
            shell.store.refresh();
            shell.open_task(&task, window, cx);
        }
        "task-not-started-options" => {
            let task = TaskId::from(TO_DO);
            shell.open_task(&task, window, cx);
            crate::screens::prepare::demo_options(shell, &task, window, cx);
        }
        "dialog-delete-task" => {
            let task = TaskId::from(honeypot_client::mock::board::BIG_TASK);
            shell.open_task(&task, window, cx);
            let title = shell.store.board_task(&task).map(|t| t.title.clone());
            crate::screens::delete_task::ask(shell, &task, &title.unwrap_or_default(), window, cx);
        }
        "pull-request" | "pull-request-writing" | "pull-request-failed" | "pull-request-kept" => {
            crate::screens::pull_request::demo(shell, name, window, cx);
        }
        "menu-launcher" => {
            shell.open_task(&TaskId::from(TO_DO), window, cx);
            shell.open_menu = Some(crate::screens::pickers::Menu::Launcher(
                crate::screens::pickers::Place::Prepare,
            ));
        }
        "task-description-empty" => shell.open_task(&TaskId::from("t-trans"), window, cx),
        "new-task-blocked" => crate::screens::new_task::demo_blocked(shell, window, cx),
        "new-task-ticket" => crate::screens::new_task::demo_ticket(shell, window, cx),
        "dialog-new-task-paste" => {
            let shot = honeypot_client::mock::task_attachments::screenshot([217, 119, 6], 2);
            crate::screens::new_task::demo_paste(shell, shot, window, cx);
        }
        "banner" => {
            let problem: crate::store::Problem = honeypot_client::ClientError::Api {
                code: "internal".into(),
                message: "git diff failed (exit 128): fatal: bad revision".into(),
            }
            .into();
            shell.store.detail_open = None;
            shell.store.error = Some(problem);
        }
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
        vec![tr("ui.close_task.explain_approve")],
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
    use super::{ALIASES, OWN, STARTUP, canonical, mock_harnesses, route, startup_service};
    use crate::app::Route;
    use crate::service_process::ServiceState;

    #[test]
    fn every_startup_demo_stops_before_the_routes() {
        for name in STARTUP {
            let (state, ready) = startup_service(Some(name));
            let running = matches!(state, ServiceState::Running { .. });
            assert!(!running || ready, "{name}");
        }
        assert_eq!(mock_harnesses(Some("onboarding-tools-checking")), None);
        let default = mock_harnesses(None).unwrap();
        assert!(default.iter().any(|h| h.installed) && default.iter().any(|h| !h.installed));
    }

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
