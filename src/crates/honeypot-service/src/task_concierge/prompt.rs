//! What the concierge of a task is told when it wakes up: agents, thread, news.

use crate::api::{recipient, task_progress, thread_of};
use crate::concierge::{self, excerpt};
use crate::core::{Core, lock};
use crate::error::ApiError;
use honeypot_core::projection::{PendingKind, TaskRecord, ThreadEntry, ThreadItem};
use honeypot_core::{Actor, AgentRef, Delivery, DocumentRecord, HumanAnswer, TaskId};
use honeypot_engine::ConciergeToolError;
use jiff::Timestamp;
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;

use super::facts::facts;
use super::{News, STUCK_LOG_EVENTS, size};

/// `r1/dev-2`: the agent, with the number of its run in the task.
fn name_of(record: &TaskRecord, agent: &AgentRef) -> String {
    let run = record
        .executions
        .iter()
        .position(|r| r.execution == agent.execution);
    run.map_or_else(
        || agent.agent.clone(),
        |n| format!("r{}/{}", n + 1, agent.agent),
    )
}

/// The agent a name of the state stands for. The id alone works when one live run has it.
pub(super) fn agent_named(
    core: &Core,
    record: &TaskRecord,
    name: &str,
) -> Result<AgentRef, ConciergeToolError> {
    let unknown = || {
        ConciergeToolError::NotFound(format!(
            "agent {name:?}: use a name of the state, like `r1/dev-2`"
        ))
    };
    let name = name.trim();
    if let Some((run, agent)) = name.split_once('/') {
        let run = run
            .strip_prefix('r')
            .and_then(|n| n.parse::<usize>().ok())
            .and_then(|n| record.executions.get(n.checked_sub(1)?))
            .ok_or_else(unknown)?;
        return Ok(AgentRef {
            execution: run.execution.clone(),
            agent: agent.to_owned(),
        });
    }
    let mut found = record.executions.iter().filter(|run| {
        let agents = core.engine.agents(&run.execution);
        agents.iter().any(|a| a.id.as_str() == name)
    });
    match (found.next(), found.next()) {
        (Some(run), None) => Ok(AgentRef {
            execution: run.execution.clone(),
            agent: name.to_owned(),
        }),
        _ => Err(unknown()),
    }
}

fn author(record: &TaskRecord, actor: &Actor) -> String {
    match actor {
        Actor::Human => "human".to_owned(),
        Actor::Concierge => "you".to_owned(),
        Actor::Agent(agent) => name_of(record, agent),
    }
}

fn answer_words(answer: &HumanAnswer) -> String {
    match answer {
        HumanAnswer::Reply { text } | HumanAnswer::Reject { feedback: text } => text.clone(),
        HumanAnswer::Approve { comment } => {
            comment.clone().unwrap_or_else(|| "approved".to_owned())
        }
        HumanAnswer::Retry => "retry".to_owned(),
        HumanAnswer::Skip => "skip".to_owned(),
        HumanAnswer::Abort => "abort".to_owned(),
    }
}

/// Everything the human wrote in the thread.
pub(super) fn human_texts(thread: &[ThreadEntry]) -> Vec<String> {
    let texts = thread.iter().filter_map(|e| match &e.item {
        ThreadItem::Message {
            from: Actor::Human,
            text,
            ..
        } => Some(text.clone()),
        ThreadItem::Question {
            answer: Some(answer),
            ..
        } if answer.by == Actor::Human => Some(answer_words(&answer.answer)),
        _ => None,
    });
    texts.collect()
}

fn is_by_human(item: &ThreadItem) -> bool {
    match item {
        ThreadItem::Message { from, .. } => *from == Actor::Human,
        ThreadItem::Question { answer, .. } => {
            answer.as_ref().is_some_and(|a| a.by == Actor::Human)
        }
        _ => false,
    }
}

/// One line of the thread.
fn thread_line(record: &TaskRecord, item: &ThreadItem) -> Option<String> {
    const SHORT: usize = 400;
    const LONG: usize = 1000;
    Some(match item {
        ThreadItem::Message { from, to, text, .. } => {
            let to = to
                .as_ref()
                .map_or_else(|| "the task".to_owned(), |a| name_of(record, a));
            format!("{} → {to}: {}", author(record, from), excerpt(text, LONG))
        }
        ThreadItem::AgentMessage { from, text } => {
            format!("{}: {}", name_of(record, from), excerpt(text, SHORT))
        }
        ThreadItem::Update {
            from, update, text, ..
        } => format!(
            "{} told the user ({}): {}",
            name_of(record, from),
            snake(update),
            excerpt(text, SHORT)
        ),
        ThreadItem::Question {
            execution,
            agent,
            prompt,
            missing,
            answer,
            ..
        } => {
            let from = agent.as_ref().map_or_else(
                || "the run".to_owned(),
                |agent| {
                    name_of(
                        record,
                        &AgentRef {
                            execution: execution.clone(),
                            agent: agent.clone(),
                        },
                    )
                },
            );
            let answer = answer.as_ref().map_or_else(
                || "no answer yet".to_owned(),
                |a| {
                    format!(
                        "{} answered: {}",
                        author(record, &a.by),
                        excerpt(&answer_words(&a.answer), LONG)
                    )
                },
            );
            let prompt = excerpt(prompt, SHORT);
            let missing = match missing.as_slice() {
                [] => String::new(),
                names => format!(" (nobody wrote {})", names.join(", ")),
            };
            format!("{from} asked: {prompt}{missing} — {answer}")
        }
        ThreadItem::Document {
            name, version, by, ..
        } => format!(
            "{} published `{name}` (version {version})",
            author(record, by)
        ),
        ThreadItem::Proposal { from, title, .. } => {
            format!("{} proposed a new task: {title}", name_of(record, from))
        }
        ThreadItem::RunEnded {
            execution, status, ..
        } => {
            let run = record
                .executions
                .iter()
                .position(|r| r.execution == *execution)?;
            format!("run r{} ended: {}", run + 1, snake(status))
        }
        ThreadItem::Permission { agent, tool, .. } => {
            format!("{agent} waits for a permission of the user ({tool})")
        }
        ThreadItem::Delivered { work } => match &work.how {
            Delivery::Merged { into, .. } => {
                format!("the work of `{}` was merged into `{into}`", work.branch)
            }
            Delivery::PullRequest { url } => {
                format!("a pull request was opened for `{}`: {url}", work.branch)
            }
        },
        ThreadItem::TaskCreated
        | ThreadItem::RunStarted { .. }
        | ThreadItem::TaskClosed
        | ThreadItem::TaskReopened => return None,
    })
}

fn snake<T: serde::Serialize>(value: &T) -> String {
    serde_json::to_value(value)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default()
}

/// The runs, and the agents of those that go on.
fn write_agents(core: &Core, record: &TaskRecord, labels: &[(String, AgentRef)], out: &mut String) {
    let chief = recipient(core, record);
    for (n, run) in record.executions.iter().enumerate() {
        let status = core.exec_status(&run.execution).map(|s| snake(&s));
        let _ = writeln!(
            out,
            "- run r{} (`{}`): {}",
            n + 1,
            run.orchestration,
            status.as_deref().unwrap_or("unknown")
        );
        let agents = core.engine.agents(&run.execution);
        // Read from the journal: only worth it for a run with agents.
        let state = (!agents.is_empty())
            .then(|| core.exec_state(&run.execution))
            .flatten();
        for info in agents {
            let agent = AgentRef {
                execution: run.execution.clone(),
                agent: info.id.to_string(),
            };
            let _ = write!(
                out,
                "  - `r{}/{}` ({}{}): {}",
                n + 1,
                info.id,
                info.name,
                info.label
                    .as_ref()
                    .map_or_else(String::new, |l| format!(", {l}")),
                snake(&info.status)
            );
            if chief.as_ref() == Some(&agent) {
                out.push_str(", in charge");
            }
            if let Some(parent) = &info.parent {
                let _ = write!(out, ", created by {parent}");
            }
            if let Some(p) = &info.progress {
                let total = p.total.map_or_else(|| "?".to_owned(), |t| t.to_string());
                let _ = write!(out, ", at {}/{total}", p.current);
                if let Some(step) = &p.step {
                    let _ = write!(out, " ({})", excerpt(step, 120));
                }
            }
            for (label, _) in labels.iter().filter(|(_, a)| *a == agent) {
                let _ = write!(out, ", waits for the answer to {label}");
            }
            out.push('\n');
            let seen = state
                .as_ref()
                .and_then(|st| facts(st, info.id.as_str(), core.now()));
            if let Some(seen) = seen {
                let _ = writeln!(out, "    seen: {seen}");
            }
        }
    }
}

/// The wake-up message: the state of the task, computed by code, and the news.
pub(super) fn prompt(
    core: &Core,
    task: &TaskId,
    seen: Option<Timestamp>,
) -> Result<String, ApiError> {
    const LAST_ENTRIES: usize = 25;
    const LAST_OF_HUMAN: usize = 20;
    let board = core.board();
    let record = board
        .tasks
        .get(task)
        .ok_or_else(|| crate::api::unknown_task(task))?;
    let (news, labels, names) = {
        let desks = lock(&core.desks.desks);
        let wake = desks.get(task).and_then(|d| d.wake.as_ref());
        wake.map(|w| {
            let named = w.news.iter().filter_map(|n| match n {
                News::Message { id, .. } => Some((id.clone(), w.messages.label_of(id)?.to_owned())),
                _ => None,
            });
            let names: HashMap<String, String> = named.collect();
            (w.news.clone(), w.labels.clone(), names)
        })
        .unwrap_or_default()
    };
    // Who asked what, in the order of the labels.
    let asked: Vec<(String, AgentRef, String, Vec<String>)> = labels
        .iter()
        .filter_map(|(label, request)| {
            record.executions.iter().find_map(|run| {
                let state = core.engine.state(&run.execution)?;
                match &state.pending.get(request)?.kind {
                    PendingKind::Human {
                        prompt,
                        agent,
                        options,
                        ..
                    } => Some((
                        label.clone(),
                        AgentRef {
                            execution: run.execution.clone(),
                            agent: agent.clone()?,
                        },
                        prompt.clone(),
                        options.clone(),
                    )),
                    PendingKind::Permission { .. } => None,
                }
            })
        })
        .collect();
    let waiting: Vec<(String, AgentRef)> = asked
        .iter()
        .map(|(label, agent, ..)| (label.clone(), agent.clone()))
        .collect();

    let mut out = format!(
        "# State of the task\n\nTitle: {}\nNow: {}\n",
        record.title,
        core.now()
    );
    if let Some(p) = task_progress(core, task, record) {
        let _ = writeln!(out, "Done: {} of {}", p.done, p.total);
    }
    let head = std::mem::take(&mut out);
    if !record.success_criteria.is_empty() {
        out.push_str("\n## Success criteria\n\n");
        for criterion in &record.success_criteria {
            let _ = writeln!(out, "- {criterion}");
        }
    }
    out.push_str("\n## Runs and agents\n\n");
    write_agents(core, record, &waiting, &mut out);

    let agents = std::mem::take(&mut out);

    let thread = thread_of(core, task, record)?;
    let recent = thread.len().saturating_sub(LAST_ENTRIES);
    let of_human = thread[..recent]
        .iter()
        .enumerate()
        .rev()
        .filter(|(_, e)| is_by_human(&e.item))
        .nth(LAST_OF_HUMAN - 1)
        .map_or(0, |(n, _)| n);
    let lines: Vec<size::Line> = thread
        .iter()
        .enumerate()
        .filter(|(n, e)| *n >= recent || (*n >= of_human && is_by_human(&e.item)))
        .filter_map(|(_, e)| {
            let old = seen.is_some_and(|seen| e.ts <= seen);
            let new = if old { "" } else { "(new) " };
            Some(size::Line {
                text: format!("- {new}{}", thread_line(record, &e.item)?),
                keep: !old || is_by_human(&e.item),
            })
        })
        .collect();

    let notebook =
        std::fs::read_to_string(core.task(task)?.folder.concierge_notebook()).unwrap_or_default();
    let notebook = match notebook.trim() {
        "" => "(empty)",
        text => text,
    };
    let _ = write!(out, "\n## Your notebook\n\n{notebook}\n");

    out.push_str("\n# News\n");
    for item in &news {
        match item {
            News::Message { id, text, .. } => {
                let _ = write!(
                    out,
                    "\n- {}. The user wrote to the task:\n\n{}\n",
                    names.get(id).map_or("?", String::as_str),
                    quoted(text)
                );
            }
            News::Question(request) => {
                let label = labels.iter().find(|(_, r)| *r == request).map(|(l, _)| l);
                let Some((label, agent, prompt, options)) =
                    asked.iter().find(|(l, ..)| Some(l) == label)
                else {
                    continue;
                };
                let _ = write!(
                    out,
                    "\n- {label}: question of `{}`:\n\n{}\n",
                    name_of(record, agent),
                    quoted(prompt)
                );
                if !options.is_empty() {
                    let _ = writeln!(out, "\n  Its suggestions: {}", options.join(" | "));
                }
            }
            News::Stuck { execution, alert } => {
                let _ = write!(
                    out,
                    "\n- An agent looks stuck:\n\n{}\n",
                    quoted(&alert.to_string())
                );
                if let Ok(log) =
                    concierge::read_log_excerpt(core, execution.as_str(), Some(STUCK_LOG_EVENTS))
                {
                    let lines: Vec<&str> = log["events"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_str)
                        .collect();
                    let _ = write!(
                        out,
                        "\n  Last lines of the journal of its run:\n\n{}\n",
                        quoted(&lines.join("\n"))
                    );
                }
            }
        }
    }
    let locale = core.concierge.language();
    let _ = write!(
        out,
        "\nWrite to the user in {}.\n",
        concierge::language_name(&locale)
    );

    // An answer is looked for in the description: it stays whole for a question.
    let asks = news.iter().any(|n| matches!(n, News::Question(_)));
    let state = core.task(task)?.state();
    let documents = state.documents;
    if !documents.is_empty() {
        let _ = writeln!(
            out,
            "Only on significant new findings, use edit_summary once with baseRevision and operations. Cite name@version or name@version#item for a specific finding. Do not decide for the user. Retry only if retry=true. Current edition: {}",
            serde_json::to_string(&state.edition).unwrap_or_default()
        );
    }
    let middle = Middle {
        description: &record.description,
        documents: &documents,
        agents: &agents,
        may_shorten: !asks,
    };
    let around = size::chars(&head) + size::chars(&out);
    Ok(format!("{head}{}{out}", middle.write(lines, around)))
}

/// The parts of the message that give way when it is too long.
struct Middle<'a> {
    description: &'a str,
    documents: &'a BTreeMap<String, DocumentRecord>,
    agents: &'a str,
    may_shorten: bool,
}

impl Middle<'_> {
    /// `around`: the characters of the rest of the message.
    fn write(&self, lines: Vec<size::Line>, around: usize) -> String {
        let thread: usize = lines.iter().map(|l| size::chars(&l.text) + 1).sum();
        let may_go: usize = lines
            .iter()
            .filter(|l| !l.keep)
            .map(|l| size::chars(&l.text) + 1)
            .sum();
        let mut before = self.before(size::DESCRIPTION, size::SUMMARY);
        let mut over = (around + size::chars(&before) + thread).saturating_sub(size::TARGET_CHARS);
        if over > may_go && self.may_shorten {
            before = self.before(size::SHORT_DESCRIPTION, size::SHORT_SUMMARY);
            over = (around + size::chars(&before) + thread).saturating_sub(size::TARGET_CHARS);
        }
        let lines = size::thread(lines, over);
        if !lines.is_empty() {
            let _ = write!(
                before,
                "\n## Thread, oldest first\n\n{}\n",
                lines.join("\n")
            );
        }
        before
    }

    fn before(&self, description: usize, summary: usize) -> String {
        let text = excerpt(self.description, description);
        let mut out = format!("\n## Description\n\n{text}\n");
        let whole = size::chars(self.description.trim());
        if whole > description {
            let _ = writeln!(out, "\n({} more characters left out)", whole - description);
        }
        out.push_str(self.agents);
        if !self.documents.is_empty() {
            out.push_str("\n## Documents\n\n");
        }
        for (name, d) in self.documents {
            let counts = d.counts();
            let _ = write!(
                out,
                "- `{name}` @{} ({}): {} — {}",
                d.version,
                snake(&d.kind),
                d.title,
                excerpt(&d.summary, summary)
            );
            if counts.total > 0 {
                let _ = write!(
                    out,
                    " [{} items: {} to do, {} in progress, {} done, {} verified, {} dropped]",
                    counts.total,
                    counts.todo,
                    counts.doing,
                    counts.done,
                    counts.verified,
                    counts.dropped
                );
            }
            out.push('\n');
        }
        out
    }
}

fn quoted(text: &str) -> String {
    let lines: Vec<String> = text.lines().map(|l| format!("  > {l}")).collect();
    lines.join("\n")
}
