//! What the human does on a branch: commit, push, merge, and ask an agent to solve a conflict.
//! Each one is asked in a small form of the card, never in the way of the rest.

use std::collections::{HashMap, HashSet};

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::*;
use honeypot_core::{AgentRef, TaskId};

use crate::app::Shell;
use honeypot_client::{ClientError, MergeOutcome, OutgoingMessage, PlaceGit};
use honeypot_ui::i18n::{tr, trf};
use honeypot_view::branches::{self, Branch, Step};

/// How the human left the "Git" section, for one task.
#[derive(Default)]
pub struct GitWork {
    pub(super) form: Option<Form>,
    /// By place.
    conflicts: HashMap<String, Conflict>,
    /// The branches the human unfolded or folded, by place.
    pub(super) unfolded: HashMap<String, bool>,
    /// The long lists shown whole.
    pub(super) whole: HashSet<String>,
    /// Projects whose merged branches show.
    pub(super) merged: HashSet<String>,
}

/// The step being asked: one at a time.
pub(super) struct Form {
    pub(super) place: String,
    pub(super) step: Step,
    /// The message of a commit.
    pub(super) message: Option<Entity<InputState>>,
    pub(super) busy: bool,
    pub(super) error: Option<String>,
}

impl Form {
    fn is(&self, place: &str, step: Step) -> bool {
        self.place == place && self.step == step
    }

    fn text(&self, cx: &App) -> String {
        let value = self.message.as_ref().map(|input| input.read(cx).value());
        value.unwrap_or_default().trim().to_string()
    }

    pub(super) fn can_run(&self, cx: &App) -> bool {
        !self.busy && (self.step != Step::Commit || !self.text(cx).is_empty())
    }
}

/// A merge that git refused, or left in the middle.
#[derive(Debug, Clone, Default)]
pub(super) struct Conflict {
    pub(super) files: Vec<String>,
    /// The last commit of the branch when it happened: a newer one may have solved it.
    head: Option<String>,
    /// The agent got the request.
    pub(super) asked: bool,
}

fn head(git: &PlaceGit) -> Option<String> {
    git.commits.first().map(|commit| commit.id.clone())
}

impl GitWork {
    pub(super) fn say_hint(&self, window: &mut Window, cx: &mut App) {
        if let Some(message) = self.form.as_ref().and_then(|form| form.message.as_ref()) {
            super::home_state::say_hint(message, "ui.thread.git.commit.message", window, cx);
        }
    }

    pub(super) fn conflict(&self, branch: &Branch) -> Option<Conflict> {
        let known = self
            .conflicts
            .get(&branch.place.id)
            .filter(|c| c.head == head(branch.git) && branch.git.to_merge > 0);
        let files = branch.conflicted_files();
        if files.is_empty() {
            return known.cloned();
        }
        Some(Conflict {
            files,
            head: head(branch.git),
            asked: known.is_some_and(|c| c.asked),
        })
    }
}

/// How many branches of the open task have a conflict.
pub(super) fn conflict_count(shell: &Shell) -> usize {
    let git = shell.thread.git();
    branches::repos(&shell.thread.places)
        .iter()
        .flat_map(|repo| &repo.open)
        .filter(|branch| git.conflict(branch).is_some())
        .count()
}

/// The button of the section: it asks, and never takes the question back.
pub(super) fn ask_push(
    shell: &mut Shell,
    place: &str,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let form = shell.thread.git().form.as_ref();
    if form.is_none_or(|form| !form.is(place, Step::Push)) {
        ask(shell, place, Step::Push, window, cx);
    }
}

/// A click on a step: asks, or takes the question back.
pub(super) fn ask(
    shell: &mut Shell,
    place: &str,
    step: Step,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    cx.notify();
    if let Some(form) = &shell.thread.git().form {
        if form.busy {
            return;
        }
        if form.is(place, step) {
            shell.thread.git_mut().form = None;
            return;
        }
    }
    let message = (step == Step::Commit).then(|| {
        let input = cx
            .new(|cx| InputState::new(window, cx).placeholder(tr("ui.thread.git.commit.message")));
        cx.subscribe_in(
            &input,
            window,
            |shell: &mut Shell, _, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter { .. } => run(shell, window, cx),
                // The button wakes up with the first letter.
                InputEvent::Change => cx.notify(),
                _ => {}
            },
        )
        .detach();
        input.update(cx, |input, cx| input.focus(window, cx));
        input
    });
    shell.thread.git_mut().form = Some(Form {
        place: place.to_owned(),
        step,
        message,
        busy: false,
        error: None,
    });
}

/// Does what the form asks. The answer goes to the task it was asked in: the human may have
/// opened another one meanwhile.
pub(super) fn run(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(task) = shell.thread.task.clone() else {
        return;
    };
    let Some(form) = shell.thread.git_mut().form.as_mut() else {
        return;
    };
    if !form.can_run(cx) {
        return;
    }
    form.busy = true;
    form.error = None;
    let (place, step, message) = (form.place.clone(), form.step, form.text(cx));
    let head = shell
        .thread
        .places
        .iter()
        .find(|p| p.id == place)
        .and_then(|p| head(p.git.as_ref()?));
    cx.notify();
    let (to, at) = (task.clone(), place.clone());
    shell.call_to(
        shell.machine_of(&task),
        window,
        cx,
        move |client| {
            Ok(match step {
                Step::Commit => client.commit_place(&to, &at, &message).map(|_| None),
                Step::Push => client.push_place(&to, &at).map(|_| None),
                Step::Merge => client.merge_place(&to, &at).map(Some),
            })
        },
        move |shell, result, _, cx| {
            cx.notify();
            let Some(git) = shell.thread.git_of(&task) else {
                return;
            };
            match result {
                Ok(outcome) => {
                    if git.form.as_ref().is_some_and(|f| f.is(&place, step)) {
                        git.form = None;
                    }
                    if let Some(MergeOutcome::Conflict { files }) = outcome {
                        let conflict = Conflict {
                            files,
                            head,
                            asked: false,
                        };
                        git.conflicts.insert(place, conflict);
                    } else if step == Step::Merge {
                        git.conflicts.remove(&place);
                    }
                }
                Err(error) => {
                    if let Some(form) = git.form.as_mut().filter(|f| f.is(&place, step)) {
                        form.busy = false;
                        form.error = Some(why(&error));
                    }
                }
            }
        },
    );
}

/// The error, with what the hook or the server said when only they know why.
fn why(error: &ClientError) -> String {
    match error {
        ClientError::Api { code, message }
            if matches!(
                code.as_str(),
                "commit_refused" | "push_rejected" | "push_failed"
            ) =>
        {
            [error.to_string(), message.trim().to_owned()].join("\n")
        }
        _ => error.to_string(),
    }
}

/// Who can solve a conflict of this branch.
pub(super) enum Solver {
    Agent(AgentRef),
    /// HoneyPot chooses.
    Task,
    Nobody,
}

pub(super) fn solver(shell: &Shell, git: &PlaceGit) -> Solver {
    match git.agents.first() {
        Some(agent) => Solver::Agent(agent.clone()),
        None if shell.thread.thread.can_write() => Solver::Task,
        None => Solver::Nobody,
    }
}

/// Writes to the agent of the branch what to solve.
pub(super) fn ask_to_solve(
    shell: &mut Shell,
    place: &str,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let Some(task) = shell.thread.task.clone() else {
        return;
    };
    let repos = branches::repos(&shell.thread.places);
    let branch = repos
        .iter()
        .flat_map(|repo| &repo.open)
        .find(|branch| branch.place.id == place);
    let Some(branch) = branch else {
        return;
    };
    let Some(conflict) = shell.thread.git().conflict(branch) else {
        return;
    };
    let agent = match solver(shell, branch.git) {
        Solver::Agent(agent) => Some(agent),
        Solver::Task => None,
        Solver::Nobody => return,
    };
    let text = trf(
        "ui.thread.git.conflict.message",
        &[
            ("branch", branch.git.branch.clone().unwrap_or_default()),
            ("path", branch.place.path.clone()),
            ("main", branches::main_name(branch.git).to_owned()),
            ("files", conflict.files.join(", ")),
        ],
    );
    let message = OutgoingMessage {
        text: text.to_string(),
        ..OutgoingMessage::default()
    };
    set_asked(shell, &task, place, conflict.clone(), true);
    cx.notify();
    let (to, at) = (task.clone(), place.to_owned());
    shell.call_to(
        shell.machine_of(&task),
        window,
        cx,
        move |client| Ok(client.write_to_task(&to, message, agent)),
        move |shell, result, _, cx| {
            if shell.store.acted(result).is_none() {
                // Not received: the button comes back.
                set_asked(shell, &task, &at, conflict, false);
            }
            cx.notify();
        },
    );
}

fn set_asked(shell: &mut Shell, task: &TaskId, place: &str, conflict: Conflict, asked: bool) {
    if let Some(git) = shell.thread.git_of(task) {
        git.conflicts
            .insert(place.to_owned(), Conflict { asked, ..conflict });
    }
}
