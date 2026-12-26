//! The requests a team makes, in the lists of tasks: "Service failed. What next?".
//!
//! The inbox carries them like any other one, with the words of the engine. They are recognised
//! by those words, in each language: a run asks in the language of the service.

use honeypot_client::board::BoardTask;
use honeypot_client::{Decision, DecisionBody};
use honeypot_core::team_view::TeamProposal;
use honeypot_core::{ExecutionStatus, RequestId};
use honeypot_i18n::{supported_locales, tr, translate_in, trf, trn};

/// What a team asks the human.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TeamAsk {
    /// An agent failed: its name, and why.
    AgentDown {
        name: String,
        reason: String,
    },
    SupervisorDown {
        reason: String,
    },
    /// Two versions of a file.
    Versions {
        path: String,
    },
}

impl TeamAsk {
    /// The line of a task in a list.
    pub fn sentence(&self) -> String {
        match self {
            Self::AgentDown { name, .. } => {
                trf("ui.team.ask.agent_down", &[("name", name.clone())])
            }
            Self::SupervisorDown { .. } => tr("ui.team.ask.supervisor_down"),
            Self::Versions { .. } => tr("ui.team.ask.versions"),
        }
    }
}

/// How many agents the plan of this task offers, while the task waits for the answer. The offer
/// takes the place of the review of the plan: the human answers one question.
pub fn offered(task: &BoardTask) -> Option<u32> {
    let waits = task.status == Some(ExecutionStatus::WaitingReview);
    task.glance.team_offered.filter(|_| waits)
}

/// The offer is a card of the usual page of this task: nothing runs there and nothing waits for the
/// human, so the plan is not reviewed any more, and only its page says it can be shared out.
/// `proposal`: what the service offers now.
pub fn is_offered_beside(task: &BoardTask, proposal: Option<&TeamProposal>) -> bool {
    let idle = matches!(
        task.status,
        Some(
            ExecutionStatus::Succeeded
                | ExecutionStatus::Failed
                | ExecutionStatus::Cancelled
                | ExecutionStatus::Interrupted
        )
    );
    proposal.is_some() && idle && task.closed_at.is_none()
}

/// What has the dark button of the page of a task: there is only one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Leads {
    /// The head, with the likely next move of the run.
    Head,
    /// What the human is asked. The head then says that it goes on without the answer.
    Asked,
    /// The offer of a team, which holds nothing: the head keeps its words, not its dark button.
    Offer,
}

/// `asks`: something on the page asks first. `offered`: see `is_offered_beside`.
pub fn what_leads(asks: bool, offered: bool) -> Leads {
    match (asks, offered) {
        (true, _) => Leads::Asked,
        (false, true) => Leads::Offer,
        (false, false) => Leads::Head,
    }
}

/// Under this height of the window, what is said under the parts of an offer scrolls with them:
/// its title and its buttons leave room for the parts.
const LOW_WINDOW: f32 = 900.;

/// The words under the parts of the offer stay in sight with the buttons.
pub fn offer_notes_stay(window_height: f32) -> bool {
    window_height >= LOW_WINDOW
}

/// The offer is the answer to this request: the review of the plan the team is offered for. It is
/// a review like any other one in the inbox, so that only the offer can name it.
pub fn is_plan_gate(proposal: &TeamProposal, request: &RequestId) -> bool {
    proposal.request.as_ref() == Some(request)
}

/// "Start 3 agents?": the line of a task whose plan can be shared out.
pub fn offer_sentence(agents: u32) -> String {
    trn("ui.team.offer.ask_short", agents)
}

/// The line of a task for this request, when it is about a team. It is answered in the task,
/// where each choice says what it does.
pub fn team_sentence(task: &BoardTask, decision: &Decision) -> Option<String> {
    let offer = offered(task).map(offer_sentence);
    offer.or_else(|| team_ask(&decision.body).map(|ask| ask.sentence()))
}

/// `None`: the request is not about a team.
pub fn team_ask(body: &DecisionBody) -> Option<TeamAsk> {
    match body {
        DecisionBody::StepFailure {
            agent: Some(_),
            error,
        } => {
            // First: an agent could be called "The supervisor".
            if let Some([reason]) = read("engine.human.supervisor_failed", ["reason"], error) {
                return Some(TeamAsk::SupervisorDown { reason });
            }
            let words = ["agent", "reason"];
            let [name, reason] = read("engine.human.agent_failed", words, error)?;
            Some(TeamAsk::AgentDown { name, reason })
        }
        DecisionBody::Question { text, .. } => {
            versions_path(text).map(|path| TeamAsk::Versions { path })
        }
        _ => None,
    }
}

/// The file whose two versions the human is asked to choose from in these words.
pub(crate) fn versions_path(text: &str) -> Option<String> {
    let [path] = read("engine.human.versions", ["path"], text)?;
    Some(path)
}

/// The parts of `text` that stand for `names` in the sentence `key`, in the order of `names`,
/// which is the one of every language.
fn read<const N: usize>(key: &str, names: [&str; N], text: &str) -> Option<[String; N]> {
    // A character no sentence holds.
    const HOLE: char = '\u{1}';
    let holes = names.map(|name| (name, HOLE.to_string()));
    supported_locales().iter().find_map(|locale| {
        let model = translate_in(locale, key, &holes);
        let mut rest = text.trim();
        let mut found: Vec<String> = Vec::new();
        let mut fixed = model.split(HOLE);
        rest = rest.strip_prefix(fixed.next()?)?;
        for word in fixed {
            // The last hole goes to the end.
            let end = match word {
                "" => rest.len(),
                word => rest.find(word)?,
            };
            found.push(rest[..end].trim().to_owned());
            rest = &rest[end + word.len()..];
        }
        let whole = rest.is_empty() && found.iter().all(|part| !part.is_empty());
        whole.then(|| found.try_into().ok()).flatten()
    })
}
