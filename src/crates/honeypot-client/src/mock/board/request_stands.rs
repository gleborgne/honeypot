use honeypot_core::projection::requests::{
    AgentRequest, Evidence, EvidenceKind, Mark, PastRequest, RequestPlan, RequestStep, TaskRequests,
};
use honeypot_core::{AgentRef, ExecutionStatus, PlanStatus};

use super::{MockClient, ThreadEntry, ThreadItem, exec_id, mock_ago};
use crate::mock::sample::{activity, task};
use crate::{Decision, DecisionBody};

const CASES: [(&str, &str, ExecutionStatus); 6] = [
    (
        "stands-working",
        "Cartes du téléphone — Travail en cours",
        ExecutionStatus::Running,
    ),
    (
        "stands-waiting",
        "Cartes du téléphone — Réponse attendue",
        ExecutionStatus::WaitingAnswer,
    ),
    (
        "stands-quiet",
        "Cartes du téléphone — Peu de nouvelles",
        ExecutionStatus::Running,
    ),
    (
        "stands-new",
        "Cartes du téléphone — Nouvelle demande",
        ExecutionStatus::Running,
    ),
    (
        "stands-team",
        "Cartes du téléphone — Plusieurs agents",
        ExecutionStatus::Running,
    ),
    (
        "stands-done",
        "Cartes du téléphone — Terminé",
        ExecutionStatus::Succeeded,
    ),
];
const REQUEST: &str = "Rends les cartes repliables et ajoute un menu";
const NEXT: &str = "Mets aussi le menu sur les cartes en cours";
const STEPS: [(&str, &str); 5] = [
    ("Lire l’écran des cartes", "2 fichiers à changer"),
    (
        "Rendre les cartes repliables",
        "Les cartes finies tiennent sur une ligne",
    ),
    (
        "Ajouter le menu de chaque carte",
        "Menu avec Terminer et Supprimer",
    ),
    ("Tester sur téléphone", "124 tests réussis, 0 échec"),
    ("Écrire le résumé", "Résumé publié dans la tâche"),
];

impl MockClient {
    pub fn with_request_stands(self) -> Self {
        let mut state = self.lock();
        state.tasks.clear();
        state.decisions.clear();
        for (id, title, status) in CASES {
            let finished = status == ExecutionStatus::Succeeded;
            let mut card = task(
                id,
                "honeypot",
                title,
                "agent:dev",
                Some(status),
                if finished { 5 } else { 3 },
                None,
                vec![],
            );
            card.steps_total = 5;
            card.activity = activity(4, 2, 20, 24);
            card.activity.execution = Some(exec_id(id));
            state.tasks.push(card);
            let work = demo(id).expect("mock request case");
            let agent = work.main.as_ref().map(|main| main.agent.clone());
            state.board.threads.push((
                id.into(),
                ThreadEntry {
                    id: format!("{id}:request"),
                    ts: work.at,
                    item: ThreadItem::Message {
                        from: honeypot_core::Actor::Human,
                        to: agent.clone(),
                        text: work.text,
                        attachments: Vec::new(),
                        delivered: true,
                        message: None,
                    },
                },
            ));
            if let Some(from) = agent {
                state.board.threads.push((
                    id.into(),
                    ThreadEntry {
                        id: format!("{id}:answer"),
                        ts: mock_ago(10),
                        item: ThreadItem::AgentMessage {
                            from,
                            text: match id {
                                "stands-waiting" => "J’ai une question avant de finir les tests.",
                                "stands-new" => "Je regarde les cartes en cours.",
                                "stands-team" => "Deux agents avancent en parallèle.",
                                "stands-done" => "Les cartes se replient et chacune a son menu.",
                                _ => "Je lance les tests du téléphone.",
                            }
                            .into(),
                        },
                    },
                ));
            }
            if matches!(id, "stands-waiting" | "stands-done") {
                state.decisions.push(Decision {
                    id: format!("req-{id}").as_str().into(),
                    execution: exec_id(id),
                    task: id.into(),
                    task_title: title.into(),
                    project: "honeypot".into(),
                    project_name: "HoneyPot".into(),
                    step: "implementation".into(),
                    minutes_ago: 6,
                    asked_at: Some(mock_ago(360)),
                    overdue: false,
                    concierge_until: None,
                    agent_at_work: false,
                    body: if finished {
                        DecisionBody::DiffReview {
                            summary: "Les cartes se replient et chacune a son menu.".into(),
                            files: 3,
                            last_step: true,
                            unchanged: false,
                            verdict: None,
                        }
                    } else {
                        DecisionBody::Question {
                            text: "Garder le menu sur les cartes finies ?".into(),
                            options: vec!["Oui, le garder".into(), "Non, l’enlever".into()],
                        }
                    },
                });
            }
        }
        drop(state);
        self
    }
}

fn mark(seq: u64, ago: i64) -> Mark {
    Mark {
        seq,
        at: mock_ago(ago),
    }
}

pub(super) fn demo(id: &str) -> Option<TaskRequests> {
    CASES.iter().find(|case| case.0 == id)?;
    let new = id == "stands-new";
    let team = id == "stands-team";
    let done = id == "stands-done";
    let quiet = id == "stands-quiet";
    let waiting = id == "stands-waiting";
    let current = if team { 3 } else { 4 };
    let request = if new { NEXT } else { REQUEST };
    let started = if new { 6 } else { 24 * 60 };
    let starts = [
        24 * 60,
        21 * 60,
        12 * 60,
        if quiet { 7 * 60 } else { 6 * 60 },
        2 * 60,
    ];
    let steps = STEPS
        .iter()
        .enumerate()
        .map(|(index, (title, result))| {
            let number = index as u32 + 1;
            let status = if done || number < current {
                PlanStatus::Completed
            } else if number == current {
                PlanStatus::InProgress
            } else {
                PlanStatus::Pending
            };
            RequestStep {
                number,
                title: (*title).into(),
                result: (status == PlanStatus::Completed).then(|| (*result).into()),
                status,
                start: (status != PlanStatus::Pending)
                    .then(|| mark(10 + index as u64, starts[index])),
                end: (status == PlanStatus::Completed).then(|| {
                    mark(
                        11 + index as u64,
                        starts.get(index + 1).copied().unwrap_or(60),
                    )
                }),
            }
        })
        .collect();
    let action = |tool: &str, path: &str, activity| honeypot_core::projection::OpenAction {
        call: "demo".into(),
        tool: tool.into(),
        target: Some(path.into()),
        activity,
        agents: Vec::new(),
        purpose: None,
        started_at: mock_ago(5),
        seq: 50,
    };
    let base = AgentRequest {
        agent: AgentRef {
            execution: exec_id(id),
            agent: "dev-1".into(),
        },
        label: Some("Cartes du téléphone".into()),
        running: !done && !waiting && !team,
        quiet_since: quiet.then(|| mock_ago(420)),
        quiet_actions: if quiet { 18 } else { 0 },
        plan: RequestPlan {
            message: None,
            text: Some(request.into()),
            added: Vec::new(),
            said: None,
            start: mark(3, started),
            end: done.then(|| mark(40, 60)),
            finished: done,
            steps: if new { Vec::new() } else { steps },
            current: (!done && !new).then_some(current),
            total: (!new).then_some(5),
            action: if quiet {
                Some(action(
                    "Edit",
                    "src/cards.tsx",
                    honeypot_core::projection::Activity::Editing,
                ))
            } else if new {
                Some(action(
                    "Read",
                    "src/cards.tsx",
                    honeypot_core::projection::Activity::Exploring,
                ))
            } else {
                None
            },
        },
    };
    let team = if team {
        [
            ("menu", "Menu des cartes", "Ajouter « Supprimer »"),
            ("review", "Relecture", "Lire src/cards.tsx"),
        ]
        .map(|(id, name, title)| {
            let mut agent = base.clone();
            agent.agent.agent = id.into();
            agent.label = Some(name.into());
            agent.running = true;
            agent.plan.current = Some(1);
            agent.plan.total = Some(2);
            agent.plan.steps = vec![RequestStep {
                number: 1,
                title: title.into(),
                result: None,
                status: PlanStatus::InProgress,
                start: Some(mark(36, 90)),
                end: None,
            }];
            agent
        })
        .into()
    } else {
        Vec::new()
    };
    let earlier_tasks = if new {
        vec![(REQUEST, 5, "124 tests réussis")]
    } else {
        vec![]
    };
    let earlier = earlier_tasks
        .into_iter()
        .chain([(
            "Montrer les tâches finies en plus petit",
            4,
            "Taille réduite, 121 tests réussis",
        )])
        .map(|(text, steps, result)| PastRequest {
            text: text.into(),
            ended: Some(mock_ago(86_400)),
            steps,
            results: vec![result.into()],
        })
        .collect();
    Some(TaskRequests {
        text: request.into(),
        at: mock_ago(started),
        main: Some(base),
        team,
        earlier,
    })
}

pub(super) fn step(id: &str, seq: u64) -> Option<Vec<Evidence>> {
    CASES.iter().find(|case| case.0 == id)?;
    let values = match seq {
        10 => vec![
            (EvidenceKind::Read, "src/cards.tsx"),
            (EvidenceKind::Read, "src/styles/cards.css"),
        ],
        11 => vec![
            (EvidenceKind::File, "src/cards.tsx"),
            (EvidenceKind::File, "src/styles/cards.css"),
            (EvidenceKind::Message, "Une carte finie se replie seule."),
        ],
        12 => vec![(EvidenceKind::File, "src/card-menu.tsx")],
        13 => vec![
            (EvidenceKind::Command, "npm test"),
            (EvidenceKind::Check, "Tests du téléphone"),
        ],
        14 => vec![(EvidenceKind::Message, "Le résumé est publié dans la tâche.")],
        _ => return None,
    };
    Some(
        values
            .into_iter()
            .map(|(kind, text)| Evidence {
                kind,
                text: text.into(),
                passed: (kind != EvidenceKind::Check || id == "stands-done").then_some(true),
            })
            .collect(),
    )
}
