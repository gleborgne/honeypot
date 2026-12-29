//! What a launch takes with it: the end the human accepted and, on another machine, the commits it
//! starts from.

use std::sync::Arc;

use honeypot_core::code::{CodeQuestion, CodeStart};
use honeypot_view::code_start::{self, Choices, Departure, Seen};
use honeypot_view::machine_projects::same_projects;

use super::*;

/// The launch the choices are about.
#[derive(Clone, PartialEq)]
pub struct About {
    pub(super) place: Place,
    pub(super) task: Option<TaskId>,
    pub(super) machine: Option<MachineId>,
    pub(super) projects: Vec<ProjectId>,
}

impl Subject {
    pub(super) fn about(&self) -> About {
        About {
            place: self.place,
            task: self.task.clone(),
            machine: self.machine.clone(),
            projects: self.question.projects.clone(),
        }
    }

    /// `None`: on this computer, or in the folder of the human, where nothing is brought.
    pub(super) fn code_question(&self) -> Option<CodeQuestion> {
        self.machine.as_ref()?;
        let asked = &self.question;
        let repos = (!asked.repos.is_empty()).then(|| asked.repos.clone());
        (asked.mode == WorkMode::Worktree).then(|| CodeQuestion {
            projects: asked.projects.clone(),
            orchestration: asked.orchestration.clone(),
            repos,
            again: false,
        })
    }
}

/// What both machines say of the code of this launch.
pub(super) fn seen(shell: &Shell, subject: &Subject) -> Option<Seen> {
    let question = subject.code_question()?;
    let (home, away) = (&shell.store, shell.store.side(subject.machine.as_ref()));
    let twins = same_projects(&question.projects, away.known(), home.known());
    let choices = shell.checks.code.of(&subject.about());
    Some(code_start::see(
        away.client.as_ref(),
        home.client.as_ref(),
        &question,
        twins,
        &choices,
    ))
}

/// Changes what the human chose for this launch.
pub(super) fn choose(
    shell: &mut Shell,
    subject: &Subject,
    change: impl FnOnce(&mut Choices),
    cx: &mut Context<Shell>,
) {
    shell.checks.code.change(subject.about(), change);
    cx.notify();
}

/// A launch that may be asked for.
pub struct Start {
    pub end: Option<LaunchEnd>,
    departure: Departure,
    question: Option<CodeQuestion>,
    here: Arc<dyn ServiceClient>,
}

impl Start {
    /// The commits the run starts from.
    pub fn code(&self) -> Vec<CodeStart> {
        self.departure.code.clone()
    }

    /// This computer puts online what the human chose to send, then `launch` runs on the machine
    /// of the task. Waits.
    pub fn leave<T>(
        &self,
        there: &dyn ServiceClient,
        launch: impl FnOnce() -> ClientResult<T>,
    ) -> ClientResult<T> {
        match &self.question {
            Some(question) => {
                let here = self.here.as_ref();
                self.departure.leave(here, there, question, launch)
            }
            None => launch(),
        }
    }
}

/// `None`: a step cannot succeed, or the human has something to choose first. What is under the
/// form says it.
pub fn may_start(shell: &Shell, subject: Option<&Subject>) -> Option<Start> {
    let gate = subject.map_or(Gate::Open(None), |subject| check(shell, subject).1);
    with_gate(shell, subject, gate)
}

pub(super) fn with_gate(shell: &Shell, subject: Option<&Subject>, gate: Gate) -> Option<Start> {
    let Gate::Open(end) = gate else {
        return None;
    };
    let departure = match subject.and_then(|subject| seen(shell, subject)) {
        None | Some(Seen::Unsaid) => Departure::default(),
        Some(Seen::Asking | Seen::Failed(_)) => return None,
        Some(Seen::Known(plan)) => plan.departure()?,
    };
    Some(Start {
        end,
        departure,
        question: subject.and_then(Subject::code_question),
        here: Arc::clone(&shell.store.client),
    })
}
