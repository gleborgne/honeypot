//! `spawn_agent`: checking the rights and the limits, then starting the child.

use std::sync::Arc;

use honeypot_config::resolve::ResolvedAgent;
use honeypot_core::{PermissionDecision, RunsOn};

use crate::documents::{ItemKey, assignment_prompt};
use crate::sync::lock;
use crate::tools::{AgentId, AgentInfo, AgentStatus, Role, ToolError, ToolErrorCode};

use crate::execution::agent::run_sub_agent;
use crate::execution::ctx::{ExecutionCtx, NewAgent, Scope};
use crate::execution::worktrees::{self, Naming, NewWorktree, Place};

use super::{Crew, Ending, MAX_DEPTH, MAX_SUB_AGENTS, Needs, Team, runs_on};

/// What `spawn_agent` asks for.
#[derive(Debug, Clone, Default)]
pub(crate) struct SpawnSpec {
    pub profile: String,
    pub prompt: String,
    pub repo: Option<String>,
    pub key: Option<String>,
    pub label: Option<String>,
    /// Absent or `same`: the files of the caller. `new`: its own worktree. Otherwise the
    /// name of a worktree of the run.
    pub worktree: Option<String>,
    /// Items of the documents it is put in charge of.
    pub items: Vec<ItemKey>,
    pub needs: Needs,
    /// What it runs on, instead of what its profile says.
    pub runs_on: RunsOn,
}

/// What `spawn` did.
#[derive(Debug)]
pub(crate) struct Spawned {
    pub agent: AgentId,
    /// An agent with the same `key` was already there.
    pub existing: bool,
    /// The named worktree it works in, and its branch.
    pub worktree: Option<String>,
    pub branch: Option<String>,
    /// What the caller should know about the place it chose.
    pub warning: Option<String>,
}

fn non_empty(text: Option<String>) -> Option<String> {
    text.map(|t| t.trim().to_owned()).filter(|t| !t.is_empty())
}

/// Creates an agent below `parent`, and its worktree when it asks for a new one, without
/// waiting for the work of the agent.
pub(crate) async fn spawn(
    ctx: &Arc<ExecutionCtx>,
    parent: &AgentId,
    spec: SpawnSpec,
) -> Result<Spawned, ToolError> {
    if let Some(spawned) = ask_for_harness(ctx, parent, &spec).await? {
        return Ok(spawned);
    }
    let place = match spec.worktree.as_deref().map(str::trim) {
        None | Some("" | "same") => return start(ctx, parent, spec, None),
        Some("new") => {
            {
                // No worktree for an agent that cannot start, or that exists already.
                let _guard = lock(&ctx.spawn_lock);
                if let Admission::Existing(spawned) = admit(ctx, parent, &spec)? {
                    return Ok(spawned);
                }
            }
            let name = [&spec.key, &spec.label]
                .into_iter()
                .find_map(|t| non_empty(t.clone()))
                .unwrap_or_else(|| spec.profile.clone());
            // The repository it works in when there is one, otherwise all of them.
            let repo = spec
                .repo
                .clone()
                .or_else(|| ctx.with_agent(parent, |e| e.info.repo.clone()).flatten());
            let new = NewWorktree {
                naming: Naming::Like(name),
                repos: repo.into_iter().collect(),
                base: None,
            };
            worktrees::create(ctx, parent, new).await?.0
        }
        Some(name) => return start(ctx, parent, spec.clone(), Some(ctx.named_place(name)?)),
    };
    let result = start(ctx, parent, spec, Some(place.clone()));
    if !matches!(&result, Ok(spawned) if !spawned.existing) {
        worktrees::discard(ctx, place).await;
    }
    result
}

/// Each harness asks for permission in its own way, and follows settings of its own: the human
/// agrees to another one than the profile's, unless the caller has full access. Returns the
/// agent when it exists already.
async fn ask_for_harness(
    ctx: &ExecutionCtx,
    parent: &AgentId,
    spec: &SpawnSpec,
) -> Result<Option<Spawned>, ToolError> {
    if spec.runs_on.harness.is_none() {
        return Ok(None);
    }
    let admission = {
        let _guard = lock(&ctx.spawn_lock);
        admit(ctx, parent, spec)?
    };
    let admitted = match admission {
        Admission::Existing(spawned) => return Ok(Some(spawned)),
        Admission::New(admitted) => admitted,
    };
    if !admitted.other_harness {
        return Ok(None);
    }
    let Some(slot) = ctx.with_agent(parent, |e| Arc::clone(&e.slot)) else {
        return Err(ToolError::not_found(format!("agent {parent}")));
    };
    let input = serde_json::json!({
        "profile": spec.profile,
        "harness": spec.runs_on.harness,
        "model": spec.runs_on.model,
        "task": spec.prompt,
    });
    let decision = ctx
        .ask_permission(
            &admitted.info.step,
            parent.as_str(),
            "spawn_agent",
            input,
            Some(&slot),
        )
        .await
        .map_err(|e| ToolError::new(ToolErrorCode::Internal, e.to_string()))?;
    if decision == PermissionDecision::Deny {
        return Err(ToolError::refused(format!(
            "an agent on `{}` was not allowed: use a profile as it is, or do this work yourself",
            admitted.agent.harness
        )));
    }
    Ok(None)
}

/// What the parent hands to an agent it may create.
struct Admitted {
    info: AgentInfo,
    scope: Scope,
    place: Place,
    team: Arc<Team>,
    crew: Arc<Crew>,
    depth: u32,
    agent: ResolvedAgent,
    /// The parent's rights do not cap those of the agent.
    free: bool,
    /// It does not run on the harness of its profile.
    other_harness: bool,
}

enum Admission {
    Existing(Spawned),
    New(Box<Admitted>),
}

/// Whether one more agent may work below the one at the top of `parent`.
pub(super) fn check_room(
    ctx: &ExecutionCtx,
    parent: &AgentId,
    crew: &Crew,
) -> Result<(), ToolError> {
    let Some(max) = crew.max_agents else {
        return Ok(());
    };
    // The caller leaves its place while it waits for the new agent.
    let working = ctx
        .descendants(&ctx.root_of(parent))
        .iter()
        .filter(|id| *id != parent)
        .filter_map(|id| ctx.with_agent(id, |e| e.info.status))
        .filter(|status| matches!(status, AgentStatus::Queued | AgentStatus::Running))
        .count();
    if working >= max as usize {
        return Err(ToolError::refused(format!(
            "{max} sub-agent(s) already running: wait for one first"
        )));
    }
    Ok(())
}

/// Checks the rights and the limits. The caller holds `spawn_lock`.
fn admit(ctx: &ExecutionCtx, parent: &AgentId, spec: &SpawnSpec) -> Result<Admission, ToolError> {
    let Some((info, scope, place, team, crew, depth, grant)) = ctx.with_agent(parent, |e| {
        (
            e.info.clone(),
            e.scope.clone(),
            e.place.clone(),
            Arc::clone(&e.team),
            Arc::clone(&e.crew),
            e.depth,
            e.grant.clone(),
        )
    }) else {
        return Err(ToolError::not_found(format!("agent {parent}")));
    };
    if team.is_completed() {
        return Err(ToolError::refused("the step is already completed"));
    }
    if team.is_closed() {
        return Err(ToolError::refused("this agent is over"));
    }
    if let Some(agent) = non_empty(spec.key.clone()).and_then(|k| team.by_key(&k)) {
        let place = ctx.with_agent(&agent, |e| e.place.clone());
        return Ok(Admission::Existing(Spawned {
            agent,
            existing: true,
            branch: place.as_ref().and_then(Place::branch),
            worktree: place.and_then(|p| p.worktree),
            warning: None,
        }));
    }
    let mut agent = crew
        .allowed
        .iter()
        .find(|a| a.name == spec.profile)
        .cloned()
        .ok_or_else(|| {
            let names: Vec<&str> = crew.allowed.iter().map(|a| a.name.as_str()).collect();
            ToolError::forbidden(format!(
                "agent {:?} is not allowed in this step; available profiles: {}",
                spec.profile,
                if names.is_empty() {
                    "none".to_owned()
                } else {
                    names.join(", ")
                }
            ))
        })?;
    if depth >= MAX_DEPTH {
        return Err(ToolError::refused(format!(
            "agents go {MAX_DEPTH} levels deep at most: do this work yourself"
        )));
    }
    let agents = ctx.agents();
    if agents.iter().filter(|a| a.role == Role::SubAgent).count() >= MAX_SUB_AGENTS {
        return Err(ToolError::refused(format!(
            "this run already created {MAX_SUB_AGENTS} agents, the maximum: do this work yourself"
        )));
    }
    check_room(ctx, parent, &crew)?;
    let free = crew.recipe && info.role == Role::Supervisor;
    let own_harness = agent.harness;
    runs_on::apply(&spec.runs_on, &mut agent, &crew, grant.as_ref()).map_err(ToolError::invalid)?;
    let other_harness = agent.harness != own_harness;
    let choices = other_harness.then(|| ctx.services.harnesses.choices());
    if let Some(choices) = choices.filter(|c| !c.contains(&agent.harness)) {
        return Err(ToolError::invalid(format!(
            "no `{}` here; available harnesses: {}",
            agent.harness,
            choices
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(", ")
        )));
    }
    if !free && let Some(grant) = &grant {
        grant.restrict(&mut agent);
    }
    Ok(Admission::New(Box::new(Admitted {
        info,
        scope,
        place,
        team,
        crew,
        depth,
        agent,
        free,
        other_harness,
    })))
}

/// Starts the agent in `place`, or where its parent works.
fn start(
    ctx: &Arc<ExecutionCtx>,
    parent: &AgentId,
    spec: SpawnSpec,
    place: Option<Place>,
) -> Result<Spawned, ToolError> {
    // Held to the end: the limits are checked and the child added in one go.
    let _guard = lock(&ctx.spawn_lock);
    let Admitted {
        info,
        scope,
        place: parent_place,
        team,
        crew,
        depth,
        agent,
        free,
        other_harness: _,
    } = match admit(ctx, parent, &spec)? {
        Admission::Existing(spawned) => return Ok(spawned),
        Admission::New(admitted) => *admitted,
    };
    if let Some(name) = place.as_ref().and_then(|p| p.worktree.as_deref()) {
        // It may have been merged since.
        ctx.named_place(name)?;
    }
    let mut prompt = spec.prompt;
    let assignment = if spec.items.is_empty() {
        None
    } else {
        let host = ctx
            .services
            .document_host()
            .ok_or_else(|| ToolError::refused("documents are not available here"))?;
        let titles = host.assignable(&ctx.document_caller(parent), &spec.items)?;
        prompt.push_str(&assignment_prompt(&spec.items, &titles));
        Some(host)
    };
    if let Some(place) = &place
        && let (Some(name), Some(branch)) = (&place.worktree, place.branch())
    {
        prompt.push_str(&format!(
            "\n\nYou work in your own copy of the code: the git worktree `{name}`, on the \
             branch `{branch}`. Commit your work on this branch before you finish: the agent \
             that created you merges the commits, and does not see the rest."
        ));
    }
    let place = place.unwrap_or(parent_place);
    let warning = ctx.shared_files_warning(parent, &place);
    let (worktree, branch) = (place.worktree.clone(), place.branch());
    let key = non_empty(spec.key);
    // The worktree may not have the repository of the parent.
    let repo = spec
        .repo
        .or_else(|| info.repo.filter(|name| place.workspace.repo(name).is_ok()));
    let registered = ctx.register_agent(NewAgent {
        name: &agent.name,
        step: &info.step,
        role: Role::SubAgent,
        scope: &scope,
        place,
        repo,
        parent: Some(parent.clone()),
        label: non_empty(spec.label),
        depth: depth + 1,
        crew,
        bounded_by: (!free).then(|| parent.clone()),
        key: key.clone(),
        prompt: Some(prompt.clone()),
        needs: spec.needs,
        runs_on: spec.runs_on,
        saved: None,
    })?;
    let id = registered.id.clone();
    // The agents of a recipe have the rights the recipe gives them.
    if !free {
        ctx.inherit_access(parent, &id)?;
    }
    // Before it runs: it may be done with an item at once.
    if let Some(host) = assignment {
        let (by, to) = (ctx.document_caller(parent), ctx.document_caller(&id).agent);
        if let Err(e) = host.assign(&by, &to, &spec.items) {
            tracing::warn!(agent = %id, error = %e, "cannot assign the items");
        }
    }
    let ending = Arc::new(Ending::new());
    let task = run_sub_agent(
        Arc::clone(ctx),
        registered,
        agent,
        &scope,
        info.step,
        &prompt,
        Arc::clone(&ending),
        Arc::clone(&team),
        None,
    );
    team.add(id.clone(), key, ending, task, false, spec.needs);
    Ok(Spawned {
        agent: id,
        existing: false,
        worktree,
        branch,
        warning,
    })
}

impl ExecutionCtx {
    /// Two agents that write the same files at once walk on each other: says who already
    /// works in `place`, the caller excepted.
    fn shared_files_warning(&self, caller: &AgentId, place: &Place) -> Option<String> {
        let others: Vec<String> = self
            .live_agents(|_| true)
            .into_iter()
            .map(|(id, _, _)| id)
            .filter(|id| id != caller)
            .filter(|id| {
                self.with_agent(id, |e| {
                    e.info.status != AgentStatus::Asleep && e.place.worktree == place.worktree
                })
                .unwrap_or(false)
            })
            .map(|id| id.to_string())
            .collect();
        (!others.is_empty()).then(|| {
            format!(
                "{} already work(s) in the same files. If both change code, stop this agent and \
                 create it again with `worktree: new`",
                others.join(", ")
            )
        })
    }
}
