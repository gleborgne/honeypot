//! The review by an agent and the model of each role in the demo: one task ([`MockAgentReview`])
//! with a review in the state each mockup shows. What the service refuses is refused here too, for
//! every task of the demo.

use std::collections::{BTreeSet, HashMap};

use honeypot_core::agent_review::{
    AgentReview, AgentReviewState, HandledRemark, Remark, RemarkOutcome, RemarkPlace,
    RemarkSeverity, ReviewCost, ReviewFailure, ReviewOpinion, ReviewReader, ReviewScope,
    ReviewedCriterion,
};
use honeypot_core::event::PlaceLines;
use honeypot_core::roles::{
    FallbackReason, RoleFallback, RoleModel, RoleModels, TeamRole, recommended,
};
use honeypot_core::{
    ExecutionId, ExecutionStatus, HarnessKind, ProjectId, RequestId, StepId, TaskId,
};
use jiff::Timestamp;

use super::sample::activity;
use super::{MockClient, State, exec_id, mock_ago, task};
use crate::agent_review::{
    AgentReviewClient, FilesToReview, FixSent, RemarkAction, RemarksDecided, ReviewAtLaunch,
    ReviewModel, ReviewOffer, ReviewStart, Reviewer,
};
use crate::points::{NewPoint, PointsClient};
use crate::roles::{RoleView, RolesClient, RolesView};
use crate::*;

pub(super) const TASK: &str = "t-intervenants";
const TITLE: &str = "Page des intervenants";
const REQUEST: &str = "req-intervenants";
const REPO: &str = "inwink-front";
const FILES: FilesToReview = FilesToReview {
    all: 12,
    last_batch: Some(4),
};
const CRITERIA: [&str; 2] = [
    "La page montre tous les intervenants",
    "La recherche marche par nom et par société",
];

/// The mockups of a review by an agent, and what they do not show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MockAgentReview {
    /// The work waits for the human: a review can start. `equipe-relire`
    Ask,
    /// The reviewer reads for three minutes. `equipe-revue-cours`
    Running,
    /// Three remarks, one of them grave. `equipe-avis`, `equipe-avis-1920`
    Done,
    /// The reviewer stopped before its answer. `equipe-revue-echec`
    Failed,
    /// Done, without any remark.
    Nothing,
    /// The remarks 1 and 2 were fixed: their points are back, to check. The 3 was set aside.
    Handled,
    /// The model chosen for the reviewer has no quota left, and no price is known.
    Fallback,
    /// The small jobs have their own model. `reglages-equipe`
    Roles,
}

impl MockAgentReview {
    pub fn of_screen(name: &str) -> Option<Self> {
        Some(match name {
            "agent-review-ask" => Self::Ask,
            "agent-review-running" => Self::Running,
            "agent-review-done" => Self::Done,
            "agent-review-failed" => Self::Failed,
            "agent-review-nothing" => Self::Nothing,
            "agent-review-handled" => Self::Handled,
            "agent-review-fallback" => Self::Fallback,
            "settings-roles" => Self::Roles,
            _ => return None,
        })
    }
}

/// The reviews of the demo and what the human chose for them.
#[derive(Default)]
pub(super) struct Demo {
    reviews: HashMap<TaskId, AgentReview>,
    /// Projects whose last launch asked for one.
    at_launch: BTreeSet<ProjectId>,
    roles: RoleModels,
    /// The harness that has nothing left.
    empty: Option<HarnessKind>,
    /// No past review: no price.
    without_cost: bool,
    started: u32,
}

fn model(harness: HarnessKind, name: &str) -> RoleModel {
    RoleModel {
        harness,
        model: Some(name.into()),
        effort: None,
    }
}

/// What the agents of the demo run on.
fn models() -> Vec<RoleModel> {
    vec![
        model(HarnessKind::Claude, "opus"),
        model(HarnessKind::Claude, "sonnet"),
        model(HarnessKind::Claude, "haiku"),
        model(HarnessKind::Codex, "gpt-5"),
    ]
}

fn refused(code: &str) -> ClientError {
    ClientError::Api {
        code: code.into(),
        message: "demo".into(),
    }
}

impl Demo {
    pub(super) fn of(&self, task: &TaskId) -> Option<&AgentReview> {
        self.reviews.get(task)
    }

    /// Refuses what was said of another review than the one of the task.
    fn is_still(&self, task: &TaskId, shown: &ExecutionId) -> ClientResult<()> {
        match self.of(task) {
            Some(review) if review.execution != *shown => Err(refused("review_changed")),
            _ => Ok(()),
        }
    }

    /// The launch window said yes or no.
    pub(super) fn at_launch(&mut self, project: &ProjectId, on: Option<bool>) {
        match on {
            Some(true) => self.at_launch.insert(project.clone()),
            Some(false) => self.at_launch.remove(project),
            None => false,
        };
    }

    /// The work moves again: what the reviewer reads is no longer true.
    pub(super) fn stop(&mut self, task: &TaskId) {
        let review = self.reviews.get_mut(task);
        if let Some(review) = review.filter(|r| r.is_running()) {
            review.state = AgentReviewState::Stopped;
            for reader in &mut review.readers {
                reader.state = AgentReviewState::Stopped;
            }
            review.ended_at = Some(Timestamp::now());
        }
    }

    fn fallback(&self, role: TeamRole) -> Option<RoleFallback> {
        let wanted = self.roles.get(role)?;
        (Some(wanted.harness) == self.empty).then(|| RoleFallback {
            role,
            wanted: wanted.clone(),
            reason: FallbackReason::NoQuota,
        })
    }

    fn cost(&self, model: &RoleModel) -> Option<ReviewCost> {
        // Six reviews with Opus; the others were never tried three times.
        let known = !self.without_cost && model.model.as_deref() == Some("opus");
        known.then_some(ReviewCost {
            low: 40_000,
            high: 90_000,
            samples: 6,
        })
    }

    fn who(&self) -> Reviewer {
        let fallback = self.fallback(TeamRole::Reviewer);
        let choice = self.roles.reviewer.clone();
        let choice = choice.filter(|_| fallback.is_none());
        let reviewer = choice.unwrap_or_else(|| model(HarnessKind::Claude, "opus"));
        Reviewer {
            cost: self.cost(&reviewer),
            reviewer: Some(reviewer),
            fallback,
        }
    }

    fn roles(&self) -> RolesView {
        let view = |role| RoleView {
            role,
            choice: self.roles.get(role).cloned(),
            fallback: self.fallback(role),
            recommended: recommended(role, HarnessKind::Claude)
                .map(|name| model(HarnessKind::Claude, name)),
        };
        RolesView {
            roles: TeamRole::ALL.map(view).into(),
            models: models(),
        }
    }
}

/// `(severity, title, text, path, line)`
type Row = (
    RemarkSeverity,
    &'static str,
    &'static str,
    &'static str,
    u32,
);

const REMARKS: [Row; 3] = [
    (
        RemarkSeverity::Grave,
        "La recherche oublie les accents",
        "« Hélène » ne sort pas quand on tape « helene ».",
        "src/search.ts",
        31,
    ),
    (
        RemarkSeverity::Medium,
        "La liste clignote pendant la recherche",
        "La page se vide avant d'afficher le résultat.",
        "src/Speakers.tsx",
        88,
    ),
    (
        RemarkSeverity::Light,
        "Un texte n'est pas traduit",
        "« No result » reste en anglais.",
        "src/Speakers.tsx",
        102,
    ),
];

fn remarks() -> Vec<Remark> {
    let remark = |(id, (severity, title, text, path, line)): (u32, Row)| Remark {
        id,
        severity,
        title: title.into(),
        text: text.into(),
        place: Some(RemarkPlace {
            repo: Some(REPO.into()),
            path: path.into(),
            lines: Some(PlaceLines {
                start: line,
                end: line,
            }),
        }),
        criterion: (id == 1).then_some(2),
        point: None,
        by: None,
    };
    (1..).zip(REMARKS).map(remark).collect()
}

fn reader(execution: ExecutionId, agent: RoleModel) -> ReviewReader {
    ReviewReader {
        execution,
        agent,
        state: AgentReviewState::Running,
        opinion: None,
        summary: None,
    }
}

/// A review of `task` that starts at `started_at`.
fn running(
    execution: ExecutionId,
    (task, project): (&TaskId, &ProjectId),
    request: Option<RequestId>,
    started_at: Timestamp,
    who: Reviewer,
) -> AgentReview {
    let agent = who
        .reviewer
        .unwrap_or_else(|| model(HarnessKind::Claude, "opus"));
    AgentReview {
        readers: vec![reader(execution.clone(), agent.clone())],
        instructions: None,
        execution,
        project: project.clone(),
        reviewed: exec_id(task.as_str()),
        request,
        state: AgentReviewState::Running,
        scope: ReviewScope::All,
        started_at,
        ended_at: None,
        agent,
        fallback: who.fallback,
        automatic: false,
        opinion: None,
        summary: None,
        criteria: Vec::new(),
        remarks: Vec::new(),
        handled: Vec::new(),
    }
}

/// The review of the story, `None` when nobody asked for one.
fn review_of(case: MockAgentReview, demo: &Demo) -> Option<AgentReview> {
    use MockAgentReview as C;
    let minutes = |n: i64| mock_ago(n * 60);
    // Started, and ended, minutes ago.
    let (started, ended) = match case {
        C::Ask | C::Roles | C::Fallback => return None,
        C::Running => (3, None),
        C::Failed => (4, Some(2)),
        C::Nothing => (7, Some(2)),
        C::Done => (8, Some(2)),
        C::Handled => (40, Some(34)),
    };
    let mut review = running(
        ExecutionId::from("exec-revue-intervenants"),
        (&TaskId::from(TASK), &ProjectId::from(REPO)),
        Some(RequestId::from(REQUEST)),
        minutes(started),
        demo.who(),
    );
    review.ended_at = ended.map(minutes);
    if case == C::Running {
        return Some(review);
    }
    if case == C::Failed {
        review.state = AgentReviewState::Failed {
            reason: ReviewFailure::NoVerdict,
        };
        review.readers[0].state = review.state.clone();
        return Some(review);
    }
    let found = case != C::Nothing;
    review.state = AgentReviewState::Done;
    review.opinion = Some(match found {
        true => ReviewOpinion::ChangesRequested,
        false => ReviewOpinion::Approved,
    });
    review.summary = Some(match found {
        true => "La demande est couverte. Trois remarques, dont une grave.".into(),
        false => "La demande est couverte.".into(),
    });
    review.criteria = (1..)
        .zip(CRITERIA)
        .map(|(id, _)| ReviewedCriterion {
            id,
            passed: !found || id == 1,
            note: (found && id == 2).then(|| "Les accents l'arrêtent.".into()),
        })
        .collect();
    if found {
        review.remarks = remarks();
    }
    let reader = &mut review.readers[0];
    reader.state = review.state.clone();
    reader.opinion = review.opinion;
    reader.summary.clone_from(&review.summary);
    Some(review)
}

impl State {
    /// The review of the human that waits on a work.
    fn gate_of(&self, run: &ExecutionId) -> Option<RequestId> {
        let mut all = self.decisions.iter();
        let gate = all.find(|d| {
            d.execution == *run && matches!(d.body, crate::DecisionBody::DiffReview { .. })
        });
        gate.map(|d| d.id.clone())
    }

    /// Why no review may start on `task` now.
    fn review_refused(&self, task: &TaskId) -> ClientResult<Option<&'static str>> {
        use ExecutionStatus as S;
        let (card, closed) = self.card(task)?;
        let review = self.agent_review.of(task);
        Ok(match card.status {
            _ if closed.is_some() => Some("task_closed"),
            _ if review.is_some_and(AgentReview::is_running) => Some("review_running"),
            Some(S::Queued | S::Running | S::WaitingAnswer) => Some("agent_working"),
            None => Some("nothing_to_review"),
            Some(_) => None,
        })
    }
}

impl MockClient {
    /// A demo with the task of a review by an agent, in the state of a mockup.
    pub fn with_agent_review(self, case: MockAgentReview) -> Self {
        let id = TaskId::from(TASK);
        {
            let mut state = self.lock();
            let demo = &mut state.agent_review;
            match case {
                MockAgentReview::Roles => {
                    demo.roles.small_jobs = Some(model(HarnessKind::Claude, "haiku"));
                }
                MockAgentReview::Fallback => {
                    demo.roles.reviewer = Some(model(HarnessKind::Codex, "gpt-5"));
                    demo.empty = Some(HarnessKind::Codex);
                    demo.without_cost = true;
                }
                _ => {}
            }
            if let Some(review) = review_of(case, demo) {
                demo.reviews.insert(id.clone(), review);
            }
            state.add_reviewed_task(&id);
        }
        if case == MockAgentReview::Handled {
            self.handle_the_story(&id).expect("the demo task");
        }
        self
    }

    /// A demo whose review failed on `agent`.
    pub fn with_failed_review_on(self, agent: RoleModel) -> Self {
        let mock = self.with_agent_review(MockAgentReview::Failed);
        for review in mock.lock().agent_review.reviews.values_mut() {
            review.agent = agent.clone();
            review.readers[0].agent = agent.clone();
        }
        mock
    }

    /// The remarks 1 and 2 went to the agent and came back; the 3 was set aside.
    fn handle_the_story(&self, task: &TaskId) -> ClientResult<()> {
        let sent = self.points_from(task, &[1, 2])?;
        if let Some(points) = self.lock().points.get_mut(task) {
            points.answered(&sent, &exec_id(task.as_str()));
        }
        let reason = Some("Traduit avec le lot des textes.".into());
        let review = self.review_now(task)?.execution;
        self.decide_remarks(task, &review, &[3], &RemarkAction::Dismiss { reason })?;
        Ok(())
    }

    /// Each remark becomes a point of the human.
    fn points_from(&self, task: &TaskId, remarks: &[u32]) -> ClientResult<Vec<u64>> {
        let found = self.open_remarks(task, remarks)?;
        let mut points = Vec::new();
        for remark in found {
            let (text, place) = remark.as_point();
            let new = NewPoint {
                text,
                place,
                ..NewPoint::default()
            };
            let point = self.new_point(task, &new)?.id;
            points.push(point);
            self.handled(task, remark.id, RemarkOutcome::Point { point });
        }
        Ok(points)
    }

    /// The remarks `ids`, that nobody decided of yet.
    fn open_remarks(&self, task: &TaskId, ids: &[u32]) -> ClientResult<Vec<Remark>> {
        let state = self.lock();
        let review = state.agent_review.of(task);
        let review = review.ok_or_else(|| refused("no_review"))?;
        let once: BTreeSet<&u32> = ids.iter().collect();
        let remarks: Option<Vec<Remark>> =
            ids.iter().map(|id| review.remark(*id).cloned()).collect();
        let remarks = remarks.filter(|_| !ids.is_empty() && once.len() == ids.len());
        let remarks = remarks.ok_or_else(|| refused("invalid_remarks"))?;
        match ids.iter().any(|id| review.outcome_of(*id).is_some()) {
            true => Err(refused("remarks_handled")),
            false => Ok(remarks),
        }
    }

    fn handled(&self, task: &TaskId, id: u32, outcome: RemarkOutcome) {
        let mut state = self.lock();
        if let Some(review) = state.agent_review.reviews.get_mut(task) {
            let at = Timestamp::now();
            review.handled.push(HandledRemark { id, at, outcome });
        }
        state.changed();
    }

    fn review_now(&self, task: &TaskId) -> ClientResult<AgentReview> {
        let state = self.lock();
        let review = state.agent_review.of(task).cloned();
        review.ok_or_else(|| refused("no_review"))
    }

    /// The points leave the way they always do.
    fn send_to_fix(
        &self,
        task: &TaskId,
        reviewed: &ExecutionId,
        points: &[u64],
    ) -> ClientResult<(FixSent, Option<ExecutionId>)> {
        let gate = self.lock().gate_of(reviewed);
        if let Some(gate) = gate {
            let words = ReviewWords::default();
            self.review_points(task, &gate, points, "", words)?;
            return Ok((FixSent::Review, Some(reviewed.clone())));
        }
        if self.points_route(task)?.is_some() {
            self.send_points(task, points, None)?;
            return Ok((FixSent::Agent, None));
        }
        let orchestration = self.lock().card(task)?.0.orchestration.clone();
        let options = LaunchOptions {
            orchestration,
            points: points.to_vec(),
            ..LaunchOptions::default()
        };
        let run = self.start_execution(task, options)?;
        Ok((FixSent::Launch, Some(run)))
    }
}

impl State {
    /// The task of the story, whose work waits for the human.
    fn add_reviewed_task(&mut self, id: &TaskId) {
        let status = Some(ExecutionStatus::WaitingReview);
        let mut card = task(
            TASK,
            REPO,
            TITLE,
            "feature-standard",
            status,
            5,
            Some(6),
            vec![],
        );
        card.activity = activity(6, 9, 9 * 60, 72);
        card.activity.execution = Some(exec_id(TASK));
        self.tasks.insert(0, card);
        let logbook = super::logbook::reviewed(TASK);
        self.logbooks.insert(id.clone(), logbook);
        let description = "Ajoute une page qui montre les intervenants, avec une recherche.";
        let criteria = CRITERIA.map(str::to_owned).to_vec();
        self.details
            .insert(id.clone(), (description.into(), criteria));
        let decision = Decision {
            id: RequestId::from(REQUEST),
            execution: exec_id(TASK),
            task: id.clone(),
            task_title: TITLE.into(),
            project: REPO.into(),
            project_name: "Inwink Front".into(),
            step: StepId::from("relecture-humaine"),
            minutes_ago: 9,
            asked_at: None,
            body: DecisionBody::DiffReview {
                summary:
                    "La page montre les intervenants. La recherche marche par nom et par société."
                        .into(),
                files: 12,
                last_step: true,
                unchanged: false,
                verdict: None,
            },
            overdue: false,
            concierge_until: None,
            agent_at_work: false,
        };
        self.decisions.insert(0, decision);
    }
}

impl AgentReviewClient for MockClient {
    fn review_offer(&self, task: &TaskId) -> ClientResult<Option<ReviewOffer>> {
        let state = self.lock();
        let refused = state.review_refused(task)?;
        let demo = &state.agent_review;
        let has_code = refused.is_none_or(|code| code == "review_running");
        let models = models().into_iter().map(|model| ReviewModel {
            recommended: model.model.as_deref() == Some("opus"),
            cost: demo.cost(&model),
            model,
        });
        Ok(Some(ReviewOffer {
            refused: refused.map(str::to_owned),
            reviewed: has_code.then(|| exec_id(task.as_str())),
            files: if has_code {
                FILES
            } else {
                FilesToReview::default()
            },
            who: demo.who(),
            models: models.collect(),
        }))
    }

    fn review_at_launch(&self, project: &ProjectId) -> ClientResult<Option<ReviewAtLaunch>> {
        let state = self.lock();
        let demo = &state.agent_review;
        Ok(Some(ReviewAtLaunch {
            on: demo.at_launch.contains(project),
            who: demo.who(),
        }))
    }

    fn review_cost(
        &self,
        task: &TaskId,
        model: Option<&RoleModel>,
    ) -> ClientResult<Option<ReviewCost>> {
        let state = self.lock();
        state.card(task)?;
        let demo = &state.agent_review;
        Ok(match model {
            Some(model) => demo.cost(model),
            None => demo.who().cost,
        })
    }

    fn start_agent_review(&self, task: &TaskId, start: &ReviewStart) -> ClientResult<AgentReview> {
        let mut state = self.lock();
        if let Some(code) = state.review_refused(task)? {
            return Err(refused(code));
        }
        let project = state.card(task)?.0.project.clone();
        let gate = state.gate_of(&exec_id(task.as_str()));
        let mut who = state.agent_review.who();
        let empty = state.agent_review.empty;
        if (start.readers.iter()).any(|model| empty == Some(model.harness)) {
            return Err(refused("no_reviewer"));
        }
        if let Some(model) = start.readers.first() {
            who.reviewer = Some(model.clone());
            who.fallback = None;
        }
        state.agent_review.started += 1;
        let run = format!("exec-revue-{}", state.agent_review.started);
        let now = Timestamp::now();
        let others = (1..).zip(start.readers.iter().skip(1));
        let others = others.map(|(n, model)| reader(format!("{run}-{n}").into(), model.clone()));
        let others: Vec<ReviewReader> = others.collect();
        let mut review = AgentReview {
            scope: start.scope,
            instructions: start.instructions.clone(),
            ..running(run.into(), (task, &project), gate, now, who)
        };
        review.readers.extend(others);
        let reviews = &mut state.agent_review.reviews;
        reviews.insert(task.clone(), review.clone());
        state.changed();
        Ok(review)
    }

    fn stop_agent_review(&self, task: &TaskId, review: &ExecutionId) -> ClientResult<AgentReview> {
        {
            let mut state = self.lock();
            state.card(task)?;
            state.agent_review.is_still(task, review)?;
            let review = state.agent_review.of(task);
            if !review.is_some_and(AgentReview::is_running) {
                return Err(refused("no_review_running"));
            }
            state.agent_review.stop(task);
            state.changed();
        }
        self.review_now(task)
    }

    fn decide_remarks(
        &self,
        task: &TaskId,
        review: &ExecutionId,
        remarks: &[u32],
        action: &RemarkAction,
    ) -> ClientResult<RemarksDecided> {
        {
            let state = self.lock();
            state.card(task)?;
            state.agent_review.is_still(task, review)?;
        }
        let (mut points, mut sent, mut execution) = (Vec::new(), None, None);
        if let RemarkAction::Dismiss { reason } = action {
            self.open_remarks(task, remarks)?;
            let reason = reason.as_deref().map(str::trim).filter(|r| !r.is_empty());
            let reason = reason.map(str::to_owned);
            for id in remarks {
                let reason = reason.clone();
                self.handled(task, *id, RemarkOutcome::Dismissed { reason });
            }
        } else {
            points = self.points_from(task, remarks)?;
        }
        if *action == RemarkAction::Fix {
            let reviewed = self.review_now(task)?.reviewed;
            let (how, run) = self.send_to_fix(task, &reviewed, &points)?;
            (sent, execution) = (Some(how), run);
        }
        Ok(RemarksDecided {
            review: self.review_now(task)?,
            points,
            sent,
            execution,
        })
    }
}

impl RolesClient for MockClient {
    fn roles(&self) -> ClientResult<Option<RolesView>> {
        Ok(Some(self.lock().agent_review.roles()))
    }

    fn choose_role(&self, role: TeamRole, model: Option<&RoleModel>) -> ClientResult<RolesView> {
        if model.is_some_and(|model| !model.suits(role)) {
            return Err(refused("invalid_role_model"));
        }
        let mut state = self.lock();
        state.agent_review.roles.set(role, model.cloned());
        state.changed();
        Ok(state.agent_review.roles())
    }
}

pub(super) mod code;
#[cfg(test)]
mod tests;
