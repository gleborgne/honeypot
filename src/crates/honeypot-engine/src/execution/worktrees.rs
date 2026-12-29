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
use honeypot_git::{Merge, Repo};

use crate::permissions::PolicyVerdict;
use crate::sync::lock;
use crate::tools::{AgentId, RepoMerge, ToolError, ToolErrorCode};
use crate::workspace::{Workspace, WorkspaceMode, WorktreeSet};

use super::ctx::ExecutionCtx;
use super::planned;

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

/// A worktree agents asked for.
#[derive(Debug)]
pub(crate) struct NamedWorktree {
    /// Running id of the agent that asked for it.
    creator: Option<AgentId>,
    state: State,
    /// How many times a conflict stopped its merge.
    stopped: u32,
}

#[derive(Debug, Clone)]
enum State {
    Creating,
    Ready(Arc<Workspace>),
    /// Being merged: nobody starts working in it.
    Merging,
    /// Merged: only its branch is left.
    Integrated,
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
    let name = reserve(ctx, caller, &new.naming, &sources)?;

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
            .map_err(crate::error::EngineError::from)
        });
    match result {
        Ok(workspace) => {
            let workspace = Arc::new(workspace);
            ctx.set_worktree(&name, State::Ready(Arc::clone(&workspace)));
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
fn reserve(
    ctx: &ExecutionCtx,
    caller: &AgentId,
    naming: &Naming,
    sources: &[PathBuf],
) -> Result<String, ToolError> {
    let mut worktrees = lock(&ctx.worktrees);
    let on_disk = worktrees
        .values()
        .filter(|w| !matches!(w.state, State::Integrated))
        .count();
    if on_disk >= MAX_WORKTREES {
        return Err(ToolError::refused(format!(
            "this run already has {MAX_WORKTREES} worktrees, the maximum: use one of them, or \
             merge one with `integrate_worktree`"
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
    let reserved = NamedWorktree {
        creator: Some(caller.clone()),
        state: State::Creating,
        stopped: 0,
    };
    worktrees.insert(name.clone(), reserved);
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

/// What [`integrate`] did in each repository.
pub(crate) struct Integration {
    pub branch: String,
    pub repos: BTreeMap<String, RepoMerge>,
    /// Everything is merged and the worktree is gone.
    pub integrated: bool,
}

/// Merges the worktree `name` into the files of `caller`, then removes it. A conflict leaves
/// its repository as it was; calling again goes on with what is left.
///
/// Like [`create`], it goes on to its end even if the caller stops waiting. `alone`: HoneyPot
/// merges in the place of `caller`, whose rights do not matter.
pub(crate) async fn integrate(
    ctx: &Arc<ExecutionCtx>,
    caller: &AgentId,
    name: &str,
    alone: bool,
) -> Result<Integration, ToolError> {
    // The code of a point is that of its worktree, not of the merge.
    ctx.settle_point_marks().await;
    let (ctx, caller, name) = (Arc::clone(ctx), caller.clone(), name.to_owned());
    tokio::task::spawn_blocking(move || integrate_blocking(&ctx, &caller, &name, alone))
        .await
        .map_err(internal)?
}

fn integrate_blocking(
    ctx: &ExecutionCtx,
    caller: &AgentId,
    name: &str,
    alone: bool,
) -> Result<Integration, ToolError> {
    let into = ctx
        .with_agent(caller, |e| e.place.clone())
        .ok_or_else(|| ToolError::not_found(format!("agent {caller}")))?;
    let from = ctx.reserve_merge(caller, &into, name)?;
    let result = merge_all(
        ctx,
        (!alone).then_some(caller),
        &from.workspace,
        &into.workspace,
        name,
    );
    let integrated = matches!(&result, Ok(repos) if repos.values().all(RepoMerge::is_done));
    if !integrated {
        ctx.set_worktree(name, State::Ready(Arc::clone(&from.workspace)));
    }
    let repos = result?;
    if integrated {
        // Journaled first: a folder left by a crash goes with the task.
        let journaled = ctx.append(ExecutionEvent::WorktreeIntegrated {
            name: name.to_owned(),
            agent: (!alone).then(|| caller.to_string()),
        });
        ctx.set_worktree(name, State::Integrated);
        journaled?;
        from.workspace.remove_dirs();
    }
    Ok(Integration {
        branch: from.branch().unwrap_or_default(),
        repos,
        integrated,
    })
}

fn merge_all(
    ctx: &ExecutionCtx,
    caller: Option<&AgentId>,
    from: &Workspace,
    into: &Workspace,
    name: &str,
) -> Result<BTreeMap<String, RepoMerge>, ToolError> {
    // Everything is checked before the first merge.
    let mut todo = Vec::new();
    for repo in from.repos() {
        let Ok(target) = into.repo(&repo.name) else {
            return Err(ToolError::refused(format!(
                "you do not work on the repository {:?}: an agent that does has to merge \
                 the worktree {name:?}",
                repo.name
            )));
        };
        let probe = target.workdir.join("file").display().to_string();
        let input = serde_json::json!({ "file_path": probe, "content": "" });
        let refused = caller.is_some_and(|caller| {
            ctx.policy_verdict(caller, "Write", &input) == PolicyVerdict::Deny
        });
        if refused {
            return Err(ToolError::forbidden(
                "your permissions do not let you change files: an agent that may write has to \
                 merge this worktree",
            ));
        }
        let source = Repo::open(&repo.workdir).map_err(internal)?;
        let target = Repo::open(&target.workdir).map_err(internal)?;
        if source.has_uncommitted_changes().map_err(internal)? {
            return Err(ToolError::refused(format!(
                "the worktree {name:?} has changes that are not committed in {:?}: have them \
                 committed first, by an agent created with `worktree: {name}`",
                repo.name
            )));
        }
        if target.has_uncommitted_changes().map_err(internal)? {
            return Err(ToolError::refused(format!(
                "you have changes that are not committed in {:?}: commit them first",
                repo.name
            )));
        }
        let branch = repo.branch.clone().unwrap_or_default();
        todo.push((repo.name.clone(), target, format!("refs/heads/{branch}")));
    }
    todo.into_iter()
        .map(|(repo, target, branch)| {
            let keeps = planned::keeps(ctx, name, &repo, &target, &branch).map_err(internal)?;
            let merge = match target.merge_keeping(&branch, &keeps).map_err(internal)? {
                Merge::UpToDate => RepoMerge::UpToDate,
                Merge::Merged { commit } => RepoMerge::Merged { commit },
                Merge::Conflict { files } => RepoMerge::Conflict { files },
            };
            Ok((repo, merge))
        })
        .collect()
}

/// Work of `agent` nobody would find: the worktrees it asked for that hold commits it did
/// not merge, and its own copy of the code when it is not committed. One sentence each.
pub(crate) async fn loose_ends(ctx: &Arc<ExecutionCtx>, agent: &AgentId) -> Vec<String> {
    let (ctx, agent) = (Arc::clone(ctx), agent.clone());
    tokio::task::spawn_blocking(move || ctx.loose_ends(&agent))
        .await
        .unwrap_or_default()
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

    /// Whether `agent` asked for a worktree that is not merged yet.
    pub fn has_worktrees(&self, agent: &AgentId) -> bool {
        lock(&self.worktrees)
            .values()
            .any(|w| w.creator.as_ref() == Some(agent) && !matches!(w.state, State::Integrated))
    }

    /// The worktrees `agent` asked for that are not merged yet.
    pub fn worktrees_of(&self, agent: &AgentId) -> Vec<String> {
        lock(&self.worktrees)
            .iter()
            .filter(|(_, w)| w.creator.as_ref() == Some(agent))
            .filter(|(_, w)| matches!(w.state, State::Ready(_)))
            .map(|(name, _)| name.clone())
            .collect()
    }

    /// A conflict stopped the merge of `name`: how many times now.
    pub fn merge_stopped(&self, name: &str) -> u32 {
        lock(&self.worktrees).get_mut(name).map_or(0, |w| {
            w.stopped += 1;
            w.stopped
        })
    }

    /// The worktree `name` of this run.
    pub fn named_place(&self, name: &str) -> Result<Place, ToolError> {
        match lock(&self.worktrees).get(name).map(|w| &w.state) {
            Some(State::Ready(workspace)) => Ok(Place {
                workspace: Arc::clone(workspace),
                worktree: Some(name.to_owned()),
            }),
            Some(State::Creating) => Err(ToolError::refused(format!(
                "the worktree {name:?} is still being created: try again in a moment"
            ))),
            Some(State::Merging) => Err(ToolError::refused(format!(
                "the worktree {name:?} is being merged"
            ))),
            Some(State::Integrated) => Err(ToolError::refused(format!(
                "the worktree {name:?} is already merged and no longer exists: create another \
                 one, with another name"
            ))),
            None => Err(ToolError::not_found(format!(
                "worktree {name:?}: create it with `create_worktree`, or ask for `new`"
            ))),
        }
    }

    fn set_worktree(&self, name: &str, state: State) {
        if let Some(worktree) = lock(&self.worktrees).get_mut(name) {
            worktree.state = state;
        }
    }

    /// Checks that `caller`, who works in `into`, may merge the worktree `name` now, and keeps
    /// other agents out of it.
    fn reserve_merge(
        &self,
        caller: &AgentId,
        into: &Place,
        name: &str,
    ) -> Result<Place, ToolError> {
        if into.worktree.as_deref() == Some(name) {
            return Err(ToolError::refused(
                "you work in this worktree yourself: the agent that created you merges it once \
                 you have finished",
            ));
        }
        // No agent starts in it between the checks and the reservation.
        let _guard = lock(&self.spawn_lock);
        let place = self.named_place(name)?;
        let mut inside: Vec<AgentId> = Vec::new();
        for agent in self.agents() {
            if agent.status.is_live() && agent.worktree.as_deref() == Some(name) {
                inside.push(agent.id);
            }
        }
        if !inside.is_empty() {
            let names: Vec<&str> = inside.iter().map(AgentId::as_str).collect();
            return Err(ToolError::refused(format!(
                "still at work in the worktree {name:?}: {}. Merge it once they have finished",
                names.join(", ")
            )));
        }
        let creator = lock(&self.worktrees)
            .get(name)
            .and_then(|w| w.creator.clone());
        if let Some(creator) = creator
            && creator != *caller
            && !self.descendants(caller).contains(&creator)
            && self
                .with_agent(&creator, |e| e.info.status.is_live())
                .unwrap_or(false)
        {
            return Err(ToolError::forbidden(format!(
                "the worktree {name:?} belongs to {creator}, who is still at work and merges it"
            )));
        }
        self.set_worktree(name, State::Merging);
        Ok(place)
    }

    fn loose_ends(&self, agent: &AgentId) -> Vec<String> {
        let Some((place, parent)) =
            self.with_agent(agent, |e| (e.place.clone(), e.info.parent.clone()))
        else {
            return Vec::new();
        };
        let mut out = Vec::new();
        let above = parent.and_then(|p| self.with_agent(&p, |e| e.place.worktree.clone()));
        if place.worktree.is_some() && above != Some(place.worktree.clone()) {
            let dirty = place.workspace.repos().iter().any(|repo| {
                Repo::open(&repo.workdir)
                    .and_then(|git| git.has_uncommitted_changes())
                    .unwrap_or(false)
            });
            if dirty {
                out.push(
                    "your worktree has changes that are not committed: commit those worth \
                     keeping, the others will be lost"
                        .to_owned(),
                );
            }
        }
        let mine: Vec<(String, Arc<Workspace>)> = lock(&self.worktrees)
            .iter()
            .filter(|(_, w)| w.creator.as_ref() == Some(agent))
            .filter_map(|(name, w)| match &w.state {
                State::Ready(workspace) => Some((name.clone(), Arc::clone(workspace))),
                _ => None,
            })
            .collect();
        for (name, workspace) in mine {
            let missing: usize = workspace
                .repos()
                .iter()
                .filter_map(|repo| {
                    let target = place.workspace.repo(&repo.name).ok()?;
                    let branch = format!("refs/heads/{}", repo.branch.as_deref()?);
                    Repo::open(&target.workdir)
                        .and_then(|git| git.missing_commits(&branch))
                        .inspect_err(|e| tracing::debug!(error = %e, "counting commits"))
                        .ok()
                })
                .sum();
            if missing > 0 {
                out.push(format!(
                    "the worktree `{name}` holds {missing} commit(s) you did not merge: merge \
                     them with `integrate_worktree`, or say in your report why you leave them"
                ));
            }
        }
        out
    }

    /// Takes back the worktrees of an interrupted run. One that is gone is left out: only
    /// the agents that ask for it are concerned.
    pub fn reopen_worktrees(&self, records: &[WorktreeRecord]) {
        for record in records {
            let creator = record.agent.as_deref().map(AgentId::from);
            if record.integrated {
                let integrated = NamedWorktree {
                    creator,
                    state: State::Integrated,
                    stopped: 0,
                };
                lock(&self.worktrees).insert(record.name.clone(), integrated);
                continue;
            }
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
                    let ready = NamedWorktree {
                        creator,
                        state: State::Ready(Arc::new(workspace)),
                        stopped: 0,
                    };
                    lock(&self.worktrees).insert(record.name.clone(), ready);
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
        if !self.resolved.read_only {
            write.push(self.folder.run_drafts(&self.id));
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
        // What the user shares with every agent of the project.
        read.push(self.services.layout.project_files(&self.project));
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
