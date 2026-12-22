//! Named worktrees: copies of the code an agent asks for, for itself or for the agents it
//! creates, so agents that write do not walk on each other.
//!
//! Each one is a set of git worktrees (one per repository) in the task's folder, on its own
//! branch, starting from the last commit of the caller. It is journaled before it is
//! created: a crash can leave an unfinished line, never an unknown folder or branch.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use honeypot_core::projection::{WorkspaceRecord, WorktreeRecord};
use honeypot_core::{ExecutionEvent, WorkMode, WorktreeRepo};
use honeypot_git::Repo;

use crate::sync::lock;
use crate::tools::{AgentId, ToolError, ToolErrorCode};
use crate::workspace::{Workspace, WorkspaceMode, WorktreeSet};

use super::ctx::ExecutionCtx;

/// Worktrees agents may create in one run.
const MAX_WORKTREES: usize = 20;
/// Paths below a worktree are already long.
const MAX_NAME: usize = 24;
/// Names of the worktrees of the runs themselves ([`TaskLayout::run_worktree_name`]).
const RUN_PREFIX: &str = "run-";

/// Where an agent works.
#[derive(Debug, Clone)]
pub(crate) struct Place {
    pub workspace: Arc<Workspace>,
    /// `None`: the workspace of the run.
    pub worktree: Option<String>,
}

impl Place {
    /// The branch of a named worktree, the same in every repository.
    pub fn branch(&self) -> Option<String> {
        self.worktree.as_ref()?;
        self.workspace.repos().first()?.branch.clone()
    }
}

/// How to call a new worktree.
pub(crate) enum Naming {
    /// This name; the worktree is returned when the run already has it.
    Exact(String),
    /// A free name close to this text.
    Like(String),
}

/// The worktree to create.
pub(crate) struct NewWorktree {
    pub naming: Naming,
    /// Empty: every repository of the caller.
    pub repos: Vec<String>,
    /// Revision to start from. Absent: the last commit of the caller, who must have
    /// committed everything.
    pub base: Option<String>,
}

fn internal(e: impl std::fmt::Display) -> ToolError {
    ToolError::new(ToolErrorCode::Internal, e.to_string())
}

fn check_name(name: &str) -> Result<(), ToolError> {
    let valid = !name.is_empty()
        && name.len() <= MAX_NAME
        && !name.starts_with('-')
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    if !valid {
        return Err(ToolError::invalid(format!(
            "invalid worktree name {name:?}: use lowercase letters, digits and `-`, \
             {MAX_NAME} characters at most"
        )));
    }
    if name.starts_with(RUN_PREFIX) || matches!(name, "same" | "new") {
        return Err(ToolError::invalid(format!(
            "the worktree name {name:?} is reserved"
        )));
    }
    Ok(())
}

/// A valid name close to `text`, with room for a number.
fn slug(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        if out.len() >= MAX_NAME - 4 {
            break;
        }
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    let out = out.trim_end_matches('-');
    if check_name(out).is_ok() {
        out.to_owned()
    } else {
        "agent".to_owned()
    }
}

/// Creates a worktree for `caller`. The boolean is true when the run already had it.
///
/// The work goes on to its end even if the caller stops waiting: the journal and the disk
/// always agree.
pub(crate) async fn create(
    ctx: &Arc<ExecutionCtx>,
    caller: &AgentId,
    new: NewWorktree,
) -> Result<(Place, bool), ToolError> {
    let (ctx, caller) = (Arc::clone(ctx), caller.clone());
    // The `setup` command of a repository can be long.
    tokio::task::spawn_blocking(move || create_blocking(&ctx, &caller, new))
        .await
        .map_err(internal)?
}

fn create_blocking(
    ctx: &ExecutionCtx,
    caller: &AgentId,
    new: NewWorktree,
) -> Result<(Place, bool), ToolError> {
    let from = ctx
        .with_agent(caller, |e| Arc::clone(&e.place.workspace))
        .ok_or_else(|| ToolError::not_found(format!("agent {caller}")))?;
    if let Naming::Exact(name) = &new.naming {
        check_name(name)?;
        if lock(&ctx.worktrees).contains_key(name) {
            return Ok((ctx.named_place(name)?, true));
        }
    }
    let bases = bases(&from, &new)?;
    let selected: Vec<String> = bases.keys().cloned().collect();
    let sources: Vec<PathBuf> = selected
        .iter()
        .map(|name| from.repo(name).map(|r| r.source.clone()))
        .collect::<Result<_, _>>()?;
    let name = reserve(ctx, &new.naming, &sources)?;

    let dir = ctx.folder.worktree(&name);
    let branch = Repo::task_branch(ctx.folder.name(), &name);
    let result = ctx
        .append(ExecutionEvent::WorktreeCreated {
            name: name.clone(),
            agent: Some(caller.to_string()),
            repos: bases
                .iter()
                .map(|(repo, base)| WorktreeRepo {
                    name: repo.clone(),
                    branch: branch.clone(),
                    workdir: dir.join(repo),
                    base: base.clone(),
                })
                .collect(),
        })
        .and_then(|()| {
            Workspace::prepare(
                WorkspaceMode::Worktree,
                &ctx.resolved.project.repos,
                Some(&selected),
                &WorktreeSet {
                    dir: &dir,
                    branch: &branch,
                    bases,
                },
                &ctx.folder.run_dir(&ctx.id),
            )
        });
    match result {
        Ok(workspace) => {
            let workspace = Arc::new(workspace);
            lock(&ctx.worktrees).insert(name.clone(), Some(Arc::clone(&workspace)));
            let place = Place {
                workspace,
                worktree: Some(name),
            };
            Ok((place, false))
        }
        Err(e) => {
            // `prepare` already removed what it had created.
            forget(ctx, &name);
            Err(e.into())
        }
    }
}

/// The commit each repository starts from.
fn bases(from: &Workspace, new: &NewWorktree) -> Result<BTreeMap<String, String>, ToolError> {
    let names: Vec<String> = if new.repos.is_empty() {
        from.repos().iter().map(|r| r.name.clone()).collect()
    } else {
        new.repos.clone()
    };
    if names.is_empty() {
        return Err(ToolError::refused("this run works on no repository"));
    }
    let mut out = BTreeMap::new();
    for name in names {
        let git = Repo::open(&from.repo(&name)?.workdir).map_err(internal)?;
        let base = match &new.base {
            Some(rev) if rev.starts_with('-') => None,
            Some(rev) => git.resolve(rev).map_err(internal)?,
            None => {
                if git.has_uncommitted_changes().map_err(internal)? {
                    return Err(ToolError::refused(format!(
                        "repository {name:?} has changes that are not committed: a new \
                         worktree would not contain them. Commit them first, or give a `base` \
                         to `create_worktree`"
                    )));
                }
                git.head().map_err(internal)?
            }
        };
        let base = base.ok_or_else(|| match &new.base {
            Some(rev) => ToolError::invalid(format!("repository {name:?} has no commit {rev:?}")),
            None => ToolError::refused(format!("repository {name:?} has no commit yet")),
        })?;
        out.insert(name, base);
    }
    Ok(out)
}

/// Takes a name nobody uses: neither this run, nor another run of the task, nor a branch
/// left in one of the repositories.
fn reserve(ctx: &ExecutionCtx, naming: &Naming, sources: &[PathBuf]) -> Result<String, ToolError> {
    let mut worktrees = lock(&ctx.worktrees);
    if worktrees.len() >= MAX_WORKTREES {
        return Err(ToolError::refused(format!(
            "this run already has {MAX_WORKTREES} worktrees, the maximum: use one of them"
        )));
    }
    let taken = |name: &str| -> Result<bool, ToolError> {
        if worktrees.contains_key(name) || ctx.folder.worktree(name).exists() {
            return Ok(true);
        }
        let branch = format!("refs/heads/{}", Repo::task_branch(ctx.folder.name(), name));
        for source in sources {
            let git = Repo::open(source).map_err(internal)?;
            if git.resolve(&branch).map_err(internal)?.is_some() {
                return Ok(true);
            }
        }
        Ok(false)
    };
    let name = match naming {
        Naming::Exact(name) => {
            if taken(name)? {
                return Err(ToolError::refused(format!(
                    "the worktree name {name:?} is already used in this task: choose another one"
                )));
            }
            name.clone()
        }
        Naming::Like(text) => {
            let stem = slug(text);
            let mut name = stem.clone();
            let mut n = 1;
            while taken(&name)? {
                n += 1;
                name = format!("{stem}-{n}");
            }
            name
        }
    };
    worktrees.insert(name.clone(), None);
    Ok(name)
}

fn forget(ctx: &ExecutionCtx, name: &str) {
    lock(&ctx.worktrees).remove(name);
    if let Err(e) = ctx.append(ExecutionEvent::WorktreeRemoved {
        name: name.to_owned(),
    }) {
        tracing::warn!(worktree = name, error = %e, "journaling a removed worktree");
    }
}

/// Removes a worktree nobody worked in.
pub(crate) async fn discard(ctx: &Arc<ExecutionCtx>, place: Place) {
    let Some(name) = place.worktree else {
        return;
    };
    let ctx = Arc::clone(ctx);
    let done = tokio::task::spawn_blocking(move || {
        place.workspace.discard();
        forget(&ctx, &name);
    });
    if let Err(e) = done.await {
        tracing::warn!(error = %e, "removing an unused worktree");
    }
}

impl ExecutionCtx {
    /// The place of the run itself.
    pub fn run_place(&self) -> Place {
        Place {
            workspace: Arc::clone(&self.workspace),
            worktree: None,
        }
    }

    /// The worktree `name` of this run.
    pub fn named_place(&self, name: &str) -> Result<Place, ToolError> {
        match lock(&self.worktrees).get(name) {
            Some(Some(workspace)) => Ok(Place {
                workspace: Arc::clone(workspace),
                worktree: Some(name.to_owned()),
            }),
            Some(None) => Err(ToolError::refused(format!(
                "the worktree {name:?} is still being created: try again in a moment"
            ))),
            None => Err(ToolError::not_found(format!(
                "worktree {name:?}: create it with `create_worktree`, or ask for `new`"
            ))),
        }
    }

    /// Takes back the worktrees of an interrupted run. One that is gone is left out: only
    /// the agents that ask for it are concerned.
    pub fn reopen_worktrees(&self, records: &[WorktreeRecord]) {
        for record in records {
            let as_workspace = WorkspaceRecord {
                mode: WorkMode::Worktree,
                repos: record.repos.iter().map(Into::into).collect(),
            };
            match Workspace::reopen(
                &as_workspace,
                &self.resolved.project.repos,
                &self.folder.run_dir(&self.id),
            ) {
                Ok(workspace) => {
                    lock(&self.worktrees).insert(record.name.clone(), Some(Arc::new(workspace)));
                }
                Err(e) => {
                    tracing::warn!(worktree = %record.name, error = %e, "cannot reopen a worktree");
                }
            }
        }
    }

    /// The directories of the agent `id`: those it may write in, then those it only reads.
    pub fn dirs_of(&self, id: &AgentId) -> Option<(Vec<PathBuf>, Vec<PathBuf>)> {
        let (place, workdir, artifacts, team) = self.with_agent(id, |e| {
            (
                e.place.clone(),
                e.workdir.clone(),
                e.scope.artifacts.root_dir().to_path_buf(),
                Arc::clone(&e.team),
            )
        })?;
        let mut write: Vec<PathBuf> = place
            .workspace
            .repos()
            .iter()
            .map(|r| r.workdir.clone())
            .collect();
        if !write.contains(&workdir) {
            write.push(workdir);
        }
        // The whole artifacts folder: shared artifacts (`task.md`…) sit at its root,
        // a sub-orchestration's own ones in a sub-folder.
        let mut read = vec![artifacts];
        // The repositories its worktree does not have.
        read.extend(
            self.workspace
                .repos()
                .iter()
                .filter(|r| place.workspace.repo(&r.name).is_err())
                .map(|r| r.workdir.clone()),
        );
        // What the runs it started produced.
        read.extend(team.runs().iter().map(|run| self.folder.run_artifacts(run)));
        Some((write, read))
    }
}

#[cfg(test)]
mod tests {
    use honeypot_store::TaskLayout;

    use super::*;

    #[test]
    fn names_are_short_and_safe() {
        for ok in ["api", "query-audit", "v2"] {
            assert!(check_name(ok).is_ok(), "{ok}");
        }
        for bad in ["", "../x", "A", "a b", "-x", "run-1234", "new", "same"] {
            assert!(check_name(bad).is_err(), "{bad}");
        }
        assert_eq!(slug("Query audit!"), "query-audit");
        assert_eq!(slug("Éa"), "a");
        assert_eq!(slug("run-12"), "agent");
        assert_eq!(slug("…"), "agent");
        assert!(slug(&"long ".repeat(20)).len() <= MAX_NAME - 4);
        // The run's own worktree can never be asked for by name.
        let run = TaskLayout::run_worktree_name(&honeypot_core::ExecutionId::new());
        assert!(run.starts_with(RUN_PREFIX));
    }
}
