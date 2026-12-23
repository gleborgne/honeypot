//! The agents of the demo tasks, their sessions and conversations.

use super::*;
use crate::mock::{State, exec_id, mock_ago, say, tool};
use honeypot_core::{AgentRunStatus, Progress};
use serde_json::json;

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
            "Chef de chantier",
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
                    progress: (!steps.is_empty()).then(|| steps_progress(steps, current)),
                    harness: Some(harness.into()),
                    last_activity_at: Some(mock_ago(minutes * 60)),
                }
            },
        )
        .collect()
}

fn steps_progress(steps: &[&str], current: u32) -> Progress {
    use honeypot_core::{PlanStatus, PlanStep};
    Progress {
        current,
        step: steps.get(current as usize - 1).map(|s| (*s).to_owned()),
        total: Some(steps.len() as u32),
        steps: steps
            .iter()
            .enumerate()
            .map(|(n, title)| PlanStep {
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
                progress: (lane.name == "dev-1").then(|| {
                    steps_progress(&["Lire le code", "Écrire l'appel", "Tester", "Ranger"], 2)
                }),
                harness: Some(lane.harness),
                last_activity_at: lane.last_activity,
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
    let agents = match card.id.as_str() {
        BIG_TASK => big_agents(),
        crate::mock::LIVE_TASK => lane_agents(status),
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
                _ => AgentRunStatus::Running,
            },
            repo: None,
            parent: None,
            label: None,
            worktree: None,
            progress: None,
            harness: Some("claude · sonnet".into()),
            last_activity_at: card.activity.last_event_at,
        }],
    };
    let _ = state;
    vec![RunAgents {
        execution: exec_id(card.id.as_str()),
        live,
        agents,
    }]
}

/// The transcripts of the agents of [`BIG_TASK`], by agent id.
pub(in crate::mock) fn sample_agent_chats() -> Vec<(String, Vec<TranscriptEntry>)> {
    let mut lot = Vec::new();
    let said = |entries: &mut Vec<TranscriptEntry>, text: &str| {
        say(entries, TranscriptItem::AgentMessage { text: text.into() });
    };
    said(
        &mut lot,
        "Je cherche d'abord où les sessions sont chargées.",
    );
    for file in [
        "src/pages/programme.tsx",
        "src/sessions/loader.ts",
        "src/sessions/types.ts",
    ] {
        tool(&mut lot, "Read", json!({ "file_path": file }));
    }
    said(
        &mut lot,
        "La page programme appelle le chargement à trois endroits. Je garde la première réponse \
         et je la donne aux deux autres.",
    );
    tool(
        &mut lot,
        "Edit",
        json!({ "file_path": "src/sessions/loader.ts",
                "old_string": "return fetchSessions(eventId);",
                "new_string": "return remember(eventId, () => fetchSessions(eventId));" }),
    );
    tool(
        &mut lot,
        "Bash",
        json!({ "command": "npm test -- sessions", "description": "Lance les tests des sessions" }),
    );
    said(
        &mut lot,
        "Les tests passent. Je dois choisir combien de temps garder la liste : je te pose la \
         question.",
    );
    let mut lead = Vec::new();
    said(
        &mut lead,
        "Les lots 1 à 4 sont fusionnés. Les lots 5 et 6 avancent en même temps : ils ne touchent \
         pas les mêmes fichiers.",
    );
    let mut startup = Vec::new();
    tool(
        &mut startup,
        "Edit",
        json!({ "file_path": "src/app/boot.ts" }),
    );
    said(
        &mut startup,
        "Le menu se charge après la page. J'attends la fin de la relecture pour ranger le code.",
    );
    for (n, entry) in lot.iter_mut().enumerate() {
        entry.ts = mock_ago((58 - 6 * n as i64) * 60);
    }
    vec![
        ("lot-6".into(), lot),
        ("chantier".into(), lead),
        ("lot-5".into(), startup),
    ]
}

/// The sessions of [`BIG_TASK`].
pub(in crate::mock) fn sessions(state: &State) -> Vec<AgentSession> {
    big_agents()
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
