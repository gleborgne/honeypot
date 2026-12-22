//! The agent tree: who created whom, within which limits, and with which rights.
//!
//! Every agent of a run may create agents. The parent is always the caller, a child never
//! has more rights than its parent, an agent is finished when its whole branch is, and
//! stopping an agent stops its descendants.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use honeypot_config::model::ToolSelection;
use honeypot_config::resolve::ResolvedAgent;
use honeypot_core::{ExecutionEvent, ExecutionId, HarnessKind};
use tokio::sync::{Notify, watch};
use tokio::task::AbortHandle;

use crate::documents::{ItemKey, assignment_prompt};
use crate::sync::lock;
use crate::tools::{AgentId, AgentInfo, AgentMail, AgentStatus, Role, SubAgentResult, ToolError};

use super::agent::run_sub_agent;
use super::ctx::{ExecutionCtx, NewAgent, Scope};
use super::worktrees::{self, Naming, NewWorktree, Place};

/// Levels of agents below the first agent of a step.
pub(crate) const MAX_DEPTH: u32 = 3;
/// Agents created by agents in one run.
pub(crate) const MAX_SUB_AGENTS: usize = 40;
/// Longest report copied in a wake-up prompt; `read_result` gives the whole text.
const MAX_REPORT_CHARS: usize = 8_000;

/// What the agents of one tree may create, decided by the step at its root.
#[derive(Debug, Default)]
pub(crate) struct Crew {
    pub allowed: Vec<ResolvedAgent>,
    /// The human chose `allowed` in the recipe: the agents of a supervisor keep their own
    /// permissions (a read-only lead still runs developers that write).
    pub recipe: bool,
    /// Agents of the tree working at once, the root not counted.
    pub max_agents: Option<u32>,
}

/// The part of a parent's profile its children cannot exceed (with the permission policy,
/// see [`ExecutionCtx::policy_verdict`]).
#[derive(Debug, Clone)]
pub(crate) struct Grant {
    pub harness: HarnessKind,
    pub tools: ToolSelection,
    pub user_settings: bool,
}

impl Grant {
    pub fn of(agent: &ResolvedAgent) -> Self {
        Self {
            harness: agent.harness,
            tools: agent.tools.clone(),
            user_settings: agent.user_settings,
        }
    }

    /// Narrows a child and its fallbacks. Tool names belong to a harness: the selection
    /// only applies to the same one.
    pub fn restrict(&self, child: &mut ResolvedAgent) {
        let mut next = Some(child);
        while let Some(agent) = next {
            agent.user_settings &= self.user_settings;
            if agent.harness == self.harness {
                if let Some(parent) = &self.tools.allow {
                    let kept = match agent.tools.allow.take() {
                        Some(own) => own.into_iter().filter(|t| parent.contains(t)).collect(),
                        None => parent.clone(),
                    };
                    agent.tools.allow = Some(kept);
                }
                let denied: BTreeSet<String> = agent
                    .tools
                    .denied()
                    .iter()
                    .chain(self.tools.denied())
                    .cloned()
                    .collect();
                agent.tools.deny = (!denied.is_empty()).then(|| denied.into_iter().collect());
            }
            next = agent.fallback.as_deref_mut();
        }
    }
}

/// The end of a sub-agent, reached once: it finished or it was stopped, whichever is first.
#[derive(Debug)]
pub(crate) struct Ending {
    claimed: AtomicBool,
    result: watch::Sender<Option<SubAgentResult>>,
}

impl Ending {
    pub fn new() -> Self {
        Self {
            claimed: AtomicBool::new(false),
            result: watch::Sender::new(None),
        }
    }

    /// True for the only caller that may publish the result.
    pub fn claim(&self) -> bool {
        !self.claimed.swap(true, Ordering::SeqCst)
    }

    pub fn publish(&self, result: SubAgentResult) {
        self.result.send_replace(Some(result));
    }
}

#[derive(Debug)]
struct Child {
    key: Option<String>,
    ending: Arc<Ending>,
    task: AbortHandle,
    /// The parent already read the result.
    told: bool,
    /// A whole run (`runs`): its id stands for the agent id.
    run: bool,
}

/// The agents one agent created, and the runs it started.
#[derive(Debug, Default)]
pub(crate) struct Team {
    children: Mutex<BTreeMap<AgentId, Child>>,
    /// Wakes the agent while it sleeps: a child ended or a message arrived.
    pub wake: Notify,
    /// The agent is over: it creates nothing any more.
    closed: AtomicBool,
    /// Supervisors: `complete_step` was accepted.
    completed: AtomicBool,
}

impl Team {
    pub fn complete(&self) {
        self.completed.store(true, Ordering::SeqCst);
    }

    pub fn is_completed(&self) -> bool {
        self.completed.load(Ordering::SeqCst)
    }

    pub fn running(&self) -> Vec<AgentId> {
        lock(&self.children)
            .iter()
            .filter(|(_, c)| c.ending.result.borrow().is_none())
            .map(|(id, _)| id.clone())
            .collect()
    }

    /// The result of `child` once it ended. The first `None`: not a child.
    pub fn result(&self, child: &AgentId) -> Option<Option<SubAgentResult>> {
        lock(&self.children)
            .get(child)
            .map(|c| c.ending.result.borrow().clone())
    }

    /// Follows `ids`, or every child when empty.
    pub fn follow(
        &self,
        ids: Vec<AgentId>,
    ) -> Result<Vec<watch::Receiver<Option<SubAgentResult>>>, ToolError> {
        let children = lock(&self.children);
        if ids.is_empty() {
            return Ok(children
                .values()
                .map(|c| c.ending.result.subscribe())
                .collect());
        }
        ids.iter()
            .map(|id| {
                children
                    .get(id)
                    .map(|c| c.ending.result.subscribe())
                    .ok_or_else(|| ToolError::invalid(format!("{id} is not one of your agents")))
            })
            .collect()
    }

    pub fn mark_told(&self, ids: impl IntoIterator<Item = AgentId>) {
        let mut children = lock(&self.children);
        for id in ids {
            if let Some(child) = children.get_mut(&id) {
                child.told = true;
            }
        }
    }

    /// The results the agent has not read yet; it is considered to know them from now on.
    fn take_untold(&self) -> Vec<SubAgentResult> {
        lock(&self.children)
            .values_mut()
            .filter(|c| !c.told)
            .filter_map(|c| {
                let result = c.ending.result.borrow().clone()?;
                c.told = true;
                Some(result)
            })
            .collect()
    }

    pub fn has_untold(&self) -> bool {
        lock(&self.children)
            .values()
            .any(|c| !c.told && c.ending.result.borrow().is_some())
    }

    fn by_key(&self, key: &str) -> Option<AgentId> {
        lock(&self.children)
            .iter()
            .find(|(_, c)| c.key.as_deref() == Some(key))
            .map(|(id, _)| id.clone())
    }

    pub fn add(
        &self,
        id: AgentId,
        key: Option<String>,
        ending: Arc<Ending>,
        task: AbortHandle,
        told: bool,
    ) {
        let child = Child {
            key,
            ending,
            task,
            told,
            run: false,
        };
        lock(&self.children).insert(id, child);
    }

    pub fn is_closed(&self) -> bool {
        self.closed.load(Ordering::SeqCst)
    }

    /// Adds a run; `follow` starts the task that publishes its end.
    pub fn add_run(&self, run: &ExecutionId, follow: impl FnOnce(Arc<Ending>) -> AbortHandle) {
        let ending = Arc::new(Ending::new());
        let child = Child {
            key: None,
            ending: Arc::clone(&ending),
            task: follow(ending),
            told: false,
            run: true,
        };
        lock(&self.children).insert(AgentId::from(run.as_str()), child);
    }

    pub fn runs(&self) -> Vec<ExecutionId> {
        lock(&self.children)
            .iter()
            .filter(|(_, c)| c.run)
            .map(|(id, _)| ExecutionId::from(id.as_str()))
            .collect()
    }

    /// Stops the run `id`: dropping what follows it cancels it. False when it is not a run
    /// or had already ended.
    pub fn stop_run(&self, id: &AgentId, reason: &str) -> bool {
        let is_run = lock(&self.children).get(id).is_some_and(|c| c.run);
        let stopped = is_run && self.abort(id);
        if stopped {
            let name = id.to_string();
            self.publish(
                id,
                SubAgentResult::failed(id.clone(), name, reason.to_owned()),
            );
        }
        stopped
    }

    fn close(&self) {
        self.closed.store(true, Ordering::SeqCst);
    }

    /// Stops the task of `child`; false when it had already ended.
    fn abort(&self, child: &AgentId) -> bool {
        lock(&self.children).get(child).is_some_and(|c| {
            let first = c.ending.claim();
            if first {
                c.task.abort();
            }
            first
        })
    }

    fn publish(&self, child: &AgentId, result: SubAgentResult) {
        if let Some(c) = lock(&self.children).get(child) {
            c.ending.publish(result);
        }
        self.wake.notify_one();
    }

    /// The run or the step is over: every child task stops, nobody reads the results.
    pub fn shut_down(&self) {
        self.close();
        for child in lock(&self.children).values() {
            if child.ending.claim() {
                child.task.abort();
            }
        }
    }
}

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
}

enum Admission {
    Existing(Spawned),
    New(Box<Admitted>),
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
    if let Some(max) = crew.max_agents {
        // The caller leaves its place while it waits for the new agent.
        let working = ctx
            .descendants(&ctx.root_of(parent))
            .iter()
            .filter(|id| *id != parent)
            .filter(|id| {
                agents.iter().any(|a| {
                    a.id == **id && matches!(a.status, AgentStatus::Queued | AgentStatus::Running)
                })
            })
            .count();
        if working >= max as usize {
            return Err(ToolError::refused(format!(
                "{max} sub-agent(s) already running: wait for one first"
            )));
        }
    }
    let free = crew.recipe && info.role == Role::Supervisor;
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
        saved: None,
    })?;
    let id = registered.id.clone();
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
    team.add(id.clone(), key, ending, task, false);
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

    /// The first agent above `id` (itself when nobody created it).
    fn root_of(&self, id: &AgentId) -> AgentId {
        let mut current = id.clone();
        while let Some(parent) = self
            .with_agent(&current, |e| e.info.parent.clone())
            .flatten()
        {
            current = parent;
        }
        current
    }

    /// Every agent below `id`, parents before their children.
    pub fn descendants(&self, id: &AgentId) -> Vec<AgentId> {
        let agents = self.agents();
        let mut out = vec![id.clone()];
        let mut next = 0;
        while next < out.len() {
            let parent = out[next].clone();
            out.extend(
                agents
                    .iter()
                    .filter(|a| a.parent.as_ref() == Some(&parent))
                    .map(|a| a.id.clone()),
            );
            next += 1;
        }
        out.remove(0);
        out
    }

    /// Stops everything below `id` (which is over itself). Returns the stopped agents.
    pub async fn stop_descendants(&self, id: &AgentId, reason: &str) -> Vec<AgentId> {
        self.stop_agents(Some(id), || self.descendants(id), reason)
            .await
    }

    /// Stops `id` and everything below it. Returns the stopped agents.
    pub async fn stop_branch(&self, id: &AgentId, reason: &str) -> Vec<AgentId> {
        let branch = || {
            let mut ids = vec![id.clone()];
            ids.extend(self.descendants(id));
            ids
        };
        self.stop_agents(None, branch, reason).await
    }

    async fn stop_agents(
        &self,
        over: Option<&AgentId>,
        branch: impl FnOnce() -> Vec<AgentId>,
        reason: &str,
    ) -> Vec<AgentId> {
        let close = |team: &Team| {
            team.close();
            for run in team.runs() {
                team.stop_run(&AgentId::from(run.as_str()), reason);
            }
        };
        let stopped: Vec<_> = {
            // No agent appears in the branch while it is being stopped.
            let _guard = lock(&self.spawn_lock);
            if let Some(over) = over {
                self.with_agent(over, |e| close(&e.team));
            }
            branch()
                .into_iter()
                .filter_map(|id| {
                    let (info, slot) = self.with_agent(&id, |e| {
                        close(&e.team);
                        (e.info.clone(), Arc::clone(&e.slot))
                    })?;
                    let team = self.with_agent(info.parent.as_ref()?, |e| Arc::clone(&e.team))?;
                    team.abort(&id).then_some((info, slot, team))
                })
                .collect()
        };
        if stopped.is_empty() {
            return Vec::new();
        }
        let withdrawn = self.withdraw_requests(|_, agent| {
            agent.is_some_and(|a| stopped.iter().any(|(info, _, _)| info.id == *a))
        });
        if !withdrawn.is_empty()
            && let Err(e) = self.append(ExecutionEvent::RequestsWithdrawn {
                requests: withdrawn,
                reason: Some(reason.to_owned()),
            })
        {
            tracing::warn!(error = %e, "journaling the withdrawn requests");
        }
        let mut ids = Vec::with_capacity(stopped.len());
        for (info, slot, team) in stopped {
            slot.release().await;
            self.set_agent_status(&info.id, AgentStatus::Failed);
            self.release_all_claims(&info.id);
            team.publish(
                &info.id,
                SubAgentResult::failed(info.id.clone(), info.name, reason.to_owned()),
            );
            ids.push(info.id);
        }
        ids
    }

    /// The prompt that wakes `id` up: messages of other agents and, once no agent of its own
    /// works any more, the results it has not read. `None`: nothing new, it is finished.
    pub fn wake_prompt(&self, id: &AgentId, team: &Team) -> Option<String> {
        let mail = self
            .with_agent(id, |e| std::mem::take(&mut e.mailbox))
            .unwrap_or_default();
        let results = if team.running().is_empty() {
            team.take_untold()
        } else {
            Vec::new()
        };
        (!mail.is_empty() || !results.is_empty()).then(|| wake_text(&mail, &results))
    }

    pub fn has_mail(&self, id: &AgentId) -> bool {
        self.with_agent(id, |e| !e.mailbox.is_empty())
            .unwrap_or(false)
    }
}

fn wake_text(mail: &[AgentMail], results: &[SubAgentResult]) -> String {
    let mut out = String::new();
    if !mail.is_empty() {
        out.push_str("Messages from other agents:\n");
        for m in mail {
            out.push_str(&format!("\n- {} ({}): {}\n", m.from, m.from_name, m.text));
        }
    }
    if !results.is_empty() {
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str("What you started has finished. Continue your work with the results.\n");
        for r in results {
            let (outcome, text) = if r.succeeded {
                ("succeeded", r.message.as_deref())
            } else {
                ("failed", r.error.as_deref())
            };
            out.push_str(&format!("\n## {} ({outcome})\n\n", r.agent));
            let text = text.unwrap_or("(no report)").trim();
            match text.char_indices().nth(MAX_REPORT_CHARS) {
                Some((cut, _)) => {
                    out.push_str(&text[..cut]);
                    out.push_str("\n[…] Shortened: `read_result` gives the whole report.\n");
                }
                None => {
                    out.push_str(text);
                    out.push('\n');
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn agent(harness: &str, tools: serde_json::Value) -> ResolvedAgent {
        serde_json::from_value(serde_json::json!({
            "name": "a", "harness": harness, "skills": [], "permissions": {},
            "mcp_servers": [], "tools": tools,
        }))
        .unwrap()
    }

    #[test]
    fn a_child_never_gets_more_tools_than_its_parent() {
        let parent = agent(
            "claude",
            serde_json::json!({"allow": ["Read", "Grep"], "deny": ["Bash"]}),
        );
        let grant = Grant::of(&parent);

        let mut open = agent("claude", serde_json::json!({}));
        open.fallback = Some(Box::new(agent("codex", serde_json::json!({}))));
        grant.restrict(&mut open);
        assert_eq!(open.tools, parent.tools);
        // Names of another harness mean something else.
        assert!(open.fallback.unwrap().tools.is_empty());

        let mut own = agent(
            "claude",
            serde_json::json!({"allow": ["Read", "Write"], "deny": ["WebFetch"]}),
        );
        grant.restrict(&mut own);
        assert_eq!(own.tools.allow, Some(vec!["Read".to_owned()]));
        assert_eq!(own.tools.denied(), ["Bash", "WebFetch"]);
    }

    #[test]
    fn long_reports_are_shortened_in_the_wake_up() {
        let result = SubAgentResult {
            agent: AgentId::from("dev-2"),
            name: "dev".into(),
            succeeded: true,
            message: Some("é".repeat(MAX_REPORT_CHARS + 1)),
            error: None,
        };
        let text = wake_text(&[], &[result]);
        assert!(text.contains("read_result"));
        assert!(text.contains("dev-2 (succeeded)"));
    }
}
