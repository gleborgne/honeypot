//! What happens in a task now, read from memory: its agents, its worktrees, what is being done.

use std::path::PathBuf;

use honeypot_core::projection::TaskRecord;
use honeypot_core::{ExecutionId, WorkMode};
use serde::Serialize;

use crate::core::Core;

#[derive(Serialize)]
pub struct Doing {
    execution: ExecutionId,
    agent: String,
    text: String,
}

/// A worktree the task still holds, for one repository.
#[derive(Serialize)]
pub struct WorktreeView {
    /// The name an agent gave it; `null` for the one of the run itself.
    name: Option<String>,
    repo: String,
    branch: Option<String>,
    path: PathBuf,
    /// The agents at work in it.
    agents: Vec<WorktreeAgent>,
}

#[derive(Serialize)]
pub struct WorktreeAgent {
    id: String,
    label: Option<String>,
}

#[derive(Default)]
pub struct Activity {
    pub agents: usize,
    /// A worktree over several repositories counts once.
    pub worktrees: usize,
    /// One line for each of its repositories.
    pub worktree_list: Vec<WorktreeView>,
    pub doing: Option<Doing>,
}

pub fn activity(core: &Core, record: &TaskRecord) -> Activity {
    let mut found = Activity::default();
    for run in &record.executions {
        let mut live = core.engine.agents(&run.execution);
        live.retain(|a| a.status.is_live());
        let within = |worktree: Option<&str>, repo: &str| {
            live.iter()
                .filter(|a| a.worktree.as_deref() == worktree)
                .filter(|a| a.repo.as_deref().is_none_or(|r| r == repo))
                .map(|a| WorktreeAgent {
                    id: a.id.to_string(),
                    label: a.label.clone(),
                })
                .collect()
        };
        if !record.is_closed()
            && let Some((workspace, worktrees)) = core.read_exec(&run.execution, |state| {
                let workspace = state
                    .workspace
                    .as_ref()
                    .filter(|w| {
                        run.origin.is_none() && w.mode == WorkMode::Worktree && !w.repos.is_empty()
                    })
                    .cloned();
                let worktrees = state
                    .worktrees
                    .iter()
                    .filter(|w| !w.integrated)
                    .cloned()
                    .collect::<Vec<_>>();
                (workspace, worktrees)
            })
        {
            // A run started by an agent works in the worktree of that agent.
            if let Some(own) = workspace {
                found.worktrees += 1;
                found
                    .worktree_list
                    .extend(own.repos.into_iter().map(|r| WorktreeView {
                        name: None,
                        agents: within(None, &r.name),
                        repo: r.name,
                        branch: r.branch,
                        path: r.workdir,
                    }));
            }
            for tree in worktrees {
                found.worktrees += 1;
                for r in tree.repos {
                    found.worktree_list.push(WorktreeView {
                        name: Some(tree.name.clone()),
                        agents: within(Some(&tree.name), &r.name),
                        repo: r.name,
                        branch: Some(r.branch),
                        path: r.workdir,
                    });
                }
            }
        }
        found.agents += live.len();
        live.sort_by_key(|a| a.parent.is_some());
        if found.doing.is_none() {
            found.doing = live.into_iter().find_map(|a| {
                Some(Doing {
                    execution: run.execution.clone(),
                    text: a.progress?.step?,
                    agent: a.id.to_string(),
                })
            });
        }
    }
    found
}
