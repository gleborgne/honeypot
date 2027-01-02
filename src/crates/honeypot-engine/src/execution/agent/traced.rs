//! What a session and its turns cost, for the performance traces (`honeypot-trace`). Nothing here
//! changes what an agent does, and nothing is worked out when the traces are off.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use honeypot_core::Actor;
use honeypot_harness::{HarnessEvent, SessionSpec};
use honeypot_trace::{AgentWork, Cause, Line, SessionStart, ToolUse, Tracer, TurnEnd, What};
use serde_json::Value;

use crate::execution::ctx::ExecutionCtx;
use crate::mailbox::InboxMessage;
use crate::mcp::mcp_role;
use crate::messages::for_agent;
use crate::sync::lock;
use crate::turns::Outgoing;

use super::turn::Turn;
use super::{AgentRun, toolset::hidden_tools};

/// `None`: the traces are off.
pub(super) fn session(
    ctx: &ExecutionCtx,
    run: &AgentRun,
    spec: &SessionSpec,
    handover: bool,
) -> Option<SessionStart> {
    ctx.services.tracer.is_on().then(|| SessionStart {
        profile: run.agent.name.clone(),
        harness: run.agent.harness,
        model: spec.model.clone(),
        effort: spec.effort.clone(),
        resumed: spec.resume.is_some(),
        handover,
        failed: false,
        // Told once: another session may use the same slot.
        queued_ms: ms(std::mem::take(&mut *lock(&run.trace.queued))),
        instructions_bytes: size(spec.system_prompt.as_deref().unwrap_or_default()),
        tools_bytes: match &spec.mcp_config {
            Some(_) => {
                honeypot_mcp::tools_bytes(mcp_role(run.role), &hidden_tools(ctx, run)) as u64
            }
            None => 0,
        },
        skills: count(spec.skills.len()),
        mcp_servers: count(spec.mcp_servers.len()),
    })
}

pub(super) fn started(ctx: &ExecutionCtx, run: &AgentRun, start: SessionStart, took: Duration) {
    ctx.services.tracer.write(|| {
        let line = Line::now(What::Session(start)).took(took);
        line.task(ctx.task.id.as_str())
            .run(ctx.id.as_str())
            .agent(run.id.as_str())
    });
}

/// Follows the turns of one session.
pub(super) struct Probe<'a> {
    tracer: &'a Tracer,
    ctx: &'a ExecutionCtx,
    run: &'a AgentRun,
    /// The running turn.
    turn: Option<Running>,
}

struct Running {
    began: Instant,
    work: AgentWork,
    /// The calls without an answer yet, by their id.
    calls: HashMap<String, Call>,
    /// Since when at least one tool works.
    busy: Option<Instant>,
    tools_took: Duration,
    /// Bytes of the answers of the human in its message.
    answered: usize,
}

struct Call {
    began: Instant,
    tool: String,
    program: Option<String>,
}

impl<'a> Probe<'a> {
    pub fn new(ctx: &'a ExecutionCtx, run: &'a AgentRun) -> Self {
        Self {
            tracer: &ctx.services.tracer,
            ctx,
            run,
            turn: None,
        }
    }

    /// `sent` is about to start a turn, played by `model`.
    pub fn begin(&mut self, sent: &Outgoing, model: Option<&str>) {
        if !self.tracer.is_on() {
            return;
        }
        self.cut();
        let mut causes = std::mem::take(&mut *lock(&self.run.trace.causes));
        for message in &sent.humans {
            causes.insert(match message.by {
                Actor::Concierge => Cause::Concierge,
                Actor::Human | Actor::Agent(_) => Cause::Human,
            });
        }
        let answered = std::mem::take(&mut *lock(&self.run.trace.answered));
        let text = sent.text.as_ref().map_or("", |m| m.text.as_str());
        // What the human or its parent asked for is no overhead, even told again to a new
        // conversation.
        let whole = text.contains(self.run.prompt.trim_end());
        let task = if whole || causes.contains(&Cause::Start) {
            let task = &self.ctx.task;
            let criteria: usize = task.success_criteria.iter().map(String::len).sum();
            let asked = self.run.trace.asked_bytes;
            (task.title.len() + task.description.trim_end().len() + criteria + asked) as u64
        } else {
            0
        };
        let own = size(text).saturating_sub(task + answered as u64);
        // The words of the human and those of HoneyPot are not told apart any more.
        let again = causes.contains(&Cause::Account);
        let work = AgentWork {
            harness: Some(self.run.agent.harness),
            model: model.map(str::to_owned),
            causes,
            prompt_bytes: length(sent),
            own_bytes: if again { 0 } else { own },
            again_bytes: if again { own } else { 0 },
            ..AgentWork::default()
        };
        self.turn = Some(Running {
            began: Instant::now(),
            work,
            calls: HashMap::new(),
            busy: None,
            tools_took: Duration::ZERO,
            answered,
        });
    }

    /// The harness did not take the message: it starts a turn of another session.
    pub fn not_begun(&mut self) {
        if let Some(turn) = self.turn.take() {
            let mut causes = turn.work.causes;
            lock(&self.run.trace.causes).append(&mut causes);
            *lock(&self.run.trace.answered) += turn.answered;
        }
    }

    /// HoneyPot wrote in the running turn.
    pub fn added(&mut self, sent: &Outgoing) {
        if let Some(turn) = &mut self.turn {
            turn.work.added_bytes += sent.text.as_ref().map_or(0, |m| size(&m.text));
        }
    }

    pub fn event(&mut self, event: &HarnessEvent) {
        let Some(turn) = &mut self.turn else { return };
        let work = &mut turn.work;
        if matches!(
            event,
            HarnessEvent::Message { .. }
                | HarnessEvent::MessageDelta { .. }
                | HarnessEvent::ToolCall { .. }
        ) {
            work.first_ms
                .get_or_insert_with(|| ms(turn.began.elapsed()));
        }
        match event {
            HarnessEvent::ToolCall { id, name, input } => {
                let used = work.tools.entry(name.clone()).or_default();
                used.add(ToolUse {
                    n: 1,
                    sent: weight(input),
                    ..ToolUse::default()
                });
                if !id.is_empty() {
                    let now = Instant::now();
                    turn.busy.get_or_insert(now);
                    let call = Call {
                        began: now,
                        tool: name.clone(),
                        program: program(name, input),
                    };
                    turn.calls.insert(id.clone(), call);
                }
            }
            HarnessEvent::ToolResult {
                id,
                output,
                is_error,
            } => {
                let Some(call) = turn.calls.remove(id) else {
                    return;
                };
                let took = call.began.elapsed();
                work.tools
                    .entry(call.tool.clone())
                    .or_default()
                    .add(ToolUse {
                        ms: ms(took),
                        failed: u32::from(*is_error),
                        read: weight(output),
                        ..ToolUse::default()
                    });
                if turn.calls.is_empty() {
                    turn.tools_took += turn.busy.take().map_or(Duration::ZERO, |b| b.elapsed());
                }
                if self.tracer.is_slow_tool(took) {
                    self.write(
                        What::Tool {
                            tool: call.tool,
                            program: call.program,
                            failed: *is_error,
                        },
                        took,
                    );
                }
            }
            HarnessEvent::Compacted { .. } => work.compacted += 1,
            HarnessEvent::TurnCompleted { usage } => {
                work.tokens = usage.and_then(honeypot_harness::TokenUsage::counted);
            }
            _ => {}
        }
    }

    pub fn end(&mut self, end: TurnEnd) {
        self.finish(Some(end));
    }

    /// The session is over. A turn that is still there ended with it.
    pub fn left(&mut self, turn: &Turn) {
        match turn {
            Turn::Parked { .. } => self.end(TurnEnd::Parked),
            Turn::SignedOut { .. } => self.end(TurnEnd::SignedOut),
            Turn::Exhausted { .. } => self.end(TurnEnd::OutOfCredit),
            Turn::End(_) => self.end(TurnEnd::Failed),
            Turn::Asleep { .. } | Turn::Stopped { .. } | Turn::Reopen { .. } => self.cut(),
        }
    }

    /// Nobody said how it ended.
    fn cut(&mut self) {
        self.finish(None);
    }

    fn finish(&mut self, end: Option<TurnEnd>) {
        let Some(turn) = self.turn.take() else { return };
        let busy = turn.busy.map_or(Duration::ZERO, |b| b.elapsed());
        let context = self.ctx.with_agent(&self.run.id, |e| e.context.now());
        let work = AgentWork {
            tools_ms: ms(turn.tools_took + busy),
            context: context.and_then(|c| c.tokens),
            end,
            ..turn.work
        };
        self.write(What::Turn(Box::new(work)), turn.began.elapsed());
    }

    fn write(&self, what: What, took: Duration) {
        self.tracer.write(|| {
            let line = Line::now(what).took(took);
            line.task(self.ctx.task.id.as_str())
                .run(self.ctx.id.as_str())
                .agent(self.run.id.as_str())
        });
    }
}

/// The run was cancelled, or an error ended it.
impl Drop for Probe<'_> {
    fn drop(&mut self) {
        self.cut();
    }
}

fn ms(took: Duration) -> u64 {
    u64::try_from(took.as_millis()).unwrap_or(u64::MAX)
}

fn size(text: &str) -> u64 {
    text.len() as u64
}

/// How long the message is, without a copy of its pictures.
fn length(sent: &Outgoing) -> u64 {
    let own = sent.text.as_ref().map(|m| size(&m.text));
    let words = |m: &InboxMessage| size(&for_agent(&m.by, m.message.text.clone()));
    let parts = own.into_iter().chain(sent.humans.iter().map(words));
    // An empty line between two of them, as `UserMessage::merge` does.
    parts
        .filter(|size| *size > 0)
        .reduce(|all, size| all + 2 + size)
        .unwrap_or(0)
}

fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

/// About how long the text of `value` is. A picture is no text.
fn weight(value: &Value) -> u64 {
    match value {
        Value::Null | Value::Bool(_) | Value::Number(_) => 4,
        Value::String(text) => size(text),
        Value::Array(all) => all.iter().map(weight).sum(),
        Value::Object(all) if all.get("type").is_some_and(|t| t == "image") => 0,
        Value::Object(all) => all.iter().map(|(k, v)| size(k) + weight(v)).sum(),
    }
}

/// The program a shell command starts, past a change of folder. `None` unless its name is plain:
/// the rest of a command may hold a path or a secret, and is never written.
fn program(tool: &str, input: &Value) -> Option<String> {
    if !["Bash", "PowerShell", "Shell"].contains(&tool) {
        return None;
    }
    let command = input.get("command")?.as_str()?;
    let mut parts = command.split(['&', ';', '\n', '|']).map(str::trim);
    let part = parts.find(|p| !p.is_empty() && *p != "cd" && !p.starts_with("cd "))?;
    // What looks like a program may be in the middle of a quoted folder.
    let before = &command[..part.as_ptr() as usize - command.as_ptr() as usize];
    if before.contains(['"', '\'', '`', '\\', '(']) {
        return None;
    }
    let name = part.split_whitespace().next()?;
    let plain = name.len() <= 24
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_');
    plain.then(|| name.to_owned())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn only_a_plain_program_name_is_kept_of_a_command() {
        let of = |command: &str| program("Bash", &json!({ "command": command }));
        assert_eq!(of("cd src && cargo test -p x").as_deref(), Some("cargo"));
        assert_eq!(of("git status\nls").as_deref(), Some("git"));
        for hidden in [
            "TOKEN=abc curl x",
            "/home/me/run.sh",
            r"C:\me\a.exe",
            "'x y'",
            "",
            "Sk3cr3t",
            "cd \"a & private\" && ls",
        ] {
            assert_eq!(of(hidden), None, "{hidden}");
        }
        assert_eq!(program("Bash", &json!({ "path": "a" })), None);
        assert_eq!(program("Edit", &json!({ "command": "git" })), None);
    }

    #[test]
    fn a_message_is_as_long_as_what_is_sent() {
        let from = |by: Actor, text: &str| InboxMessage {
            id: String::new(),
            message: honeypot_harness::UserMessage::text(text),
            attachments: Vec::new(),
            by,
            delivery: honeypot_core::MessageDelivery::Immediate,
            hold: false,
            tracked: false,
        };
        let humans = vec![from(Actor::Human, "Go."), from(Actor::Concierge, "Stop.")];
        for sent in [
            Outgoing::default(),
            Outgoing::humans(humans.clone()),
            Outgoing::text("News.").with(humans),
        ] {
            assert_eq!(length(&sent), size(&sent.message().text));
        }
    }

    #[test]
    fn a_picture_weighs_nothing() {
        let picture =
            json!([{ "type": "image", "data": "AAAA" }, { "type": "text", "text": "abc" }]);
        assert_eq!(weight(&picture), 4 + 4 + 4 + 3);
    }
}
