//! What the screens show of a team: the one HoneyPot offers for a plan, the one at work, and two
//! versions of a file to compare. The service answers it and the clients read it back.

use std::collections::BTreeMap;

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::event::team::{TeamChoice, VersionChoice};
use crate::event::{EventEnvelope, ExecutionEvent};
use crate::projection::{
    AgentDown, AgentTrack, ExecutionState, HandBackRecord, LaneSpan, PendingKind, SharedCopy,
    VersionsRecord, team_lanes,
};
use crate::roles::RoleFallback;
use crate::team_plan::TeamPart;
use crate::{
    AgentRole, AgentRunStatus, DocumentRecord, ExecutionId, ExecutionStatus, HarnessKind,
    HumanRequestKind, ItemStatus, RequestId,
};

#[cfg(test)]
mod tests;

/// A profile and what it runs on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamAgent {
    pub profile: String,
    /// `None`: not started yet, and its profile is gone.
    pub harness: Option<HarnessKind>,
    /// `None`: the default one of the harness.
    pub model: Option<String>,
}

/// The team HoneyPot offers for a plan. Nothing starts without the human's yes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamProposal {
    /// The plan and its version: the answer counts for them only.
    pub document: String,
    pub version: u32,
    /// The review of the plan, which this answer settles. `None`: the run that wrote it is over.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request: Option<RequestId>,
    pub title: String,
    pub supervisor: TeamAgent,
    pub parts: Vec<ProposedPart>,
    /// The roles that do not run on what the human chose, and why.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fallbacks: Vec<RoleFallback>,
    /// `None`: unknown, nothing of the same kind was done yet.
    pub cost: Option<TokenRange>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProposedPart {
    #[serde(flatten)]
    pub part: TeamPart,
    pub agent: TeamAgent,
}

/// What similar work used.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TokenRange {
    pub low: u64,
    pub high: u64,
}

/// The agents of one run, from its start to now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamView {
    pub execution: ExecutionId,
    /// HoneyPot created the agents from a plan: the human decides when one of them fails.
    pub planned: bool,
    /// The team did its work: the run is over, or waits for the human to read it.
    pub over: bool,
    pub started_at: Option<Timestamp>,
    pub now: Timestamp,
    /// Running id of the agent that leads the others now.
    pub supervisor: Option<String>,
    /// The human goes on without the supervisor: HoneyPot unites the work.
    pub without_supervisor: bool,
    /// In the order they were created.
    pub agents: Vec<TeamMember>,
    pub shared: Vec<SharedFile>,
    /// The files with two versions, oldest first.
    pub versions: Vec<VersionsToSettle>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamMember {
    pub id: String,
    /// What the human calls it.
    pub label: Option<String>,
    pub agent: TeamAgent,
    pub leads: bool,
    pub parent: Option<String>,
    pub worktree: Option<String>,
    pub status: AgentRunStatus,
    /// Its items of the plans: finished, and all of them. 0 of 0 when it has none.
    pub done: u32,
    pub total: u32,
    /// What it does: its item under way, else the step it reported.
    pub current: Option<String>,
    pub spans: Vec<LaneSpan>,
    pub hand_back: Option<HandBackRecord>,
    pub down: Option<MemberDown>,
}

/// An agent that failed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemberDown {
    #[serde(flatten)]
    pub what: AgentDown,
    /// What the human can choose now; empty once chosen, or when nobody waits for them.
    pub choices: Vec<TeamChoice>,
    /// The request a choice answers.
    pub request: Option<RequestId>,
    /// How many of its items are not finished.
    pub remaining: u32,
}

/// A file several agents write.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SharedFile {
    #[serde(flatten)]
    pub file: SharedCopy,
    /// Their versions are one file now.
    pub united: bool,
}

/// Two versions of a file Git cannot unite.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VersionsToSettle {
    pub request: RequestId,
    pub repo: String,
    pub path: String,
    /// Who wrote each one; `None`: what the run already has.
    pub left: Option<String>,
    pub right: Option<String>,
    pub alone: bool,
    pub found_at: Timestamp,
    /// The human can choose now.
    pub open: bool,
    pub choice: Option<VersionChoice>,
    pub chosen_at: Option<Timestamp>,
}

/// Both versions of a file, side by side.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VersionsView {
    pub execution: ExecutionId,
    pub repo: String,
    pub path: String,
    /// `None`: nothing to settle, the two copies are only read.
    pub request: Option<RequestId>,
    pub left: VersionSide,
    pub right: VersionSide,
    /// The human can keep one of the two now.
    pub can_choose: bool,
    /// They can say what to keep: a supervisor reads it.
    pub can_say: bool,
    /// They can unite the file themselves.
    pub can_unite: bool,
    pub choice: Option<VersionChoice>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct VersionSide {
    /// Running id of its author; `None`: what the run already has.
    pub agent: Option<String>,
    pub label: Option<String>,
    /// The first line its author wrote when it handed its work back.
    pub said: Option<String>,
    /// `None`: this side has no such file, or it is not text.
    pub text: Option<String>,
    /// The lines of `text` the version both come from does not have.
    #[serde(default)]
    pub added: Vec<LineRange>,
    /// It holds something else than text.
    pub binary: bool,
    /// Too long to be sent whole.
    pub cut: bool,
}

/// Lines of a text, from 1, the last one included.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct LineRange {
    pub from: u32,
    pub to: u32,
}

/// What the human does of two versions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum VersionAction {
    Left,
    Right,
    /// What the supervisor must keep.
    Say {
        text: String,
    },
    /// Write a file with both versions marked, for the human to unite.
    Unite,
    /// They united it: refused while marks remain.
    United,
}

/// The file with both versions marked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MarkedFile {
    pub file: std::path::PathBuf,
}

/// What a profile runs on, as the run was configured.
pub type Profiles<'a> = dyn Fn(&str) -> Option<TeamAgent> + 'a;

impl TeamView {
    /// The team of a run; `None` while one agent works alone. `documents`: those of the task.
    pub fn of(
        execution: &ExecutionId,
        events: &[EventEnvelope<ExecutionEvent>],
        state: &ExecutionState,
        documents: &BTreeMap<String, DocumentRecord>,
        profiles: &Profiles<'_>,
        now: Timestamp,
    ) -> Option<Self> {
        if state.agents.len() < 2 {
            return None;
        }
        let supervisor = leader(state);
        let planned = is_planned(state);
        let models = models(events, planned, profiles);
        let agents = team_lanes(events)
            .into_iter()
            .filter_map(|lane| {
                let track = state.agents.get(&lane.agent)?;
                let items = Items::of(execution, &lane.agent, documents);
                let known = profiles(&track.name);
                let agent = TeamAgent {
                    profile: track.name.clone(),
                    harness: track
                        .harness
                        .or_else(|| known.as_ref().and_then(|k| k.harness)),
                    model: match models.get(&*lane.agent) {
                        Some(model) => model.map(str::to_owned),
                        None => known.and_then(|k| k.model),
                    },
                };
                Some(TeamMember {
                    label: track.label.clone(),
                    agent,
                    leads: supervisor == Some(&*lane.agent),
                    parent: track.parent.clone(),
                    worktree: track.worktree.clone(),
                    status: track.status,
                    done: items.done,
                    total: items.total,
                    current: current(track, &items),
                    spans: lane.spans,
                    hand_back: state.team.hand_backs.get(&lane.agent).cloned(),
                    down: down(state, &lane.agent, &items),
                    id: lane.agent,
                })
            })
            .collect();
        Some(Self {
            execution: execution.clone(),
            planned,
            over: matches!(
                state.status(),
                ExecutionStatus::Succeeded
                    | ExecutionStatus::Failed
                    | ExecutionStatus::Cancelled
                    | ExecutionStatus::WaitingReview
            ),
            started_at: state.started_at,
            now,
            supervisor: supervisor.map(str::to_owned),
            without_supervisor: supervisor.is_some_and(|s| {
                let down = state.team.down.get(s);
                down.is_some_and(|d| d.choice == Some(TeamChoice::WithoutIt))
            }),
            agents,
            shared: state
                .team
                .shared
                .iter()
                .map(|file| SharedFile {
                    united: state.is_united(file),
                    file: file.clone(),
                })
                .collect(),
            versions: state
                .team
                .versions
                .iter()
                .map(|v| VersionsToSettle::of(state, v))
                .collect(),
        })
    }
}

impl VersionsToSettle {
    fn of(state: &ExecutionState, record: &VersionsRecord) -> Self {
        let v = &record.versions;
        Self {
            request: v.request.clone(),
            repo: v.repo.clone(),
            path: v.path.clone(),
            left: v.left.agent.clone(),
            right: v.right.agent.clone(),
            alone: v.alone,
            found_at: record.found_at,
            open: is_open(state, record),
            choice: record.choice.clone(),
            chosen_at: record.chosen_at,
        }
    }
}

/// The human started this team from a plan.
fn is_planned(state: &ExecutionState) -> bool {
    let steps = state.resolved_config["root"]["steps"].as_array();
    steps.is_some_and(|steps| {
        let seats = |step: &serde_json::Value| step["seats"].as_array().map_or(0, Vec::len);
        steps.iter().any(|step| seats(step) > 0)
    })
}

/// The last agent that leads others.
pub fn leader(state: &ExecutionState) -> Option<&str> {
    let leads = |id: &str| {
        let mut others = state.agents.values();
        others.any(|a| a.parent.as_deref() == Some(id))
    };
    let mut tops = state
        .agents
        .iter()
        .filter(|(id, a)| a.parent.is_none() && (a.role == AgentRole::Supervisor || leads(id)));
    // Not the last one of the map: `lead-10` comes before `lead-2` there.
    let first = tops.next()?;
    let last = tops.fold(first, |last, next| match number(next.0) > number(last.0) {
        true => next,
        false => last,
    });
    Some(last.0)
}

/// The number at the end of a running id (`dev-12`).
fn number(id: &str) -> u32 {
    id.rsplit('-')
        .next()
        .and_then(|n| n.parse().ok())
        .unwrap_or_default()
}

/// The model each agent runs on, or was created for; `None`: the default one of its harness. Not
/// there: nothing says it, its profile does.
fn models<'e>(
    events: &'e [EventEnvelope<ExecutionEvent>],
    planned: bool,
    profiles: &Profiles<'_>,
) -> BTreeMap<&'e str, Option<&'e str>> {
    let mut out = BTreeMap::new();
    for env in events {
        match &env.event {
            ExecutionEvent::AgentRegistered {
                agent,
                name,
                runs_on,
                ..
            } => {
                // The model of the profile stays with its harness, unless the human chose the
                // whole of it for a seat.
                let left = runs_on.harness.is_some_and(|harness| {
                    planned || profiles(name).is_some_and(|p| p.harness != Some(harness))
                });
                if left || runs_on.model.is_some() {
                    out.insert(&**agent, runs_on.model.as_deref());
                }
            }
            ExecutionEvent::AgentSessionStarted { agent, model, .. } => {
                out.insert(&**agent, model.as_deref());
            }
            _ => {}
        }
    }
    out
}

/// The items of the plans one agent is in charge of.
#[derive(Default)]
struct Items {
    done: u32,
    total: u32,
    /// Neither finished nor dropped.
    open: u32,
    doing: Option<String>,
}

impl Items {
    fn of(
        execution: &ExecutionId,
        agent: &str,
        documents: &BTreeMap<String, DocumentRecord>,
    ) -> Self {
        let mut out = Self::default();
        let items = documents.values().flat_map(|d| &d.items);
        for item in items.filter(|i| {
            let by = i.agent.as_ref();
            by.is_some_and(|by| by.execution == *execution && by.agent == agent)
        }) {
            out.total += 1;
            match item.status {
                ItemStatus::Done | ItemStatus::Verified => out.done += 1,
                ItemStatus::Dropped => {}
                ItemStatus::Todo | ItemStatus::Doing => out.open += 1,
            }
            if item.status == ItemStatus::Doing && out.doing.is_none() {
                out.doing = Some(item.title.clone());
            }
        }
        out
    }
}

/// The items given together are all "under way": the step the agent reports says more.
fn current(track: &AgentTrack, items: &Items) -> Option<String> {
    if !track.status.is_live() {
        return None;
    }
    let reported = track.progress.as_ref().and_then(|p| p.step.clone());
    reported.or_else(|| items.doing.clone())
}

fn down(state: &ExecutionState, agent: &str, items: &Items) -> Option<MemberDown> {
    let what = state.team.down.get(agent)?.clone();
    let (request, choices) = match choices(state, agent) {
        Some((request, choices)) => (Some(request), choices),
        None => (None, Vec::new()),
    };
    Some(MemberDown {
        what,
        choices,
        request,
        remaining: items.open,
    })
}

/// The run takes an answer now: after a stop of the service, it is resumed first.
fn takes_answers(state: &ExecutionState) -> bool {
    !matches!(
        state.lifecycle,
        ExecutionStatus::Interrupted
            | ExecutionStatus::Succeeded
            | ExecutionStatus::Failed
            | ExecutionStatus::Cancelled
    )
}

/// The human can choose between these two versions now.
pub fn is_open(state: &ExecutionState, record: &VersionsRecord) -> bool {
    let waits = state.pending.contains_key(&record.versions.request);
    record.choice.is_none() && waits && takes_answers(state)
}

/// What the human can choose about an agent that failed, and the request it answers. `None`:
/// nothing waits for them.
pub fn choices(state: &ExecutionState, agent: &str) -> Option<(RequestId, Vec<TeamChoice>)> {
    if !state.team.is_down(agent) || !takes_answers(state) {
        return None;
    }
    let request = failure_request(state, agent)?;
    let parent = state.agents.get(agent).and_then(|a| a.parent.as_deref());
    let led = parent.is_some_and(|parent| !state.team.is_out(parent));
    let mut choices = vec![TeamChoice::Restart, TeamChoice::WithoutIt];
    if led {
        choices.insert(1, TeamChoice::LetSupervisor);
    }
    Some((request, choices))
}

/// What the human is asked about the failure of `agent`.
pub fn failure_request(state: &ExecutionState, agent: &str) -> Option<RequestId> {
    let mut pending = state.pending.iter();
    pending.find_map(|(id, p)| match &p.kind {
        PendingKind::Human {
            kind: HumanRequestKind::StepFailure,
            agent: Some(by),
            ..
        } if by == agent => Some(id.clone()),
        _ => None,
    })
}
