//! What the demo of the team tells from one answer to the next: what waits in the inbox, and
//! what happens a moment after the human answered. A scene nobody answered stays as it is.

use std::sync::Arc;
use std::time::Duration;

use honeypot_core::projection::{Activity, FactKind, LaneState, PlanCount};
use honeypot_core::{ExecutionStatus, TeamChoice};
use honeypot_i18n::trf;
use jiff::Timestamp;

use super::*;
use crate::mock::board::glance::{Facts, action, fact, plan};
use crate::{Decision, DecisionBody, ReviewCode};

/// The review of the plan the team is offered for.
pub(super) const PLAN_GATE: &str = "req-plan-equipe";

/// How long the agents work before what comes next: long enough to be seen.
const MOMENT: Duration = Duration::from_secs(6);

impl Demo {
    /// The requests of the team that wait, as the inbox carries them.
    pub(super) fn asks(&self) -> Vec<Decision> {
        let plan = self.proposal.as_ref().filter(|_| self.reviewed);
        let plan = plan.map(|plan| {
            // The service has one kind of review, whatever there is to read.
            let body = DecisionBody::DiffReview {
                summary: plan.title.clone(),
                files: 0,
                last_step: true,
                unchanged: false,
                verdict: None,
            };
            decision(PLAN_GATE, 2, body)
        });
        let agents = self.view.iter().flat_map(|view| &view.agents);
        let failed = agents.filter_map(|member| {
            let down = member.down.as_ref()?;
            let request = down.request.as_ref()?;
            let reason = ("reason", down.what.reason.clone());
            let error = match member.leads {
                true => trf("engine.human.supervisor_failed", &[reason]),
                false => {
                    let name = member.label.clone().unwrap_or_default();
                    trf("engine.human.agent_failed", &[("agent", name), reason])
                }
            };
            let agent = Some(member.id.clone());
            let body = DecisionBody::StepFailure { agent, error };
            Some(decision(request.as_str(), 13, body))
        });
        let versions = self.view.iter().flat_map(|view| &view.versions);
        let versions = versions.filter(|v| v.open).map(|v| {
            let body = DecisionBody::Question {
                text: trf("engine.human.versions", &[("path", v.path.clone())]),
                options: vec![
                    trf("engine.human.keep_of_vowel", &[("agent", "Écran".into())]),
                    trf("engine.human.keep_of", &[("agent", "Service".into())]),
                ],
            };
            decision(v.request.as_str(), 5, body)
        });
        let earlier = self.asks_of_the_earlier();
        let now = plan.into_iter().chain(failed).chain(versions);
        now.chain(earlier).collect()
    }

    /// The next scene of the journey; the models the human picked stay.
    fn becomes(&mut self, case: MockTeam) {
        let picked: Vec<Option<String>> = (self.view.iter())
            .flat_map(|view| &view.agents)
            .map(|member| member.agent.model.clone())
            .collect();
        let mut next = view(case);
        for (member, model) in next.agents.iter_mut().zip(picked) {
            member.agent.model = model;
        }
        self.view = Some(next);
    }

    /// The plan of an agent, on the card of the task.
    fn plans(&self) -> Vec<PlanCount> {
        let agents = self.view.iter().flat_map(|view| &view.agents);
        let mut plans = agents
            .filter(|m| m.status.is_live() && m.total > 0)
            .map(|m| {
                let current = m.current.as_deref().unwrap_or_default();
                PlanCount {
                    owner: Some(m.id.clone()),
                    owner_label: m.label.clone(),
                    ..plan(m.done, m.total, current)
                }
            });
        plans.next().into_iter().collect()
    }
}

impl State {
    /// The code that waits with the plan: nobody touched it since.
    pub(in crate::mock) fn plan_code(&self, execution: &ExecutionId) -> Option<ReviewCode> {
        let gate = RequestId::from(PLAN_GATE);
        let waits = |d: &Decision| d.id == gate && &d.execution == execution;
        self.decisions.iter().any(waits).then(|| ReviewCode {
            request: Some(gate.clone()),
            revision: Some("planned".into()),
            ..ReviewCode::default()
        })
    }
}

fn decision(id: &str, minutes_ago: u32, body: DecisionBody) -> Decision {
    Decision {
        id: id.into(),
        execution: exec_id(TASK),
        task: TASK.into(),
        task_title: "Page des intervenants".into(),
        project: REPO.into(),
        project_name: "HoneyPot".into(),
        step: "implementation".into(),
        minutes_ago,
        asked_at: None,
        body,
        overdue: false,
        concierge_until: None,
        agent_at_work: false,
    }
}

impl State {
    /// The task goes on, or waits for the human: its card and the inbox say the same.
    pub(super) fn team_task_is(&mut self, status: ExecutionStatus) {
        let cards = self.tasks.iter_mut();
        cards
            .filter(|card| is_story(&card.id))
            .for_each(|card| card.status = Some(status));
        self.decisions.retain(|d| !is_story(&d.task));
        let asks = self.team.as_ref().map(Demo::asks);
        self.decisions.extend(asks.unwrap_or_default());
        self.changed();
    }

    /// What the card of the task says of its agents.
    pub(in crate::mock) fn team_facts(&self) -> Facts {
        let Some(team) = &self.team else {
            return Facts::default();
        };
        let handed = |view: &TeamView| view.agents.iter().any(|m| m.hand_back.is_some());
        let mut facts = vec![fact(
            34,
            FactKind::StepDone {
                text: "Écrire le plan".into(),
            },
        )];
        if team.view.as_ref().is_some_and(handed) {
            let text = "Textes en français et en anglais".into();
            facts.insert(0, fact(25, FactKind::StepDone { text }));
        }
        Facts {
            said: Some((LEAD, "La liste est branchée, il reste la recherche.", 7)),
            actions: vec![
                (SCREEN, action("Edit", Activity::Editing, FILE, 7)),
                (SERVICE, action("Bash", Activity::Checking, "npm test", 2)),
            ],
            plans: team.plans(),
            files: Some(if team.view.is_some() { 5 } else { 0 }),
            facts,
            ..Facts::default()
        }
    }
}

impl MockClient {
    /// `case` comes a moment later, unless the human did something else by then.
    fn soon(&self, case: MockTeam) {
        let state = Arc::clone(&self.state);
        let mut own = self.lock();
        let Some(team) = own.team.as_mut() else {
            return;
        };
        team.turn += 1;
        let turn = team.turn;
        drop(own);
        std::thread::spawn(move || {
            std::thread::sleep(MOMENT);
            let mut state = state.lock().expect("mock state");
            let Some(team) = state.team.as_mut().filter(|team| team.turn == turn) else {
                return;
            };
            team.becomes(case);
            state.team_task_is(case.status());
        });
    }

    pub(super) fn after_start(&self) {
        self.soon(MockTeam::Failed);
    }

    /// The agents end their work, then two of them have a different version of the file.
    pub(super) fn after_choice(&self, leads: bool, choice: TeamChoice) {
        self.soon(match leads && choice == TeamChoice::WithoutIt {
            true => MockTeam::Alone,
            false => MockTeam::TwoVersions,
        });
    }

    /// The supervisor unites the copies: the team is over.
    pub(super) fn after_versions(&self) {
        self.soon(MockTeam::Over);
    }
}

/// The agent works again from now.
pub(super) fn works_again(member: &mut TeamMember) {
    member.status = honeypot_core::AgentRunStatus::Running;
    let now = Timestamp::now();
    if let Some(last) = member.spans.last_mut() {
        last.to = Some(now);
    }
    member.spans.push(LaneSpan {
        state: LaneState::Working,
        from: now,
        to: None,
    });
}
