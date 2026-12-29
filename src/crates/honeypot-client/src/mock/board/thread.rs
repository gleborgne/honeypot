//! The thread of a demo task.

use super::*;
use crate::mock::{State, exec_id, mock_ago};
use honeypot_core::projection::{ProposalResolution, ThreadEntry, ThreadItem};
use honeypot_core::{AgentRef, HumanRequestKind, TaskId};
use jiff::Timestamp;
use serde_json::json;

pub(super) fn sample_thread() -> Vec<(TaskId, ThreadEntry)> {
    let exec = big_exec();
    let entry = |n: usize, minutes: i64, item: serde_json::Value| {
        let mut item = item;
        item["id"] = json!(format!("{exec}:{n}"));
        item["ts"] = json!(at(minutes));
        (TaskId::from(BIG_TASK), read::<ThreadEntry>(item))
    };
    let from = |agent: &str| json!({ "execution": exec, "agent": agent });
    // It starts the batch in progress of a task whose first one is noted.
    let next = json!({
        "id": format!("{}:20", exec_id("t-azure")), "ts": at(22), "kind": "message",
        "from": { "by": "human" }, "delivered": true,
        "to": { "execution": exec_id("t-azure"), "agent": "dev-1" },
        "text": "Lis aussi les champs de chaque ticket.",
    });
    vec![
        ("t-azure".into(), read(next)),
        entry(1, YESTERDAY + 90, json!({ "kind": "task_created" })),
        entry(
            2,
            YESTERDAY + 80,
            json!({ "kind": "run_started", "execution": exec, "orchestration": "chantier" }),
        ),
        entry(
            3,
            YESTERDAY,
            json!({ "kind": "agent_message", "from": from("audit"),
                "text": "L'audit est prêt. J'ai trouvé 9 points, dont 3 qui comptent vraiment." }),
        ),
        entry(
            4,
            YESTERDAY - 1,
            json!({ "kind": "document", "name": "audit-performance", "document_kind": "audit",
                "title": "Audit de performance",
                "summary": "9 points. Les images et le démarrage pèsent le plus.",
                "version": 1, "by": { "by": "agent", "execution": exec, "agent": "audit" } }),
        ),
        entry(
            5,
            312,
            json!({ "kind": "message", "from": { "by": "human" }, "to": from("chantier"),
                "text": "L'audit d'Antigravity est bon. On lance les 7 lots avec Opus.",
                "attachments": [{ "id": "a1", "media_type": "text/csv", "size": 4120,
                                  "file": "mesures-avant.csv" }],
                "delivered": true }),
        ),
        entry(
            6,
            310,
            json!({ "kind": "agent_message", "from": from("chantier"),
                "text": "C'est parti. Opus dirige le chantier. Les lots 1, 2 et 3 démarrent en \
                         même temps, chacun dans son worktree." }),
        ),
        entry(
            7,
            228,
            json!({ "kind": "agent_message", "from": from("chantier"),
                "text": "Les lots 1, 2 et 3 sont finis et relus. Le lot 4 démarre." }),
        ),
        entry(
            10,
            180,
            json!({ "kind": "update", "from": from("chantier"), "update": "warning", "earlier": 0,
                "text": "Le serveur de recette répond deux fois moins vite que ce matin. Les \
                         mesures du lot 4 seront refaites demain." }),
        ),
        entry(
            11,
            150,
            json!({ "kind": "update", "from": from("chantier"), "update": "milestone",
                "earlier": 2,
                "text": "Les images pèsent maintenant 1,2 Mo au lieu de 4,8 Mo." }),
        ),
        entry(
            8,
            126,
            json!({ "kind": "agent_message", "from": from("chantier"),
                "text": "Le lot 4 est fini. La relecture a trouvé une erreur, elle est corrigée. \
                         Les lots 5 et 6 démarrent.\n\n\
                         ### Ce qui a changé\n\n\
                         - **Page programme :** deux requêtes sur trois ont disparu, et la page \
                         s'affiche avant que la dernière soit finie.\n\
                         - **Menu :** ses requêtes sont regroupées dans `src/menu/loader.ts`, le \
                         reste du site ne change pas." }),
        ),
        entry(
            9,
            124,
            json!({ "kind": "document", "name": "compte-rendu-lot-4", "document_kind": "report",
                "title": "Compte rendu du lot 4",
                "summary": "Deux requêtes sur trois ont disparu de la page programme. Le menu \
                            demande ses données en une fois, et la page s'affiche avant la \
                            dernière réponse.",
                "version": 1,
                "by": { "by": "agent", "execution": exec, "agent": "lot-4-correction" } }),
        ),
    ]
}

/// The agent behind a decision, when one is named.
pub(super) fn asking_agent(decision: &Decision) -> Option<String> {
    match (&decision.body, decision.task.as_str()) {
        (_, BIG_TASK) => Some("lot-6".into()),
        (DecisionBody::Question { .. }, _) => Some("dev-1".into()),
        (DecisionBody::Permission { agent, .. }, _) => Some(agent.clone()),
        _ => None,
    }
}

/// How a pending decision reads in the thread.
fn pending(decision: &Decision) -> Option<ThreadItem> {
    let ask = |ask, prompt: &str, options: &[String]| ThreadItem::Question {
        execution: decision.execution.clone(),
        request: decision.id.clone(),
        step: decision.step.clone(),
        agent: asking_agent(decision),
        ask,
        prompt: prompt.to_owned(),
        options: options.to_vec(),
        missing: Vec::new(),
        answer: None,
        withdrawn: false,
    };
    Some(match &decision.body {
        DecisionBody::Question { text, options } => ask(HumanRequestKind::AskHuman, text, options),
        DecisionBody::PlanReview { title, .. } => ask(HumanRequestKind::Review, title, &[]),
        DecisionBody::DiffReview { summary, .. } => ask(HumanRequestKind::Review, summary, &[]),
        DecisionBody::StepFailure { error, .. } => ask(HumanRequestKind::StepFailure, error, &[]),
        DecisionBody::Permission {
            agent, tool, input, ..
        } => ThreadItem::Permission {
            execution: decision.execution.clone(),
            request: decision.id.clone(),
            agent: agent.clone(),
            tool: tool.clone(),
            input: input.clone(),
        },
        DecisionBody::TaskProposal {
            title,
            description,
            proposed_by,
            ..
        } => ThreadItem::Proposal {
            proposal: decision.id.to_string(),
            from: AgentRef {
                execution: decision.execution.clone(),
                agent: proposed_by.clone(),
            },
            title: title.clone(),
            description: description.clone(),
            resolution: ProposalResolution::Open,
            accepted_as: None,
        },
        DecisionBody::StuckAlert { .. } => return None,
    })
}

pub(super) fn thread(state: &State, card: &TaskCard) -> TaskThread {
    let exec = exec_id(card.id.as_str());
    let mut entries: Vec<ThreadEntry> = state
        .board
        .threads
        .iter()
        .filter(|(task, _)| *task == card.id)
        .map(|(_, entry)| entry.clone())
        .collect();
    if card.id.as_str() != BIG_TASK {
        let started = card.activity.started_at;
        entries.push(ThreadEntry {
            id: "task:1".into(),
            ts: started.unwrap_or_else(|| mock_ago(28 * 3600)),
            item: ThreadItem::TaskCreated,
        });
        if let Some(status) = card.status {
            entries.push(ThreadEntry {
                id: format!("{exec}:1"),
                ts: started.unwrap_or_else(|| mock_ago(3600)),
                item: ThreadItem::RunStarted {
                    execution: exec.clone(),
                    orchestration: card.orchestration.clone(),
                    origin: None,
                },
            });
            if api::is_final(status) || status == ExecutionStatus::Interrupted {
                entries.push(ThreadEntry {
                    id: format!("{exec}:99"),
                    ts: card.activity.last_event_at.unwrap_or_else(Timestamp::now),
                    item: ThreadItem::RunEnded {
                        execution: exec.clone(),
                        status,
                        reason: card.activity.reason.clone(),
                    },
                });
            }
        }
    }
    let pending = state
        .decisions
        .iter()
        .filter(|d| d.task == card.id)
        .filter_map(|d| {
            Some(ThreadEntry {
                id: format!("{exec}:{}", d.id),
                ts: mock_ago(i64::from(d.minutes_ago) * 60),
                item: pending(d)?,
            })
        });
    entries.extend(pending);
    entries.sort_by_key(|e| e.ts);
    // The one in charge, at work or finished.
    let in_charge = runs_of(state, card)
        .into_iter()
        .flat_map(|run| run.agents)
        .find(|a| a.parent.is_none());
    let at_work = in_charge.as_ref().is_some_and(|a| a.status.is_live());
    let recipient = in_charge.map(|a| AgentRef {
        execution: exec,
        agent: a.id,
    });
    TaskThread {
        requests: super::request_stands::demo(card.id.as_str()),
        total: entries.len(),
        entries,
        concierge: at_work,
        recipient,
        held: state
            .decisions
            .iter()
            .filter(|d| d.task == card.id)
            .filter_map(|d| Some((d.id.clone(), d.concierge_until?)))
            .collect(),
    }
}
