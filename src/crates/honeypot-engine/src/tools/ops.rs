//! Execution of each tool against a live execution.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use honeypot_core::models::HarnessModels;
use honeypot_core::{
    ExecutionEvent, HandBack, HarnessKind, HumanRequestKind, Progress, TaskUpdate,
};

use crate::artifacts::{ArtifactScope, VERDICT, is_reserved};
use crate::checks::run_locked_check;
use crate::documents::{self, DocumentHost, ItemKey, NewDocument, document_name, read_own_file};
use crate::events::EngineEvent;
use crate::execution::ctx::{ExecutionCtx, Question, Scope};
use crate::execution::mail::{Delivered, NewMail, beside};
use crate::execution::planned::{self, Asker};
use crate::execution::team::{Crew, Needs, SpawnSpec, Team, Until, spawn};
use crate::execution::worktrees::{self, Naming, NewWorktree};
use crate::notes::{self, NoteScope};
use crate::runs::{self, RunSpec};
use crate::scheduler::WaitReason;
use crate::slot::AgentSlot;
use crate::workspace::Workspace;

use super::{
    AgentId, AgentInfo, AgentStatus, CheckResult, ItemChange, ProfileInfo, RefusedItem, Role,
    TaskProposal, ToolError, ToolErrorCode, ToolRequest, ToolResponse, VerdictRecord,
};

type BoxFut<'a, T> = std::pin::Pin<Box<dyn std::future::Future<Output = T> + Send + 'a>>;

/// Longest name an agent takes.
const MAX_NAME_CHARS: usize = 40;
/// More steps than this are no longer steps.
const MAX_STEPS: usize = 50;
/// Changes one `update_items` takes.
const MAX_CHANGES: usize = 50;
const ONE_SOURCE: &str = "give exactly one of `content` and `path`";

/// What the engine knows about the caller.
struct CallerView {
    info: AgentInfo,
    slot: Arc<AgentSlot>,
    scope: Scope,
    workdir: PathBuf,
    workspace: Arc<Workspace>,
    team: Arc<Team>,
    crew: Arc<Crew>,
}

fn internal(e: impl std::fmt::Display) -> ToolError {
    ToolError::new(ToolErrorCode::Internal, e.to_string())
}

/// Executes `request` for agent `agent` of `ctx`.
pub(crate) fn dispatch<'a>(
    ctx: &'a Arc<ExecutionCtx>,
    agent: &'a AgentId,
    request: ToolRequest,
) -> BoxFut<'a, Result<ToolResponse, ToolError>> {
    Box::pin(async move {
        let caller = ctx
            .with_agent(agent, |e| CallerView {
                info: e.info.clone(),
                slot: Arc::clone(&e.slot),
                scope: e.scope.clone(),
                workdir: e.workdir.clone(),
                workspace: Arc::clone(&e.place.workspace),
                team: Arc::clone(&e.team),
                crew: Arc::clone(&e.crew),
            })
            .ok_or_else(|| ToolError::not_found(format!("agent {agent}")))?;
        run(ctx, &caller, request).await
    })
}

async fn run(
    ctx: &Arc<ExecutionCtx>,
    caller: &CallerView,
    request: ToolRequest,
) -> Result<ToolResponse, ToolError> {
    let me = &caller.info;
    match request {
        ToolRequest::AskHuman { question, options } => {
            let answer = ctx
                .ask_human_as(
                    &me.step,
                    Some(&me.id),
                    Question {
                        kind: HumanRequestKind::AskHuman,
                        prompt: question,
                        options,
                        missing: Vec::new(),
                    },
                    Some(&caller.slot),
                )
                .await?;
            Ok(ToolResponse::HumanAnswer { answer })
        }
        ToolRequest::RequestPermission { tool, input } => {
            let decision = ctx
                .ask_permission(&me.step, me.id.as_str(), &tool, input, Some(&caller.slot))
                .await?;
            Ok(ToolResponse::Permission { decision })
        }
        ToolRequest::RunCheck { repo, check } => run_check(ctx, caller, repo, &check).await,
        ToolRequest::PublishDocument {
            name,
            kind,
            title,
            summary,
            content,
            path,
            items,
            based_on,
            questions,
        } => {
            let host = document_host(ctx)?;
            let text = match (content, path) {
                (Some(content), None) => content,
                (None, Some(path)) => read_own_file(ctx, &me.id, &caller.workdir, &path)?,
                _ => return Err(ToolError::invalid(ONE_SOURCE)),
            };
            let new = NewDocument {
                name,
                kind,
                title,
                summary,
                text,
                items,
                based_on,
                artifact: false,
                questions,
                step: Some(me.step.clone()),
                code: documents::code_of(&caller.workdir).await,
            };
            host.publish(&ctx.document_caller(&me.id), new)
                .map(ToolResponse::Published)
        }
        ToolRequest::ReadDocument {
            name,
            section,
            item,
        } => {
            let host = document_host(ctx)?;
            let Some(name) = name.filter(|n| !n.trim().is_empty()) else {
                return Ok(ToolResponse::Documents {
                    documents: host.list(&ctx.document_caller(&me.id)),
                });
            };
            let name = document_name(&name)?;
            let document = host.read(&ctx.document_caller(&me.id), &name)?;
            // A point of the human has the ids its edits gave it too.
            let item = item.as_deref().map(|id| document.record.item_id(id));
            documents::excerpt(name, &document, section.as_deref(), item)
                .map(ToolResponse::Document)
        }
        ToolRequest::UpdateItem { item, status, note } => {
            let note = note.filter(|n| !n.trim().is_empty());
            document_host(ctx)?.update_item(
                &ctx.document_caller(&me.id),
                &item.parse()?,
                status,
                note,
            )?;
            ctx.told_news(&me.id);
            Ok(ToolResponse::Ok)
        }
        ToolRequest::UpdateItems { items } => update_items(ctx, &me.id, items),
        ToolRequest::WriteNote {
            topic,
            text,
            scope,
            for_human,
        } => {
            // Refused rather than cut: its author can say it in fewer words.
            if for_human.is_some() && text.trim().chars().count() > notes::MAX_UPDATE_CHARS {
                return Err(ToolError::invalid(format!(
                    "a note for the human has {} characters at most: say the essential, and put \
                     the rest in a document",
                    notes::MAX_UPDATE_CHARS
                )));
            }
            let now = jiff::Timestamp::now();
            let dir = notes_dir(ctx, scope);
            let topic = notes::write(&dir, &topic, me.id.as_str(), now, &text)?;
            if let Some(kind) = for_human {
                ctx.append(ExecutionEvent::TaskUpdate(TaskUpdate {
                    step: me.step.clone(),
                    agent: me.id.to_string(),
                    kind,
                    topic,
                    text: text.trim().to_owned(),
                }))?;
            }
            Ok(ToolResponse::Ok)
        }
        ToolRequest::ReadNotes { topic, scope } => Ok(ToolResponse::Notes {
            content: notes::read(&notes_dir(ctx, scope), topic.as_deref())?,
        }),
        ToolRequest::ReportProgress {
            current,
            step,
            total,
            steps,
            name,
        } => {
            // One line each: they are the rows of a list.
            let titles: Vec<String> = steps
                .iter()
                .map(|s| s.split_whitespace().collect::<Vec<_>>().join(" "))
                .collect();
            if titles.iter().any(String::is_empty) || titles.len() > MAX_STEPS {
                return Err(ToolError::invalid(format!(
                    "`steps` are the titles of all your steps: none empty, {MAX_STEPS} at most"
                )));
            }
            if !titles.is_empty() && total.is_some_and(|t| t as usize != titles.len()) {
                return Err(ToolError::invalid(
                    "`total` is the number of `steps`: leave it out when you give them",
                ));
            }
            let last = total.or((!titles.is_empty()).then_some(titles.len() as u32));
            if current == 0 || last.is_some_and(|t| t < current) {
                return Err(ToolError::invalid(
                    "`current` is the number of the step you are doing: from 1 to `total`",
                ));
            }
            let before = ctx
                .with_agent(&me.id, |e| e.info.progress.clone())
                .flatten();
            let step = step.filter(|s| !s.trim().is_empty());
            let progress = Progress::reported(current, step, total, titles, before.as_ref());
            // One short line: it is the title of a tab.
            let name = name
                .map(|n| n.split_whitespace().collect::<Vec<_>>().join(" "))
                .map(|n| n.chars().take(MAX_NAME_CHARS).collect::<String>())
                .filter(|n| !n.is_empty());
            ctx.set_agent_progress(&me.id, progress, name)?;
            let after = ctx
                .with_agent(&me.id, |e| e.info.progress.clone())
                .flatten();
            if after != before {
                ctx.told_news(&me.id);
            }
            Ok(ToolResponse::Ok)
        }
        ToolRequest::SendMessage {
            to,
            text,
            needs_reply,
            reply_to,
            wait_seconds,
            reply_within,
        } => {
            let wait = wait_seconds.filter(|s| *s > 0);
            let within = reply_within.filter(|s| *s > 0);
            let mail = NewMail {
                text,
                needs_reply: needs_reply || wait.is_some() || within.is_some(),
                reply_to: reply_to.filter(|id| !id.trim().is_empty()),
                answer_within: within.map(|s| Duration::from_secs(s.into())),
            };
            let author = match &mail.reply_to {
                Some(request) => Some(ctx.author_of(&me.id, request)?),
                None => None,
            };
            let reader = ctx.reader(me, &to)?;
            let to = match author {
                // Someone else would make nothing of it, and the author would go on waiting.
                Some(author) => {
                    let to = reader.as_ref().map_or(to.as_str(), AgentId::as_str);
                    if to != author && !beside::is_of_run(&author, to) {
                        return Err(ToolError::invalid(format!(
                            "`reply_to`: this request came from {author:?}, send your answer to \
                             it"
                        )));
                    }
                    author
                }
                None => to,
            };
            // Refused before the message leaves.
            let asking = match (&reader, wait) {
                (Some(reader), Some(_)) => Some(ctx.asking(&me.id, reader)?),
                _ => None,
            };
            let mut sent: Vec<Delivered> = match &reader {
                Some(reader) => ctx.deliver(me, reader, &mail)?.into_iter().collect(),
                None => Vec::new(),
            };
            if sent.is_empty() {
                if wait.is_some() && ctx.is_beside(&to) {
                    return Err(ToolError::invalid(
                        "waiting for an answer only works with an agent of your own run",
                    ));
                }
                sent = ctx.deliver_beside(me, &to, &mail)?;
            }
            if sent.is_empty() {
                return Err(ToolError::not_found(format!(
                    "no live agent or run called {to:?}"
                )));
            }
            if let Some(request) = &mail.reply_to {
                ctx.mail_answered(request);
            }
            let id = match sent.as_slice() {
                [one] => Some(one.id.clone()),
                _ => None,
            };
            let answer = match (&id, wait, asking) {
                (Some(id), Some(seconds), Some(asking)) => {
                    let limit = Duration::from_secs(seconds.into());
                    let comes = ctx.answer_comes(asking, id, limit);
                    // The place in the queue is given back meanwhile.
                    caller.slot.wait(WaitReason::SubAgents, comes).await;
                    let answer = ctx.take_answer(&me.id, id);
                    if answer.is_none() {
                        ctx.mail_overdue(id);
                    }
                    answer
                }
                _ => None,
            };
            Ok(ToolResponse::MessageSent {
                recipients: sent.into_iter().map(|d| d.reader).collect(),
                id,
                answer,
            })
        }
        ToolRequest::ReadMessages => {
            let messages = ctx.take_mail(&me.id);
            Ok(ToolResponse::Messages { messages })
        }
        ToolRequest::ListAgents { models_of } => {
            let harnesses = if caller.crew.recipe || caller.crew.allowed.is_empty() {
                Vec::new()
            } else {
                ctx.services.harnesses.choices()
            };
            let models = match models_of {
                Some(kind) => Some(models_of_harness(ctx, &harnesses, kind).await?),
                None => None,
            };
            Ok(ToolResponse::Agents {
                agents: ctx.agents(),
                models,
                harnesses,
                available: caller
                    .crew
                    .allowed
                    .iter()
                    .map(|a| ProfileInfo {
                        name: a.name.clone(),
                        harness: a.harness,
                        model: a.model.clone(),
                    })
                    .collect(),
            })
        }
        ToolRequest::ClaimFile { path } => Ok(ToolResponse::Claimed {
            also_claimed_by: ctx.claim(&path, &me.id),
        }),
        ToolRequest::ReleaseFile { path } => {
            ctx.release_claim(&path, &me.id);
            Ok(ToolResponse::Ok)
        }
        ToolRequest::SpawnAgent {
            agent,
            prompt,
            repo,
            key,
            label,
            worktree,
            items,
            optional,
            early_result,
            runs_on,
        } => {
            let items = items
                .iter()
                .map(|item| item.parse())
                .collect::<Result<Vec<ItemKey>, _>>()?;
            let spec = SpawnSpec {
                profile: agent,
                prompt,
                repo,
                key,
                label,
                worktree,
                items,
                needs: Needs {
                    optional,
                    early: early_result,
                },
                runs_on: runs_on.trimmed(),
            };
            let gives_items = !spec.items.is_empty();
            let spawned = spawn(ctx, &me.id, spec).await?;
            if gives_items {
                ctx.items_handed_out(&me.id);
            }
            Ok(ToolResponse::Spawned {
                agent: spawned.agent,
                existing: spawned.existing,
                worktree: spawned.worktree,
                branch: spawned.branch,
                warning: spawned.warning,
            })
        }
        ToolRequest::IntegrateWorktree { name, ask_human } => {
            let asker = Asker {
                agent: &me.id,
                step: &me.step,
                slot: Some(&caller.slot),
                alone: false,
            };
            let merged = planned::integrate(ctx, &asker, name.trim(), ask_human).await?;
            Ok(ToolResponse::Integrated {
                integrated: merged.done.integrated,
                branch: merged.done.branch,
                repos: merged.done.repos,
                advice: merged.advice,
            })
        }
        ToolRequest::CreateWorktree { name, repos, base } => {
            let new = NewWorktree {
                naming: Naming::Exact(name.trim().to_owned()),
                repos,
                base: base.filter(|b| !b.trim().is_empty()),
            };
            let (place, existing) = worktrees::create(ctx, &me.id, new).await?;
            Ok(ToolResponse::Worktree {
                name: place.worktree.clone().unwrap_or_default(),
                branch: place.branch().unwrap_or_default(),
                existing,
                repos: place
                    .workspace
                    .repos()
                    .iter()
                    .map(|r| (r.name.clone(), r.workdir.clone()))
                    .collect(),
            })
        }
        ToolRequest::WaitAgent { agents, any } => {
            let until = if any { Until::Any } else { Until::All };
            let watch = caller.team.watch(agents, until)?;
            let wait = async {
                tokio::select! {
                    () = watch.ready() => {}
                    // One of the agents waited for may be the one that asks.
                    () = ctx.request_comes(&me.id) => {}
                }
            };
            // The place in the queue is given back meanwhile. Nothing counts as read before it
            // is back: the call may be cut until then.
            caller.slot.wait(WaitReason::SubAgents, wait).await;
            let waited = watch.take();
            let requests = ctx.take_requests(&me.id);
            if !waited.failed.is_empty() || !requests.is_empty() {
                caller.team.cut_waits();
            }
            Ok(ToolResponse::Waited {
                results: waited.results,
                failed: waited.failed,
                requests,
                remaining: waited.remaining,
            })
        }
        ToolRequest::ReadResult { agent } => {
            let result = team_of(ctx, me, &agent)?.result(&agent).flatten();
            let status = ctx
                .with_agent(&agent, |e| e.info.status)
                .unwrap_or(match &result {
                    None => AgentStatus::Running,
                    Some(r) if r.succeeded => AgentStatus::Succeeded,
                    Some(_) => AgentStatus::Failed,
                });
            if result.is_some() {
                caller.team.mark_told([agent]);
            }
            Ok(ToolResponse::AgentResult { status, result })
        }
        ToolRequest::StopAgent { agent } => {
            let team = team_of(ctx, me, &agent)?;
            let reason = format!("stopped by {}", me.id);
            if ctx.with_agent(&agent, |_| ()).is_none() {
                let stopped = team.stop_run(&agent, &reason);
                caller.team.mark_told([agent.clone()]);
                return Ok(ToolResponse::Stopped {
                    agents: stopped.then_some(agent).into_iter().collect(),
                });
            }
            // On its own task: a caller that hangs up does not leave the branch half stopped.
            let (stopper, top) = (Arc::clone(ctx), agent.clone());
            let agents = tokio::spawn(async move { stopper.stop_branch(&top, &reason).await })
                .await
                .map_err(|e| ToolError::new(ToolErrorCode::Internal, e.to_string()))?;
            caller.team.mark_told([agent]);
            Ok(ToolResponse::Stopped { agents })
        }
        ToolRequest::CompleteStep { summary: _ } => {
            supervisor_only(caller)?;
            let running = caller.team.running();
            if !running.is_empty() {
                let names: Vec<String> = running.iter().map(ToString::to_string).collect();
                return Err(ToolError::refused(format!(
                    "sub-agents still running: {}",
                    names.join(", ")
                )));
            }
            if ctx.has_pressing_mail(&me.id) {
                return Err(ToolError::refused(
                    "another agent expects something of you, or answered you: call \
                     `read_messages` first",
                ));
            }
            caller.team.complete();
            Ok(ToolResponse::Ok)
        }
        ToolRequest::SubmitResult { done, left, risks } => {
            let said = HandBack {
                done,
                left,
                risks,
                ..HandBack::default()
            };
            ctx.submit_hand_back(me, said)?;
            Ok(ToolResponse::Ok)
        }
        ToolRequest::WriteArtifact {
            name,
            content,
            path,
        } => {
            // Data never becomes a document: no mark to wait for.
            let code = match name.ends_with(".json") {
                true => None,
                false => documents::code_of(&caller.workdir).await,
            };
            write_artifact(ctx, caller, &name, content, path, code)
        }
        ToolRequest::SubmitVerdict {
            verdict,
            points,
            mut criteria,
            checked,
        } => {
            for c in &mut criteria {
                c.named_by(&ctx.task.success_criteria)?;
            }
            let step_local = me
                .step
                .as_str()
                .strip_prefix(caller.scope.prefix.as_str())
                .unwrap_or(me.step.as_str())
                .to_owned();
            let record = VerdictRecord {
                verdict,
                points,
                criteria,
                checked,
                agent: me.name.clone(),
                step: me.step.clone(),
                step_local,
            };
            let json = serde_json::to_vec_pretty(&record).map_err(internal)?;
            ctx.put_artifact(&caller.scope, &me.step, VERDICT, &json)?;
            ctx.record_verdict(record);
            Ok(ToolResponse::Ok)
        }
        ToolRequest::ProposeTask {
            title,
            description,
            success_criteria,
        } => {
            ctx.emit(EngineEvent::TaskProposed {
                execution: ctx.id.clone(),
                proposal: TaskProposal {
                    title,
                    description,
                    success_criteria,
                    proposed_by: me.name.clone(),
                    step: me.step.clone(),
                },
            });
            Ok(ToolResponse::Ok)
        }
        ToolRequest::StartRun {
            key,
            prompt,
            title,
            orchestration,
            project,
            repos,
            inputs,
        } => {
            supervisor_only(caller)?;
            let spec = RunSpec {
                key,
                prompt,
                title,
                orchestration,
                project,
                repos,
                inputs,
            };
            // On its own task: a caller that hangs up leaves no run that nobody follows.
            let (starter, agent) = (Arc::clone(ctx), me.id.clone());
            let (started, branch) =
                tokio::spawn(async move { runs::start(&starter, &agent, spec).await })
                    .await
                    .map_err(internal)??;
            Ok(ToolResponse::RunStarted {
                run: AgentId::from(started.execution.as_str()),
                orchestration: started.orchestration,
                branch,
                existing: started.existing,
            })
        }
    }
}

/// Each change is one `update_item`: the same rules, one event, and a refusal that stops
/// nothing else.
fn update_items(
    ctx: &ExecutionCtx,
    agent: &AgentId,
    items: Vec<ItemChange>,
) -> Result<ToolResponse, ToolError> {
    if items.is_empty() || items.len() > MAX_CHANGES {
        return Err(ToolError::invalid(format!(
            "`items` lists what changes: from 1 to {MAX_CHANGES} entries"
        )));
    }
    let host = document_host(ctx)?;
    let by = ctx.document_caller(agent);
    let (mut updated, mut refused) = (Vec::new(), Vec::new());
    for ItemChange { id, status, note } in items {
        let note = note.filter(|n| !n.trim().is_empty());
        let done = id
            .parse::<ItemKey>()
            .and_then(|key| host.update_item(&by, &key, status, note));
        match done {
            Ok(()) => updated.push(id),
            Err(e) => refused.push(RefusedItem {
                id,
                reason: e.message,
            }),
        }
    }
    if !updated.is_empty() {
        ctx.told_news(agent);
    }
    Ok(ToolResponse::ItemsUpdated { updated, refused })
}

fn document_host(ctx: &ExecutionCtx) -> Result<Arc<dyn DocumentHost>, ToolError> {
    ctx.services
        .document_host()
        .ok_or_else(|| ToolError::refused("documents are not available here"))
}

fn notes_dir(ctx: &ExecutionCtx, scope: NoteScope) -> PathBuf {
    match scope {
        NoteScope::Task => ctx.folder.notes(),
        NoteScope::Project => ctx.services.layout.project_notes(&ctx.project),
    }
}

fn supervisor_only(caller: &CallerView) -> Result<(), ToolError> {
    if caller.info.role == Role::Supervisor {
        Ok(())
    } else {
        Err(ToolError::forbidden(
            "only the supervisor of a supervised step can use this tool",
        ))
    }
}

/// The team `id` (an agent or a run) belongs to. An agent only reads and stops what is in
/// its own branch.
fn team_of(ctx: &ExecutionCtx, me: &AgentInfo, id: &AgentId) -> Result<Arc<Team>, ToolError> {
    std::iter::once(me.id.clone())
        .chain(ctx.descendants(&me.id))
        .filter_map(|above| ctx.with_agent(&above, |e| Arc::clone(&e.team)))
        .find(|team| team.result(id).is_some())
        .ok_or_else(|| ToolError::invalid(format!("{id} is not one of your agents")))
}

async fn run_check(
    ctx: &Arc<ExecutionCtx>,
    caller: &CallerView,
    repo: Option<String>,
    check: &str,
) -> Result<ToolResponse, ToolError> {
    let repo_name = repo
        .or_else(|| caller.info.repo.clone())
        .or_else(|| caller.workspace.repos().first().map(|r| r.name.clone()))
        .ok_or_else(|| ToolError::invalid("no repository is selected"))?;
    let ws = caller.workspace.repo(&repo_name)?;
    let command = ws.checks.get(check).cloned().ok_or_else(|| {
        ToolError::invalid(format!(
            "repository {repo_name:?} declares no check {check:?}"
        ))
    })?;
    // One build/test at a time per repository (shared target folder).
    let out = run_locked_check(&ctx.services.check_locks, &ws.workdir, &command).await?;
    Ok(ToolResponse::Check(CheckResult {
        repo: repo_name,
        check: check.to_owned(),
        command,
        exit_code: out.exit_code,
        success: out.success(),
        output: out.tail(),
    }))
}

fn write_artifact(
    ctx: &ExecutionCtx,
    caller: &CallerView,
    name: &str,
    content: Option<String>,
    path: Option<String>,
    code: Option<String>,
) -> Result<ToolResponse, ToolError> {
    ArtifactScope::validate_name(name)?;
    if is_reserved(name) {
        return Err(ToolError::invalid(format!(
            "{name} is provided by the engine and cannot be written"
        )));
    }
    let bytes = match (content, path) {
        (Some(content), None) => content.into_bytes(),
        (None, Some(path)) => {
            let path = caller.workdir.join(path);
            std::fs::read(&path)
                .map_err(|e| ToolError::invalid(format!("cannot read {}: {e}", path.display())))?
        }
        _ => {
            return Err(ToolError::invalid(ONE_SOURCE));
        }
    };
    if name.ends_with(".json") && serde_json::from_slice::<serde_json::Value>(&bytes).is_err() {
        return Err(ToolError::invalid(format!("{name} is not valid JSON")));
    }
    let step = &caller.info.step;
    let written = ctx.put_artifact(&caller.scope, step, name, &bytes)?;
    let published = ctx.publish_artifact(&caller.info.id, &caller.scope, name, &bytes, step, code);
    let (document, warning) = match published.transpose() {
        Ok(document) => (document, None),
        Err(e) => (
            None,
            Some(format!("not published as a document: {}", e.message)),
        ),
    };
    // The agent gave no extension: it must know how the others will find its text.
    let note = document
        .as_ref()
        .filter(|_| !name.ends_with(".md"))
        .map(|d| format!("published in the documents of the task as `{}.md`", d.name));
    Ok(ToolResponse::ArtifactWritten {
        name: caller.scope.artifacts.journal_name(name),
        path: written.display().to_string(),
        document,
        note,
        warning,
    })
}

/// The models of one of the `harnesses` the caller may choose.
async fn models_of_harness(
    ctx: &ExecutionCtx,
    harnesses: &[HarnessKind],
    kind: HarnessKind,
) -> Result<HarnessModels, ToolError> {
    let harness = ctx.services.harnesses.get(kind);
    let Some(harness) = harness.filter(|_| harnesses.contains(&kind)) else {
        return Err(ToolError::invalid(format!(
            "you cannot choose `{kind}` for an agent"
        )));
    };
    harness.models().await.map_err(|e| {
        ToolError::new(
            ToolErrorCode::Internal,
            format!("`{kind}` did not give its models: {e}. Without `model`, it takes its own"),
        )
    })
}
