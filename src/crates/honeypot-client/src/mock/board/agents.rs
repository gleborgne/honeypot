//! The agents of the demo tasks, their sessions and conversations.

use super::pulse;
use super::*;
use crate::mock::{State, exec_id, mock_ago};
use honeypot_core::{AgentRunStatus, Progress};

/// `(id, definition, label, parent, worktree, status, steps, current, minutes, harness)`
type Row = (
    &'static str,
    &'static str,
    &'static str,
    Option<&'static str>,
    Option<&'static str>,
    AgentRunStatus,
    &'static [&'static str],
    u32,
    i64,
    &'static str,
);

pub(in crate::mock) const LOT_4: &str = "perf-2/lot-4-requetes";
pub(in crate::mock) const LOT_5: &str = "perf-2/lot-5-demarrage";
pub(in crate::mock) const LOT_6: &str = "perf-2/lot-6-cache-sessions";

pub(super) fn big_agents() -> Vec<TaskAgent> {
    use AgentRunStatus::{Asleep, Running, Succeeded};
    let rows: &[Row] = &[
        (
            "audit",
            "auditeur",
            "Audit",
            None,
            None,
            Succeeded,
            &[],
            0,
            YESTERDAY,
            "antigravity · gemini-3-pro",
        ),
        (
            "decoupage",
            "analyste",
            "Découpage en lots",
            None,
            None,
            Succeeded,
            &[],
            0,
            YESTERDAY - 30,
            "claude · opus",
        ),
        (
            "chantier",
            "superviseur",
            "Superviseur",
            None,
            None,
            Asleep,
            &[
                "Lancer les lots 1 à 3",
                "Fusionner les lots 1 à 3",
                "Lancer le lot 4",
                "Fusionner le lot 4",
                "Suivre les lots 5 et 6",
                "Lancer le lot 7",
            ],
            5,
            4,
            "claude · opus",
        ),
        (
            "lot-1",
            "dev",
            "Lot 1, écrit le code",
            Some("chantier"),
            Some("perf-2/lot-1-images"),
            Succeeded,
            &[],
            0,
            300,
            "claude · opus",
        ),
        (
            "lot-1-relecture",
            "relecteur",
            "Lot 1, relit",
            Some("chantier"),
            Some("perf-2/lot-1-images"),
            Succeeded,
            &[],
            0,
            280,
            "codex · gpt-5",
        ),
        (
            "lot-2",
            "dev",
            "Lot 2, écrit le code",
            Some("chantier"),
            Some("perf-2/lot-2-polices"),
            Succeeded,
            &[],
            0,
            290,
            "claude · opus",
        ),
        (
            "lot-2-relecture",
            "relecteur",
            "Lot 2, relit",
            Some("chantier"),
            Some("perf-2/lot-2-polices"),
            Succeeded,
            &[],
            0,
            270,
            "codex · gpt-5",
        ),
        (
            "lot-3",
            "dev",
            "Lot 3, écrit le code",
            Some("chantier"),
            Some("perf-2/lot-3-decoupage"),
            Succeeded,
            &[],
            0,
            250,
            "claude · opus",
        ),
        (
            "lot-3-relecture",
            "relecteur",
            "Lot 3, relit",
            Some("chantier"),
            Some("perf-2/lot-3-decoupage"),
            Succeeded,
            &[],
            0,
            230,
            "codex · gpt-5",
        ),
        (
            "lot-4",
            "dev",
            "Lot 4, écrit le code",
            Some("chantier"),
            Some(LOT_4),
            Succeeded,
            &[],
            0,
            190,
            "claude · opus",
        ),
        (
            "lot-4-relecture",
            "relecteur",
            "Lot 4, relit",
            Some("chantier"),
            Some(LOT_4),
            Succeeded,
            &[],
            0,
            160,
            "codex · gpt-5",
        ),
        (
            "lot-4-correction",
            "dev",
            "Lot 4, corrige",
            Some("chantier"),
            Some(LOT_4),
            Succeeded,
            &[],
            0,
            130,
            "claude · opus",
        ),
        (
            "lot-5-relecture",
            "relecteur",
            "Lot 5, relit",
            Some("chantier"),
            Some(LOT_5),
            Running,
            &[
                "Lire les changements",
                "Comparer avant et après",
                "Écrire l'avis",
            ],
            2,
            1,
            "codex · gpt-5",
        ),
        (
            "lot-5",
            "dev",
            "Lot 5, écrit le code",
            Some("chantier"),
            Some(LOT_5),
            Running,
            &[
                "Mesurer le démarrage",
                "Retarder le menu",
                "Charger la carte à la demande",
                "Mesurer encore",
                "Répondre aux remarques",
                "Ranger le code",
            ],
            5,
            2,
            "claude · opus",
        ),
        (
            "lot-6",
            "dev",
            "Lot 6, écrit le code",
            Some("chantier"),
            Some(LOT_6),
            Running,
            &[
                "Trouver où les sessions sont chargées",
                "Garder la liste en mémoire",
                "Choisir la durée du cache",
                "Mesurer avant et après",
                "Écrire les tests",
            ],
            3,
            6,
            "claude · opus",
        ),
    ];
    rows.iter()
        .map(
            |&(id, name, label, parent, worktree, status, steps, current, minutes, harness)| {
                TaskAgent {
                    id: id.into(),
                    name: name.into(),
                    step: Some("chantier".into()),
                    role: match parent {
                        Some(_) => honeypot_core::AgentRole::SubAgent,
                        None => honeypot_core::AgentRole::StepAgent,
                    },
                    status,
                    repo: None,
                    parent: parent.map(Into::into),
                    label: Some(label.into()),
                    worktree: worktree.map(Into::into),
                    worker: id == "decoupage",
                    progress: (!steps.is_empty()).then(|| steps_progress(steps, current)),
                    harness: Some(harness.into()),
                    last_activity_at: Some(mock_ago(minutes * 60)),
                    pulse: pulse::pulse_of(id, minutes),
                    wait: pulse::wait_of(id),
                    requests: pulse::requests_to(id),
                    shared_files: pulse::shared_files_of(id),
                }
            },
        )
        .collect()
}

fn steps_progress(steps: &[&str], current: u32) -> Progress {
    use honeypot_core::{PlanStatus, PlanStep};
    Progress {
        finished: false,
        current,
        step: steps.get(current as usize - 1).map(|s| (*s).to_owned()),
        total: Some(steps.len() as u32),
        steps: steps
            .iter()
            .enumerate()
            .map(|(n, title)| PlanStep {
                result: None,
                title: (*title).into(),
                status: match (n as u32 + 1).cmp(&current) {
                    std::cmp::Ordering::Less => PlanStatus::Completed,
                    std::cmp::Ordering::Equal => PlanStatus::InProgress,
                    std::cmp::Ordering::Greater => PlanStatus::Pending,
                },
            })
            .collect(),
    }
}

fn lane_agents(status: ExecutionStatus) -> Vec<TaskAgent> {
    crate::mock::azure_lanes()
        .into_iter()
        .map(|lane| {
            let lead = lane.name == "superviseur";
            let over = lane.status == LaneStatus::Finished;
            TaskAgent {
                name: lane
                    .name
                    .trim_end_matches(|c: char| c.is_ascii_digit() || c == '-')
                    .into(),
                step: Some("implementation".into()),
                role: if lead {
                    honeypot_core::AgentRole::Supervisor
                } else {
                    honeypot_core::AgentRole::SubAgent
                },
                status: if over || api::is_final(status) {
                    AgentRunStatus::Succeeded
                } else if lead {
                    AgentRunStatus::Asleep
                } else {
                    AgentRunStatus::Running
                },
                repo: None,
                parent: (!lead).then(|| "superviseur".into()),
                label: Some(
                    match lane.name.as_str() {
                        "superviseur" => "Superviseur",
                        "dev-1" => "Lire les tickets",
                        "dev-2" => "Ranger les champs du ticket",
                        _ => "Faux serveur pour les tests",
                    }
                    .into(),
                ),
                worktree: None,
                worker: false,
                progress: (lane.name == "dev-1").then(|| {
                    steps_progress(&["Lire le code", "Écrire l'appel", "Tester", "Ranger"], 2)
                }),
                harness: Some(lane.harness),
                last_activity_at: lane.last_activity,
                pulse: Default::default(),
                wait: None,
                requests: Default::default(),
                shared_files: Vec::new(),
                id: lane.name,
            }
        })
        .collect()
}

pub(super) fn runs_of(state: &State, card: &TaskCard) -> Vec<RunAgents> {
    let Some(status) = card.status else {
        return Vec::new();
    };
    let live = !api::is_final(status)
        && !matches!(
            status,
            ExecutionStatus::Interrupted | ExecutionStatus::Queued
        );
    let is_reviewed = card.id.as_str() == crate::mock::agent_review::TASK;
    let mut agents = match card.id.as_str() {
        BIG_TASK => big_agents(),
        crate::mock::LIVE_TASK => lane_agents(status),
        _ if state.team_agents(card).is_some() => state.team_agents(card).unwrap_or_default(),
        _ if status == ExecutionStatus::Queued => Vec::new(),
        _ => vec![TaskAgent {
            id: "dev-1".into(),
            name: "dev".into(),
            step: card.current_step.clone(),
            role: honeypot_core::AgentRole::StepAgent,
            status: match status {
                ExecutionStatus::Failed => AgentRunStatus::Failed,
                s if api::is_final(s) || !live => AgentRunStatus::Succeeded,
                ExecutionStatus::PausedQuota | ExecutionStatus::Paused => AgentRunStatus::Asleep,
                // Its work is given: the human or another agent reads it.
                ExecutionStatus::WaitingReview if is_reviewed => AgentRunStatus::Succeeded,
                _ => AgentRunStatus::Running,
            },
            repo: None,
            parent: None,
            label: is_reviewed.then(|| "Dev".into()),
            worktree: None,
            worker: false,
            progress: None,
            harness: Some("claude · sonnet".into()),
            last_activity_at: card.activity.last_event_at,
            pulse: honeypot_core::projection::AgentPulse {
                suggestion: (status == ExecutionStatus::Succeeded
                    && !card.id.as_str().starts_with("stands-"))
                .then(|| "pousse main en ligne".to_owned()),
                ..Default::default()
            },
            wait: None,
            requests: Default::default(),
            shared_files: Vec::new(),
        }],
    };
    if card.id.as_str() == "stands-team"
        && let (Some(lead), Some(request)) = (
            agents.first_mut(),
            super::request_stands::demo(card.id.as_str()),
        )
    {
        lead.status = AgentRunStatus::Asleep;
        let leader = lead.clone();
        agents.extend(request.team.into_iter().map(|work| TaskAgent {
            id: work.agent.agent,
            label: work.label,
            parent: Some(leader.id.clone()),
            role: honeypot_core::AgentRole::SubAgent,
            status: AgentRunStatus::Running,
            ..leader.clone()
        }));
    }
    let agents = agents
        .into_iter()
        .map(|mut agent| {
            if agent.status == AgentRunStatus::Running && state.conversations.is_stopped(&agent.id)
            {
                agent.status = AgentRunStatus::WaitingMessage;
            }
            agent
        })
        .collect::<Vec<_>>();
    vec![RunAgents {
        execution: exec_id(card.id.as_str()),
        live,
        accounts: state.accounts_in_use(card.id.as_str(), &agents),
        agents,
    }]
}

/// The sessions of [`BIG_TASK`].
pub(in crate::mock) fn sessions(state: &State) -> Vec<AgentSession> {
    sessions_of(state, big_agents())
}

pub(in crate::mock) fn sessions_of(state: &State, agents: Vec<TaskAgent>) -> Vec<AgentSession> {
    agents
        .into_iter()
        .map(|agent| {
            let harness = agent.harness.clone().unwrap_or_default();
            let (harness, model) = harness
                .split_once(" · ")
                .map_or((harness.clone(), None), |(h, m)| {
                    (h.to_owned(), Some(m.to_owned()))
                });
            AgentSession {
                messages: state
                    .agent_chats
                    .iter()
                    .find(|(id, _)| *id == agent.id)
                    .map_or(0, |(_, e)| e.len()),
                name: agent.name.clone(),
                step: agent.step.clone().unwrap_or_default(),
                live: agent.status.is_live().then_some(LiveSession {
                    busy: agent.status == AgentRunStatus::Running
                        && agent.id != "lot-6"
                        && !state.conversations.is_stopped(&agent.id),
                    accepts_images: true,
                    ..LiveSession::default()
                }),
                conversation: state
                    .conversations
                    .state_of(&agent.id, &harness, model.as_deref()),
                harness,
                model,
                agent: agent.id,
            }
        })
        .collect()
}
