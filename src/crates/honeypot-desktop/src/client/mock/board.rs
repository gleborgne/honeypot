//! The demo's board. The tasks are the cards of the demo; one of them ([`BIG_TASK`], the task
//! of the mockups) has everything: a thread, seven agents in two worktrees, documents with
//! their items, notes. The texts are user content, in French like the mockups.

use std::collections::BTreeMap;

use honeypot_core::projection::{ProposalResolution, QuestionAnswer, ThreadEntry, ThreadItem};
use honeypot_core::{
    Actor, AgentRef, AgentRunStatus, DocumentKind, HumanAnswer, HumanRequestKind, ItemCounts,
    ItemStatus, KanbanColumn, Progress, ProjectId, TaskId,
};
use jiff::Timestamp;
use serde_json::json;

use super::super::board::*;
use super::super::*;
use super::{MockClient, State, exec_id, mock_ago, mock_project_name, say, tool};

/// The task with every kind of content.
pub(crate) const BIG_TASK: &str = "t-vague";

/// The parts of the demo tasks the cards do not hold.
pub(super) struct Demo {
    documents: Vec<DocumentDetail>,
    /// Entries of the threads, besides the ones read from the cards and the decisions.
    threads: Vec<(TaskId, ThreadEntry)>,
    /// Links changed in the demo, or tasks linked to several projects.
    links: BTreeMap<TaskId, Vec<ProjectId>>,
    next_entry: u32,
}

impl Demo {
    pub(super) fn new() -> Self {
        Self {
            documents: sample_documents(),
            threads: sample_thread(),
            links: BTreeMap::from([(
                TaskId::from(BIG_TASK),
                vec![
                    ProjectId::from("inwink-front"),
                    ProjectId::from("inwink-ui"),
                ],
            )]),
            next_entry: 1,
        }
    }

    fn push(&mut self, task: &TaskId, item: ThreadItem) {
        let id = format!("demo:{}", self.next_entry);
        self.next_entry += 1;
        self.threads.push((
            task.clone(),
            ThreadEntry {
                id,
                ts: Timestamp::now(),
                item,
            },
        ));
    }

    /// The human answered a question: the thread keeps both.
    pub(super) fn answered(&mut self, decision: &Decision, answer: &AnswerRequest) {
        let DecisionBody::Question { text, options } = &decision.body else {
            return;
        };
        let reply = match &answer.answer {
            Answer::Reply(text) => text.clone(),
            _ => return,
        };
        self.push(
            &decision.task,
            ThreadItem::Question {
                execution: decision.execution.clone(),
                request: decision.id.clone(),
                step: decision.step.clone(),
                agent: asking_agent(decision),
                ask: HumanRequestKind::AskHuman,
                prompt: text.clone(),
                options: options.clone(),
                answer: Some(QuestionAnswer {
                    answer: HumanAnswer::Reply { text: reply },
                    by: Actor::Human,
                    source: None,
                    at: Timestamp::now(),
                }),
                withdrawn: false,
            },
        );
    }
}

fn at(minutes: i64) -> String {
    mock_ago(minutes * 60).to_string()
}

fn read<T: serde::de::DeserializeOwned>(value: serde_json::Value) -> T {
    serde_json::from_value(value).expect("demo data")
}

fn big_exec() -> ExecutionId {
    exec_id(BIG_TASK)
}

/// Minutes of the mockup's yesterday.
const YESTERDAY: i64 = 22 * 60;

// ---------------------------------------------------------------- the tasks

/// `(done, total)` the way the service counts: the items of the plans, else the steps.
fn progress(state: &State, card: &TaskCard) -> Option<TaskProgress> {
    if card.id.as_str() == BIG_TASK {
        let mut all = ItemCounts::default();
        for doc in &state.board.documents {
            if doc.summary.kind == DocumentKind::Plan {
                all.total += doc.summary.counts.total;
                all.done += doc.summary.counts.handled();
            }
        }
        return Some(TaskProgress {
            done: all.done,
            total: all.total,
            current: None,
        });
    }
    card.status.map(|_| TaskProgress {
        done: card.steps_done,
        total: card.steps_total,
        current: card.current_step.clone(),
    })
}

fn doing(card: &TaskCard) -> Option<Doing> {
    let (agent, text) = match card.id.as_str() {
        BIG_TASK => (
            "chantier",
            "Suit les lots 5 et 6. Le lot 7 attend la fin du lot 5.",
        ),
        "t-azure" => (
            "dev-1",
            "Écrit la lecture des tickets, puis lance les tests",
        ),
        "t-quota" => ("reviewer", "Relit le calcul du quota restant"),
        "t-mails" => ("dev-1", "Traduit les e-mails de confirmation"),
        _ => return None,
    };
    let running = matches!(
        card.status,
        Some(ExecutionStatus::Running | ExecutionStatus::WaitingAnswer)
    );
    running.then(|| Doing {
        execution: exec_id(card.id.as_str()),
        agent: agent.into(),
        text: text.into(),
    })
}

fn agent_count(state: &State, card: &TaskCard) -> usize {
    runs_of(state, card)
        .iter()
        .flat_map(|run| &run.agents)
        .filter(|a| a.status.is_live())
        .count()
}

fn board_task(state: &State, card: &TaskCard, closed_at: Option<Timestamp>) -> BoardTask {
    let (description, success_criteria) = state.details.get(&card.id).cloned().unwrap_or_default();
    let projects = state.board.links.get(&card.id).cloned().unwrap_or_else(|| {
        Some(card.project.clone())
            .filter(|p| p.as_str() != api::NO_PROJECT)
            .into_iter()
            .collect()
    });
    let documents = if card.id.as_str() == BIG_TASK {
        &state.board.documents[..]
    } else {
        &[]
    };
    let scheduled = card.badges.iter().find_map(|b| match b {
        Badge::Scheduled(at) => Some(Scheduled { at: *at }),
        _ => None,
    });
    let agents = agent_count(state, card);
    let updated_at = card
        .activity
        .last_event_at
        .unwrap_or_else(|| mock_ago(26 * 3600));
    BoardTask {
        id: card.id.clone(),
        project_name: projects.first().map(|p| mock_project_name(p.as_str())),
        projects,
        title: card.title.clone(),
        description,
        success_criteria,
        ticket_url: card.ticket.clone(),
        depends_on: card.depends_on.clone(),
        blocked: card
            .badges
            .iter()
            .any(|b| matches!(b, Badge::BlockedBy(n) if *n > 0)),
        column: KanbanColumn::from_execution(card.status),
        latest_execution: card.status.map(|_| exec_id(card.id.as_str())),
        status: card.status,
        created_at: card
            .activity
            .started_at
            .unwrap_or_else(|| mock_ago(28 * 3600)),
        updated_at,
        todo_rank: card
            .status
            .is_none()
            .then(|| state.tasks.iter().position(|t| t.id == card.id))
            .flatten(),
        scheduled,
        closed_at,
        documents: DocumentsBrief {
            count: documents.len(),
            items: documents.iter().fold(ItemCounts::default(), |sum, doc| {
                let c = doc.summary.counts;
                ItemCounts {
                    total: sum.total + c.total,
                    todo: sum.todo + c.todo,
                    doing: sum.doing + c.doing,
                    done: sum.done + c.done,
                    verified: sum.verified + c.verified,
                    dropped: sum.dropped + c.dropped,
                }
            }),
        },
        progress: progress(state, card),
        agents,
        worktrees: match (card.id.as_str(), card.status) {
            (BIG_TASK, _) => 2,
            (_, Some(ExecutionStatus::Succeeded | ExecutionStatus::Cancelled) | None) => 0,
            _ => 1,
        },
        doing: doing(card),
        executions: Vec::new(),
    }
}

fn runs(card: &TaskCard) -> Vec<TaskRun> {
    card.status
        .map(|status| TaskRun {
            id: exec_id(card.id.as_str()),
            project: card.project.clone(),
            orchestration: card.orchestration.clone(),
            status: Some(status),
            created_at: card
                .activity
                .started_at
                .unwrap_or_else(|| mock_ago(3 * 3600)),
            origin: None,
        })
        .into_iter()
        .collect()
}

impl State {
    fn card(&self, task: &TaskId) -> ClientResult<(&TaskCard, Option<Timestamp>)> {
        self.tasks
            .iter()
            .map(|card| (card, None))
            .chain(self.closed.iter().map(|(card, at)| (card, Some(*at))))
            .find(|(card, _)| &card.id == task)
            .ok_or_else(|| ClientError::NotFound(task.to_string()))
    }
}

// ---------------------------------------------------------------- the agents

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

const LOT_5: &str = "perf-2/lot-5-demarrage";
const LOT_6: &str = "perf-2/lot-6-cache-sessions";

fn big_agents() -> Vec<TaskAgent> {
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
            Some("perf-2/lot-4-requetes"),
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
            Some("perf-2/lot-4-requetes"),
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
            Some("perf-2/lot-4-requetes"),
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
    super::azure_lanes()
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

fn runs_of(state: &State, card: &TaskCard) -> Vec<RunAgents> {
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
        super::LIVE_TASK => lane_agents(status),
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
pub(super) fn sample_agent_chats() -> Vec<(String, Vec<TranscriptEntry>)> {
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
pub(super) fn sessions(state: &State) -> Vec<AgentSession> {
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
                harness,
                model,
                live: agent.status.is_live().then_some(LiveSession {
                    busy: agent.status == AgentRunStatus::Running && agent.id != "lot-6",
                    accepts_images: true,
                    queues_mid_turn: false,
                }),
                agent: agent.id,
            }
        })
        .collect()
}

// ---------------------------------------------------------------- the thread

fn sample_thread() -> Vec<(TaskId, ThreadEntry)> {
    let exec = big_exec();
    let entry = |n: usize, minutes: i64, item: serde_json::Value| {
        let mut item = item;
        item["id"] = json!(format!("{exec}:{n}"));
        item["ts"] = json!(at(minutes));
        (TaskId::from(BIG_TASK), read::<ThreadEntry>(item))
    };
    let from = |agent: &str| json!({ "execution": exec, "agent": agent });
    vec![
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
            8,
            126,
            json!({ "kind": "agent_message", "from": from("chantier"),
                "text": "Le lot 4 est fini. La relecture a trouvé une erreur, elle est corrigée. \
                         Les lots 5 et 6 démarrent." }),
        ),
        entry(
            9,
            124,
            json!({ "kind": "document", "name": "compte-rendu-lot-4", "document_kind": "report",
                "title": "Compte rendu du lot 4",
                "summary": "Deux requêtes sur trois ont disparu de la page programme.",
                "version": 1,
                "by": { "by": "agent", "execution": exec, "agent": "lot-4-correction" } }),
        ),
    ]
}

/// The agent behind a decision, when one is named.
fn asking_agent(decision: &Decision) -> Option<String> {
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

fn thread(state: &State, card: &TaskCard) -> TaskThread {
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
    let recipient = runs_of(state, card)
        .into_iter()
        .filter(|run| run.live)
        .flat_map(|run| run.agents)
        .find(|a| a.parent.is_none() && a.status.is_live())
        .map(|a| AgentRef {
            execution: exec,
            agent: a.id,
        });
    TaskThread {
        total: entries.len(),
        entries,
        concierge: recipient.is_some(),
        recipient,
        held: state
            .decisions
            .iter()
            .filter(|d| d.task == card.id)
            .filter_map(|d| Some((d.id.clone(), d.concierge_until?)))
            .collect(),
    }
}

// ---------------------------------------------------------------- the documents

fn author(agent: &str) -> serde_json::Value {
    let label = big_agents()
        .into_iter()
        .find(|a| a.id == agent)
        .map(|a| (a.name.clone(), a.title().to_owned(), a.status.is_live()));
    let (name, label, live) = label.unwrap_or_default();
    json!({ "by": "agent", "execution": big_exec(), "agent": agent, "name": name,
            "label": label, "live": live })
}

/// `(id, title, status, who did it, who verified it, last word)`
type ItemRow = (
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
);

fn items(rows: &[ItemRow], minutes: i64) -> Vec<serde_json::Value> {
    rows.iter()
        .map(|&(id, title, status, doer, verifier, note)| {
            let mut log = Vec::new();
            let step = |by: &str, status: &str, text: &str, ago: i64| {
                json!({ "at": at(ago), "by": author(by), "status": status,
                        "text": (!text.is_empty()).then_some(text) })
            };
            if matches!(status, "doing" | "done" | "verified") {
                log.push(step(doer, "doing", "", minutes));
            }
            if matches!(status, "done" | "verified") {
                log.push(step(doer, "done", note, minutes - 20));
            }
            if status == "verified" {
                log.push(step(verifier, "verified", "", minutes - 30));
            }
            if status == "dropped" {
                log.push(step(doer, "dropped", note, minutes));
            }
            let done_by = matches!(status, "done" | "verified").then(|| author(doer));
            let agent = (!doer.is_empty()).then(|| author(doer));
            json!({ "id": id, "title": title, "status": status, "agent": agent,
                    "done_by": done_by, "log": log, "updated_at": at(minutes - 30) })
        })
        .collect()
}

fn count(items: &[DocumentItem]) -> ItemCounts {
    let mut counts = ItemCounts {
        total: items.len(),
        ..Default::default()
    };
    for item in items {
        match item.status {
            ItemStatus::Todo => counts.todo += 1,
            ItemStatus::Doing => counts.doing += 1,
            ItemStatus::Done => counts.done += 1,
            ItemStatus::Verified => counts.verified += 1,
            ItemStatus::Dropped => counts.dropped += 1,
        }
    }
    counts
}

const AUDIT: &[ItemRow] = &[
    (
        "P1",
        "Les images sont trop lourdes",
        "verified",
        "lot-1",
        "lot-1-relecture",
        "Les images passent de 4,2 Mo à 900 Ko.",
    ),
    (
        "P2",
        "Les polices bloquent l'affichage",
        "done",
        "lot-2",
        "",
        "Le texte s'affiche tout de suite.",
    ),
    (
        "P3",
        "Tout le site se charge d'un coup",
        "verified",
        "lot-3",
        "lot-3-relecture",
        "Chaque page charge son propre code.",
    ),
    (
        "P4",
        "Des requêtes partent en double",
        "verified",
        "lot-4",
        "lot-4-relecture",
        "Deux requêtes sur trois ont disparu.",
    ),
    (
        "P5",
        "Les longues listes figent la page",
        "done",
        "lot-4-correction",
        "",
        "Seules les lignes visibles sont dessinées.",
    ),
    ("P6", "Le démarrage est lent", "doing", "lot-5", "", ""),
    (
        "P7",
        "Les sessions sont redemandées à chaque page",
        "doing",
        "lot-6",
        "",
        "",
    ),
    ("P8", "Du vieux code reste chargé", "todo", "", "", ""),
    (
        "P9",
        "Les animations du menu",
        "dropped",
        "decoupage",
        "",
        "Gain trop petit pour se voir.",
    ),
];

const LOTS: &[ItemRow] = &[
    (
        "L1",
        "Alléger les images",
        "verified",
        "lot-1",
        "lot-1-relecture",
        "",
    ),
    (
        "L2",
        "Charger les polices sans bloquer",
        "done",
        "lot-2",
        "",
        "",
    ),
    (
        "L3",
        "Découper le code par page",
        "verified",
        "lot-3",
        "lot-3-relecture",
        "",
    ),
    (
        "L4",
        "Supprimer les requêtes en double",
        "verified",
        "lot-4",
        "lot-4-relecture",
        "",
    ),
    ("L5", "Accélérer le démarrage", "doing", "lot-5", "", ""),
    (
        "L6",
        "Garder les sessions en mémoire",
        "doing",
        "lot-6",
        "",
        "",
    ),
    ("L7", "Retirer le vieux code", "todo", "", "", ""),
];

fn sample_documents() -> Vec<DocumentDetail> {
    let document = |name: &str,
                    kind: &str,
                    title: &str,
                    summary: &str,
                    by: &str,
                    minutes: i64,
                    rows: &[ItemRow],
                    text: &str| {
        let mut doc: DocumentDetail = read(json!({
            "name": name, "kind": kind, "title": title, "summary": summary, "version": 1,
            "author": author(by), "updated_by": author(by), "created_at": at(minutes),
            "updated_at": at(minutes), "shown_version": 1, "text": text,
            "items": items(rows, minutes.min(200)),
        }));
        doc.summary.counts = count(&doc.items);
        doc
    };
    vec![
        document(
            "audit-performance",
            "audit",
            "Audit de performance",
            "9 points. Les images et le démarrage pèsent le plus.",
            "audit",
            YESTERDAY,
            AUDIT,
            "# Audit de performance\n\nJ'ai mesuré la page programme sur un téléphone moyen. Elle \
             met **6,8 secondes** à s'afficher. L'objectif est de passer sous 2,5 secondes.\n\n\
             ## Ce qui pèse le plus\n\n\
             - Les images : 4,2 Mo, soit deux tiers de la page.\n\
             - Le démarrage : tout le code part avant le premier affichage.\n\
             - Les requêtes : trois appels pour la même liste de sessions.\n\n\
             ## Comment j'ai mesuré\n\n\
             Cinq chargements de suite, cache vidé, et je garde la valeur du milieu.\n",
        ),
        document(
            "plan-lots",
            "plan",
            "Plan des 7 lots",
            "Un lot par sujet. Les lots 5 et 6 avancent en même temps.",
            "decoupage",
            YESTERDAY - 30,
            LOTS,
            "# Plan des 7 lots\n\nChaque lot a son worktree. Un autre agent relit le lot avant la \
             fusion.\n",
        ),
        document(
            "compte-rendu-lot-4",
            "report",
            "Compte rendu du lot 4",
            "Deux requêtes sur trois ont disparu de la page programme.",
            "lot-4-correction",
            124,
            &[],
            "# Compte rendu du lot 4\n\nLa page programme demandait trois fois la même liste. Elle \
             la demande maintenant une fois.\n\nLa relecture a trouvé une erreur : la liste \
             restait vide après un changement de langue. C'est corrigé, avec un test.\n",
        ),
    ]
}

fn sample_notes() -> Vec<TaskNote> {
    let note = |topic: &str, minutes: i64, text: &str| TaskNote {
        topic: topic.into(),
        updated_at: Some(mock_ago(minutes * 60)),
        text: text.into(),
    };
    vec![
        note(
            "mesures",
            40,
            "- Avant : 6,8 s (page programme, téléphone moyen).\n- Après le lot 4 : 3,9 s.\n",
        ),
        note(
            "pieges",
            95,
            "Les tests de sessions lisent l'heure du poste : lance-les avec `TZ=UTC`.\n",
        ),
        note(
            "commandes",
            250,
            "`npm run mesure -- programme` donne le temps d'affichage.\n",
        ),
    ]
}

// ---------------------------------------------------------------- the client

/// The "waits for another task" badge follows the dependencies.
fn block(card: &mut TaskCard) {
    card.badges.retain(|b| !matches!(b, Badge::BlockedBy(_)));
    if !card.depends_on.is_empty() {
        card.badges.push(Badge::BlockedBy(card.depends_on.len()));
    }
}

impl BoardClient for MockClient {
    fn board(&self) -> ClientResult<Vec<BoardTask>> {
        let s = self.lock();
        Ok(s.tasks
            .iter()
            .map(|card| board_task(&s, card, None))
            .chain(
                s.closed
                    .iter()
                    .map(|(card, at)| board_task(&s, card, Some(*at))),
            )
            .collect())
    }

    fn board_task(&self, task: &TaskId) -> ClientResult<BoardTask> {
        let s = self.lock();
        let (card, closed_at) = s.card(task)?;
        Ok(BoardTask {
            executions: runs(card),
            ..board_task(&s, card, closed_at)
        })
    }

    fn accept_proposal(&self, proposal: &RequestId) -> ClientResult<TaskId> {
        let edits = self
            .inbox()?
            .into_iter()
            .find(|d| &d.id == proposal)
            .and_then(|d| match d.body {
                DecisionBody::TaskProposal {
                    title,
                    description,
                    criteria,
                    ..
                } => Some(ProposalEdits {
                    title,
                    description,
                    criteria,
                }),
                _ => None,
            })
            .ok_or_else(|| ClientError::NotFound(proposal.to_string()))?;
        self.answer(
            proposal,
            AnswerRequest {
                answer: Answer::AcceptProposal(edits),
                comment: None,
            },
        )?;
        let s = self.lock();
        Ok(s.tasks.last().expect("the new task").id.clone())
    }

    fn add_task(&self, new: NewTask) -> ClientResult<TaskId> {
        let mut s = self.lock();
        let id = TaskId::from(format!("t-new-{}", s.next_id));
        s.next_id += 1;
        let project = new
            .projects
            .first()
            .map_or(api::NO_PROJECT, |p| p.as_str())
            .to_owned();
        let card = super::task(
            id.as_str(),
            &project,
            &new.title,
            "feature-standard",
            None,
            0,
            None,
            vec![],
        );
        s.details.insert(id.clone(), (new.description, Vec::new()));
        s.board.links.insert(id.clone(), new.projects);
        s.tasks.push(card);
        s.changed();
        Ok(id)
    }

    fn change_task(&self, task: &TaskId, change: TaskChange) -> ClientResult<()> {
        let mut s = self.lock();
        if let Some(title) = change.title {
            s.task_mut(task)?.title = title;
        }
        let (description, criteria) = s.details.entry(task.clone()).or_default();
        if let Some(text) = change.description {
            *description = text;
        }
        if let Some(list) = change.criteria {
            *criteria = list;
        }
        s.changed();
        Ok(())
    }

    fn link_projects(&self, task: &TaskId, projects: Vec<ProjectId>) -> ClientResult<()> {
        let mut s = self.lock();
        let main = projects.first().map_or(api::NO_PROJECT, |p| p.as_str());
        let card = s.task_mut(task)?;
        card.project = ProjectId::from(main);
        card.project_name = mock_project_name(main);
        s.board.links.insert(task.clone(), projects);
        s.changed();
        Ok(())
    }

    fn order_tasks(&self, tasks: Vec<TaskId>) -> ClientResult<()> {
        let mut s = self.lock();
        s.tasks
            .sort_by_key(|card| tasks.iter().position(|t| t == &card.id));
        s.changed();
        Ok(())
    }

    fn schedule_task(&self, task: &TaskId, at: &str, options: LaunchOptions) -> ClientResult<()> {
        let at = api::parse_local_time(at, Timestamp::now())?;
        let mut s = self.lock();
        let card = s.task_mut(task)?;
        card.badges.retain(|b| !matches!(b, Badge::Scheduled(_)));
        card.badges.push(Badge::Scheduled(at));
        card.orchestration = options.orchestration;
        s.changed();
        Ok(())
    }

    fn unschedule_task(&self, task: &TaskId) -> ClientResult<()> {
        let mut s = self.lock();
        s.task_mut(task)?
            .badges
            .retain(|b| !matches!(b, Badge::Scheduled(_)));
        s.changed();
        Ok(())
    }

    fn add_dependency(&self, task: &TaskId, on: &TaskId) -> ClientResult<()> {
        let mut s = self.lock();
        let card = s.task_mut(task)?;
        if !card.depends_on.contains(on) {
            card.depends_on.push(on.clone());
        }
        block(card);
        s.changed();
        Ok(())
    }

    fn remove_dependency(&self, task: &TaskId, on: &TaskId) -> ClientResult<()> {
        let mut s = self.lock();
        let card = s.task_mut(task)?;
        card.depends_on.retain(|t| t != on);
        block(card);
        s.changed();
        Ok(())
    }

    fn deletion_preview(&self, task: &TaskId) -> ClientResult<DeletionPreview> {
        let s = self.lock();
        let (card, _) = s.card(task)?;
        let running = card
            .status
            .is_some_and(|st| !api::is_final(st) && st != ExecutionStatus::Interrupted);
        let mut at_risk = Vec::new();
        if card.id.as_str() == BIG_TASK {
            for (branch, commits) in [(LOT_5, 4), (LOT_6, 2)] {
                at_risk.push(WorkAtRisk {
                    repo: "front".into(),
                    kind: RiskKind::UnmergedCommits,
                    target: branch.into(),
                    count: Some(commits),
                });
            }
        }
        if running {
            at_risk.push(WorkAtRisk {
                repo: "front".into(),
                kind: RiskKind::UncommittedFiles,
                target: format!("hp/{}", card.id),
                count: Some(3),
            });
        }
        Ok(DeletionPreview {
            token: format!("demo-{}", at_risk.len()),
            needs_confirmation: running || !at_risk.is_empty(),
            running: if running { runs(card) } else { Vec::new() },
            at_risk,
            pull_requests: Vec::new(),
            files: s.task_files.iter().filter(|(t, _)| t == task).count(),
        })
    }

    fn delete_task(&self, task: &TaskId, _token: &str) -> ClientResult<DeletionReport> {
        let mut s = self.lock();
        s.card(task)?;
        s.tasks.retain(|t| &t.id != task);
        s.closed.retain(|(t, _)| &t.id != task);
        s.decisions.retain(|d| &d.task != task);
        s.changed();
        Ok(DeletionReport::default())
    }

    fn thread(&self, task: &TaskId) -> ClientResult<TaskThread> {
        let s = self.lock();
        let (card, _) = s.card(task)?;
        Ok(thread(&s, card))
    }

    fn write_to_task(
        &self,
        task: &TaskId,
        message: OutgoingMessage,
        to: Option<AgentRef>,
    ) -> ClientResult<Written> {
        let mut s = self.lock();
        let (card, _) = s.card(task)?;
        let to = to.or_else(|| thread(&s, card).recipient);
        let Some(to) = to else {
            return Err(ClientError::Api {
                code: "nobody_to_write_to".into(),
                message: "no agent works on this task".into(),
            });
        };
        let attachments = message
            .images
            .iter()
            .map(|image| honeypot_core::Attachment {
                id: image.name.clone(),
                media_type: image.media_type.clone(),
                size: image.bytes.len() as u64,
                file: image.name.clone(),
            })
            .collect();
        s.board.push(
            task,
            ThreadItem::Message {
                from: Actor::Human,
                to: Some(to.clone()),
                text: message.text,
                attachments,
                delivered: true,
            },
        );
        s.board.push(
            task,
            ThreadItem::AgentMessage {
                from: to.clone(),
                text: "(réponse simulée de l'agent)".into(),
            },
        );
        s.changed();
        Ok(Written {
            to: Some(to),
            answered: None,
            delivery: MessageDelivery::Immediate,
        })
    }

    fn task_agents(&self, task: &TaskId) -> ClientResult<Vec<RunAgents>> {
        let s = self.lock();
        let (card, _) = s.card(task)?;
        Ok(runs_of(&s, card))
    }

    fn documents(&self, task: &TaskId) -> ClientResult<Vec<DocumentSummary>> {
        let s = self.lock();
        s.card(task)?;
        if task.as_str() != BIG_TASK {
            return Ok(Vec::new());
        }
        Ok(s.board
            .documents
            .iter()
            .map(|d| d.summary.clone())
            .collect())
    }

    fn document(&self, task: &TaskId, name: &str) -> ClientResult<DocumentDetail> {
        self.lock()
            .board
            .documents
            .iter()
            .find(|d| task.as_str() == BIG_TASK && d.summary.name == name)
            .cloned()
            .ok_or_else(|| ClientError::NotFound(name.to_owned()))
    }

    fn set_item(
        &self,
        _task: &TaskId,
        document: &str,
        item: &str,
        status: ItemStatus,
        note: Option<String>,
    ) -> ClientResult<()> {
        self.change_item(document, item, |found| {
            found.status = status;
            found.log.push(ItemLog {
                at: Timestamp::now(),
                by: Author::default(),
                status: Some(status),
                text: note,
            });
        })
    }

    fn comment_item(
        &self,
        _task: &TaskId,
        document: &str,
        item: &str,
        text: &str,
    ) -> ClientResult<()> {
        self.change_item(document, item, |found| {
            found.log.push(ItemLog {
                at: Timestamp::now(),
                by: Author::default(),
                status: None,
                text: Some(text.to_owned()),
            });
        })
    }

    fn notes(&self, task: &TaskId) -> ClientResult<Vec<TaskNote>> {
        Ok(if task.as_str() == BIG_TASK {
            sample_notes()
        } else {
            Vec::new()
        })
    }
}

impl MockClient {
    fn change_item(
        &self,
        document: &str,
        item: &str,
        change: impl FnOnce(&mut DocumentItem),
    ) -> ClientResult<()> {
        let mut s = self.lock();
        let doc = s
            .board
            .documents
            .iter_mut()
            .find(|d| d.summary.name == document)
            .ok_or_else(|| ClientError::NotFound(document.to_owned()))?;
        let found = doc
            .items
            .iter_mut()
            .find(|i| i.id == item)
            .ok_or_else(|| ClientError::NotFound(item.to_owned()))?;
        change(found);
        doc.summary.counts = count(&doc.items);
        s.changed();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_big_task_counts_its_lots_and_its_agents() {
        let client = MockClient::new();
        let task = client.board_task(&TaskId::from(BIG_TASK)).unwrap();
        let progress = task.progress.unwrap();
        assert_eq!((progress.done, progress.total), (4, 7));
        assert_eq!(task.agents, 4);
        assert_eq!(task.projects.len(), 2);
        assert_eq!(task.executions.len(), 1);
        let audit = client.document(&task.id, "audit-performance").unwrap();
        assert_eq!(audit.summary.counts.handled(), 6);
        assert_eq!(audit.summary.counts.verified, 3);
    }

    #[test]
    fn a_decision_reads_as_a_question_of_the_thread_then_as_answered() {
        let client = MockClient::new();
        let task = TaskId::from(BIG_TASK);
        let waiting = |client: &MockClient| {
            client
                .thread(&task)
                .unwrap()
                .entries
                .iter()
                .filter(|e| matches!(&e.item, ThreadItem::Question { answer: None, .. }))
                .count()
        };
        assert_eq!(waiting(&client), 1);
        client
            .answer(
                &RequestId::from("req-lot6"),
                AnswerRequest {
                    answer: Answer::Reply("Oui, 5 minutes".into()),
                    comment: None,
                },
            )
            .unwrap();
        assert_eq!(waiting(&client), 0);
        assert!(client.thread(&task).unwrap().entries.iter().any(|e| {
            matches!(&e.item, ThreadItem::Question { answer: Some(a), .. }
                if a.answer == HumanAnswer::Reply { text: "Oui, 5 minutes".into() })
        }));
    }

    #[test]
    fn a_verified_item_changes_the_counts() {
        let client = MockClient::new();
        let task = TaskId::from(BIG_TASK);
        client
            .set_item(&task, "audit-performance", "P2", ItemStatus::Verified, None)
            .unwrap();
        let docs = client.documents(&task).unwrap();
        assert_eq!(docs[0].counts.verified, 4);
    }

    #[test]
    fn every_demo_task_has_a_thread_and_a_deleted_one_is_gone() {
        let client = MockClient::new();
        for task in client.board().unwrap() {
            assert!(!client.thread(&task.id).unwrap().entries.is_empty());
        }
        let task = TaskId::from(BIG_TASK);
        let preview = client.deletion_preview(&task).unwrap();
        assert!(preview.needs_confirmation);
        client.delete_task(&task, &preview.token).unwrap();
        assert!(client.board_task(&task).is_err());
    }
}
