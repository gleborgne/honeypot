//! The cockpit view of a demo execution.

use super::*;
use honeypot_core::{ExecutionId, ExecutionStatus, StepId, StepState};

/// Why a demo execution failed, stopped or paused (the service's text, user content).
pub(super) fn demo_reason(id: &ExecutionId, status: ExecutionStatus) -> Option<String> {
    let text = match status {
        ExecutionStatus::Failed if id.as_str() == OLDER_EXEC => {
            "l'étape implementation a échoué 3 fois : cargo test sort en erreur (journal::upgrade)"
        }
        ExecutionStatus::Failed => {
            "l'étape tests a échoué : 3 tests de kanban::load sont rouges après 2 essais"
        }
        ExecutionStatus::Interrupted => "le service s'est arrêté pendant l'exécution",
        ExecutionStatus::PausedQuota => "quota claude épuisé : l'agent reprendra à son retour",
        ExecutionStatus::Cancelled => "annulée par vous",
        _ => return None,
    };
    Some(text.to_owned())
}

/// Who works on each demo step, with which harness and model.
fn demo_step_agents(steps: &[StepView]) -> std::collections::BTreeMap<String, Vec<StepAgent>> {
    let agent = |name: &str, harness: &str, model: &str, role| StepAgent {
        name: name.into(),
        harness: harness.into(),
        model: Some(model.into()),
        role,
    };
    steps
        .iter()
        .filter_map(|step| {
            let id = step.id.as_str();
            let agents = match step.kind {
                StepKind::Agent if id.contains("spec") || id.contains("analy") => {
                    vec![agent("analyste", "codex", "gpt-5", AgentRole::Step)]
                }
                StepKind::Agent if id.contains("test") => {
                    vec![agent("testeur", "claude", "sonnet", AgentRole::Step)]
                }
                StepKind::Agent => vec![agent("dev", "claude", "sonnet", AgentRole::Step)],
                StepKind::Supervised => vec![
                    agent("superviseur", "claude", "opus", AgentRole::Supervisor),
                    agent("dev", "claude", "sonnet", AgentRole::SubAgent),
                    agent("dev-codex", "codex", "gpt-5", AgentRole::SubAgent),
                ],
                StepKind::Loop => vec![agent("review-adverse", "codex", "gpt-5", AgentRole::Step)],
                StepKind::HumanGate | StepKind::Action => return None,
            };
            Some((id.to_owned(), agents))
        })
        .collect()
}

/// The cockpit view of a demo execution (`id`) of `card`, in `status`.
pub(super) fn execution_view(
    s: &State,
    card: &TaskCard,
    id: ExecutionId,
    status: ExecutionStatus,
) -> ExecutionView {
    let task = &card.id;
    let orch = s.orchestrations.iter().find(|o| o.id == card.orchestration);
    let live = task.as_str() == LIVE_TASK && id == exec_id(LIVE_TASK);
    let steps: Vec<StepView> = if live {
        azure_steps()
    } else {
        orch.map(|o| derived_steps(o, card.steps_done, status))
            .unwrap_or_default()
    };
    let current = steps
        .iter()
        .position(|st| {
            matches!(
                st.state,
                StepState::Running | StepState::WaitingHuman | StepState::Failed
            )
        })
        .or_else(|| steps.iter().position(|st| st.state == StepState::Queued))
        .unwrap_or(steps.len().saturating_sub(1));
    let slug: String = card
        .title
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .take(12)
        .collect::<String>()
        .to_lowercase();
    let mut checkpoints: Vec<Checkpoint> = steps
        .iter()
        .filter(|st| st.state == StepState::Succeeded)
        .enumerate()
        .map(|(i, st)| Checkpoint {
            id: format!("cp-{}", st.id),
            label: CheckpointLabel::AfterStep(st.id.clone()),
            minutes_ago: 30u32.saturating_sub(6 * i as u32),
        })
        .collect();
    let mut artifacts = vec![ArtifactRef {
        name: "task.md".into(),
        produced_by: Producer::You,
    }];
    if card.steps_done >= 1 {
        artifacts.push(ArtifactRef {
            name: "plan.md".into(),
            produced_by: Producer::Agent("analyste".into()),
        });
    }
    let mut lanes = Vec::new();
    let mut diff_stats = if card.steps_done >= 2 {
        DiffStats {
            files: 3 + card.steps_done as u32,
            added: 40 * card.steps_done as u32,
            removed: 9 * card.steps_done as u32,
        }
    } else {
        DiffStats::default()
    };
    if live {
        checkpoints = vec![
            Checkpoint {
                id: "cp-validation-plan".into(),
                label: CheckpointLabel::AfterStep(StepId::from("validation-plan")),
                minutes_ago: 18,
            },
            Checkpoint {
                id: "cp-dev-3".into(),
                label: CheckpointLabel::AgentFinished("dev-3".into()),
                minutes_ago: 6,
            },
            Checkpoint {
                id: "cp-tests".into(),
                label: CheckpointLabel::TestsGreen,
                minutes_ago: 1,
            },
        ];
        artifacts.push(ArtifactRef {
            name: "ado_mapping.json".into(),
            produced_by: Producer::Agent("dev-2".into()),
        });
        artifacts.push(ArtifactRef {
            name: "execution.diff".into(),
            produced_by: Producer::Engine,
        });
        lanes = azure_lanes();
        diff_stats = DiffStats {
            files: 9,
            added: 214,
            removed: 37,
        };
    }
    let current_id = steps.get(current).map(|st| st.id.clone());
    let queue = match (task.as_str(), status) {
        (_, ExecutionStatus::PausedQuota) => vec![QueuedStep {
            step: current_id,
            quota: "claude".into(),
            reason: QueueReason::QuotaPaused,
        }],
        ("t-quota", ExecutionStatus::Running) => vec![QueuedStep {
            step: Some(StepId::from("review")),
            quota: "codex".into(),
            reason: QueueReason::HarnessLimit(3),
        }],
        _ => Vec::new(),
    };
    let status_minutes = match status {
        ExecutionStatus::Failed => 12,
        ExecutionStatus::Interrupted => 47,
        ExecutionStatus::PausedQuota => 8,
        ExecutionStatus::WaitingAnswer | ExecutionStatus::WaitingReview => 5,
        _ => card.minutes.unwrap_or(3),
    };
    let workdir = std::env::current_dir()
        .map(|d| d.display().to_string())
        .unwrap_or_else(|_| ".".into());
    let older = id.as_str() == OLDER_EXEC;
    ExecutionView {
        reason: demo_reason(&id, status),
        id,
        task: task.clone(),
        orchestration: card.orchestration.clone(),
        status,
        mode: WorkMode::Worktree,
        branch: Some(if live {
            "hp/import-ado".to_owned()
        } else {
            format!("hp/{slug}")
        }),
        repos: vec!["honeypot-core".into(), "honeypot-ui".into()],
        minutes: if older { 22 } else { card.minutes.unwrap_or(0) },
        step_agents: demo_step_agents(&steps),
        steps,
        current_step: current,
        lanes,
        checkpoints,
        artifacts,
        next_decision: live.then(|| NextDecision {
            step: StepId::from("relecture-humaine"),
            in_minutes: 25,
        }),
        diff_stats,
        workdirs: vec![workdir],
        status_minutes: Some(if older { 2 * 1440 } else { status_minutes }),
        queue,
    }
}
