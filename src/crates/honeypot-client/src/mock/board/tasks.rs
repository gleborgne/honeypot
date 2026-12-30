//! The demo cards as board tasks, with their progress and runs.

use super::*;
use crate::mock::{State, exec_id, mock_ago, mock_project_name};
use honeypot_core::{
    DocumentKind, ItemCounts, ItemStatus, KanbanColumn, PlanStatus, PlanStep, TaskId,
};
use jiff::Timestamp;

/// `(done, total)` the way the service counts: the items of the plans, else the steps.
pub(super) fn progress(state: &State, card: &TaskCard) -> Option<TaskProgress> {
    if card.id.as_str() == BIG_TASK {
        let mut all = ItemCounts::default();
        let mut steps = Vec::new();
        for doc in &state.board.documents {
            if doc.summary.kind == DocumentKind::Plan {
                all.total += doc.summary.counts.total;
                all.done += doc.summary.counts.handled();
                steps.extend(doc.items.iter().map(|item| PlanStep {
                    result: None,
                    title: item.title.clone(),
                    status: match item.status {
                        ItemStatus::Todo => PlanStatus::Pending,
                        ItemStatus::Doing => PlanStatus::InProgress,
                        _ => PlanStatus::Completed,
                    },
                }));
            }
        }
        let doing = steps.iter().find(|s| s.status == PlanStatus::InProgress);
        return Some(TaskProgress {
            done: all.done,
            total: all.total,
            current: doing.map(|s| s.title.clone()),
            steps,
        });
    }
    card.status.map(|_| TaskProgress {
        done: card.steps_done,
        total: card.steps_total,
        current: card.current_step.clone(),
        steps: Vec::new(),
    })
}

pub(super) fn doing(card: &TaskCard) -> Option<Doing> {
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

/// The branch of each worktree, named after the task.
fn branches(card: &TaskCard) -> Vec<String> {
    let slug = match card.id.as_str() {
        BIG_TASK => {
            return ["images", "refacto-hooks", "run-01"]
                .map(|name| format!("hp/refacto-perf-vague-2/{name}"))
                .into();
        }
        "t-azure" => "import-ado",
        id => id.trim_start_matches("t-"),
    };
    let started = card.status.is_some();
    started.then(|| format!("hp/{slug}")).into_iter().collect()
}

/// The worktrees of [`BIG_TASK`] with their agents, and the one of each run at work.
fn worktree_list(state: &State, card: &TaskCard) -> Vec<TaskWorktree> {
    let tree = |name: Option<&str>, branch: String, agents: Vec<WorktreeAgent>| TaskWorktree {
        name: name.map(str::to_owned),
        repo: match card.project.as_str() {
            api::NO_PROJECT => "app".into(),
            project => project.to_owned(),
        },
        path: format!("C:/Users/demo/HoneyPot/{branch}"),
        branch: Some(branch),
        agents,
    };
    let live = |agent: &&TaskAgent| agent.status.is_live();
    let known = |agent: &TaskAgent| WorktreeAgent {
        id: agent.id.clone(),
        label: agent.label.clone(),
    };
    let runs = runs_of(state, card);
    let agents: Vec<&TaskAgent> = runs.iter().flat_map(|r| &r.agents).filter(live).collect();
    match (card.id.as_str(), card.status) {
        (BIG_TASK, _) => [Some("images"), Some("refacto-hooks"), None]
            .into_iter()
            .zip(branches(card))
            .map(|(name, branch)| {
                let inside = |a: &&&TaskAgent| a.worktree.as_deref() == name;
                let agents = agents.iter().filter(inside).map(|a| known(a)).collect();
                tree(name, branch, agents)
            })
            .collect(),
        (_, Some(ExecutionStatus::Succeeded | ExecutionStatus::Cancelled) | None) => Vec::new(),
        _ => branches(card)
            .into_iter()
            .map(|branch| tree(None, branch, agents.iter().map(|a| known(a)).collect()))
            .collect(),
    }
}

fn agent_count(state: &State, card: &TaskCard) -> usize {
    runs_of(state, card)
        .iter()
        .flat_map(|run| &run.agents)
        .filter(|a| a.status.is_live())
        .count()
}

pub(super) fn board_task(
    state: &State,
    card: &TaskCard,
    closed_at: Option<Timestamp>,
) -> BoardTask {
    let (description, success_criteria) = state.details.get(&card.id).cloned().unwrap_or_default();
    let links = state.board.links.get(&card.id).cloned().unwrap_or_else(|| {
        let main = Some(card.project.clone()).filter(|p| p.as_str() != api::NO_PROJECT);
        main.into_iter().collect::<Vec<_>>().into()
    });
    let projects = links.scope(&state.tree);
    let documents = known(state, card);
    let scheduled = card.badges.iter().find_map(|b| match b {
        Badge::Scheduled(at) => Some(Scheduled { at: *at }),
        _ => None,
    });
    let agents = agent_count(state, card);
    let runs = KanbanColumn::of_task(card.status, agents > 0);
    let agent_review = state.agent_review.of(&card.id);
    let updated_at = card
        .activity
        .last_event_at
        .unwrap_or_else(|| mock_ago(26 * 3600));
    BoardTask {
        recap: None,
        edition: Default::default(),
        points: points::views(state, card),
        id: card.id.clone(),
        project_name: projects.first().map(|p| mock_project_name(p.as_str())),
        projects,
        own_projects: links.projects,
        group_names: links
            .groups
            .iter()
            .map(|g| state.tree.name(g).unwrap_or(g.as_str()).to_owned())
            .collect(),
        groups: links.groups,
        title: card.title.clone(),
        description,
        success_criteria,
        ticket_url: card.ticket.clone(),
        depends_on: card.depends_on.clone(),
        blocked: card
            .badges
            .iter()
            .any(|b| matches!(b, Badge::BlockedBy(n) if *n > 0)),
        column: agent_review.map_or(runs, |review| review.column(runs)),
        agent_review: agent_review.cloned().map(Box::new),
        latest_execution: card.status.map(|_| exec_id(card.id.as_str())),
        status: card.status,
        created_at: card
            .activity
            .started_at
            .unwrap_or_else(|| mock_ago(28 * 3600)),
        updated_at,
        ended_at: None,
        todo_rank: card
            .status
            .is_none()
            .then(|| state.tasks.iter().position(|t| t.id == card.id))
            .flatten(),
        scheduled,
        closed_at,
        snoozed_at: state.snoozed.get(&card.id).map(|(at, _)| *at),
        snoozed_until: state.snoozed.get(&card.id).map(|(_, until)| *until),
        pinned_at: state.pinned.get(&card.id).copied(),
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
        document_names: documents
            .iter()
            .map(|doc| DocumentName {
                version: doc.summary.version,
                execution: doc
                    .summary
                    .updated_by
                    .actor
                    .agent()
                    .map(|a| a.execution.clone()),
                conclusion: doc.summary.summary.clone(),
                name: doc.summary.name.clone(),
                title: doc.summary.title.clone(),
                published_at: Some(doc.summary.updated_at),
                report: doc.summary.latest_report.then(|| ReportBrief {
                    summary: doc.summary.summary.clone(),
                    unread: (doc.summary.read_version)
                        .is_none_or(|read| read < doc.summary.version),
                    changes_since: doc.summary.changes_since,
                }),
            })
            .collect(),
        branches: branches(card),
        progress: progress(state, card),
        agents,
        worktrees: match (card.id.as_str(), card.status) {
            (BIG_TASK, _) => 3,
            (_, Some(ExecutionStatus::Succeeded | ExecutionStatus::Cancelled) | None) => 0,
            _ => 1,
        },
        worktree_list: worktree_list(state, card),
        doing: doing(card),
        glance: super::glance::glance(state, card),
        executions: Vec::new(),
    }
}

pub(super) fn runs(card: &TaskCard) -> Vec<TaskRun> {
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
    pub(in crate::mock) fn card(
        &self,
        task: &TaskId,
    ) -> ClientResult<(&TaskCard, Option<Timestamp>)> {
        self.tasks
            .iter()
            .map(|card| (card, None))
            .chain(self.closed.iter().map(|(card, at)| (card, Some(*at))))
            .find(|(card, _)| &card.id == task)
            .ok_or_else(|| ClientError::NotFound(task.to_string()))
    }
}
