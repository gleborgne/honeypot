//! What the agents of a run did that outlives their running actions: the tests and their result,
//! the files written, their last words, and the tries that go nowhere.
//!
//! Beside the [`super::AgentPulse`] and not in it: the pulses go out with each reading of the
//! agents, and these lists are for HoneyPot alone. All of them are bounded.

use std::collections::{BTreeMap, BTreeSet};

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::pulse::{bare, doer, passed};
use super::said::last_sentence;
use super::shared_files::file_key;
use super::{Activity, ExecutionState, MAX_FACTS, TestResult};
use crate::checks::{CheckOutcome, SeenCheck, Shell, declared_checks};
use crate::event::ExecutionEvent;
use crate::stall::StallAttempt;
use crate::{HarnessKind, PlanStatus, Progress};

/// Most checks awaited at once in a run.
const MAX_OPEN: usize = 64;
/// Most files kept for a run, the latest ones.
const MAX_WRITTEN: usize = 300;
/// Most checks followed for one agent because they fail.
const MAX_FAILING: usize = 8;
/// Most files followed for one agent because it writes them again.
const MAX_REWRITTEN: usize = 20;
/// Most tries kept, the latest ones.
pub(crate) const MAX_ATTEMPTS: usize = 5;
/// Most compactions kept for one agent.
const MAX_COMPACTIONS: usize = 20;
/// Most files named in one try.
const MAX_ATTEMPT_FILES: usize = 5;
/// Longest line of parents followed.
const MAX_DEPTH: usize = 16;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WorkSeen {
    /// The checks that run.
    open: Vec<OpenCheck>,
    /// The last tests that ended, latest last. `changes_since` is not counted here.
    pub tests: Vec<TestResult>,
    /// The files an agent wrote for sure, by the key of [`file_key`].
    pub written: BTreeMap<String, Written>,
    pub said: Option<LastWords>,
    /// The last steps the agents in charge finished, latest last.
    pub steps_done: Vec<StepDone>,
    pub agents: BTreeMap<String, AgentWork>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct OpenCheck {
    agent: String,
    call: String,
    check: SeenCheck,
    /// HoneyPot runs it: its answer says whether it passed.
    asked: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Written {
    pub path: String,
    /// Who wrote it last.
    pub by: String,
    pub at: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LastWords {
    pub agent: String,
    pub text: String,
    pub at: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StepDone {
    pub at: Timestamp,
    pub text: String,
}

/// What one agent tried since its last success.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AgentWork {
    /// How many steps its plan had at first; the others were added.
    pub first_steps: u32,
    /// Its last check that passed.
    pub passed_at: Option<Timestamp>,
    checked_at: Option<Timestamp>,
    /// The checks that failed at their last run.
    pub failing: Vec<FailingCheck>,
    /// The files it wrote since its last tests that passed.
    pub rewritten: Vec<RewrittenFile>,
    /// Its last failed checks, whichever they are.
    pub failures: Vec<StallAttempt>,
    pub compactions: Vec<Compaction>,
    /// The last tests it ran.
    pub tests: Option<TestResult>,
    /// The files it wrote since they ended, by their key.
    changed: BTreeSet<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FailingCheck {
    key: String,
    pub name: String,
    /// Failures in a row.
    pub count: u32,
    /// The first of them.
    pub first_seq: u64,
    pub first_at: Timestamp,
    pub attempts: Vec<StallAttempt>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RewrittenFile {
    key: String,
    pub path: String,
    pub writes: u32,
    /// Checks that failed between two writes.
    pub failures: u32,
    /// Those since the last write.
    since_write: u32,
    pub first_seq: u64,
    pub first_at: Timestamp,
    last_seq: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Compaction {
    pub seq: u64,
    pub at: Timestamp,
}

/// Adds `item` at the end; the first ones leave when there are more than `max`.
fn push_last<T>(list: &mut Vec<T>, item: T, max: usize) {
    list.push(item);
    let over = list.len().saturating_sub(max);
    list.drain(..over);
}

impl WorkSeen {
    /// Nothing runs any more in the run.
    pub(super) fn ended(&mut self) {
        self.open.clear();
    }

    /// Whether the call is a check whose result is awaited.
    pub(super) fn awaits(&self, agent: &str, call: &str) -> bool {
        self.open.iter().any(|o| o.agent == agent && o.call == call)
    }

    fn taken(&mut self, agent: &str, call: &str) -> Option<OpenCheck> {
        let at = self
            .open
            .iter()
            .position(|o| o.agent == agent && o.call == call)?;
        Some(self.open.remove(at))
    }

    /// A new version of the plan of an agent, before it takes the place of `before`. `chief`:
    /// nobody created it.
    pub(super) fn plan_changed(
        &mut self,
        agent: &str,
        chief: bool,
        before: Option<&Progress>,
        now: &Progress,
        at: Timestamp,
    ) {
        let work = self.agents.entry(agent.to_owned()).or_default();
        if let Some(total) = now.total {
            let begun = before.is_some_and(|b| {
                b.current > 1 || b.steps.iter().any(|s| s.status == PlanStatus::Completed)
            });
            // Written step by step before the work starts, it is still the first version.
            if work.first_steps == 0
                || !begun
                || total < work.first_steps
                || before.is_some_and(|b| is_another(b, now))
            {
                work.first_steps = total;
            }
        }
        let Some(before) = before.filter(|_| chief) else {
            return;
        };
        let mut done: Vec<String> = now
            .steps
            .iter()
            .filter(|s| s.status == PlanStatus::Completed)
            .filter(|s| {
                let known = before.steps.iter().find(|b| b.title == s.title);
                known.is_some_and(|b| b.status != PlanStatus::Completed)
            })
            .map(|s| s.title.clone())
            .collect();
        if now.steps.is_empty() && before.steps.is_empty() && now.current > before.current {
            done.extend(before.step.clone());
        }
        for text in done {
            push_last(&mut self.steps_done, StepDone { at, text }, MAX_FACTS);
        }
    }

    fn wrote(&mut self, agent: &str, key: String, path: &str, seq: u64, at: Timestamp) {
        if self.written.len() >= MAX_WRITTEN && !self.written.contains_key(&key) {
            let oldest = self.written.iter().min_by_key(|(_, w)| w.at);
            if let Some(oldest) = oldest.map(|(key, _)| key.clone()) {
                self.written.remove(&oldest);
            }
        }
        let written = Written {
            path: path.to_owned(),
            by: agent.to_owned(),
            at,
        };
        self.written.insert(key.clone(), written);
        self.agents
            .entry(agent.to_owned())
            .or_default()
            .rewrote(key, path, seq, at);
    }

    /// The same tests ran again and nobody knows how they ended: the failure before them is no
    /// longer what the tests say, and neither is a success older than it.
    fn failure_in_doubt(&mut self, agent: &str, check: &SeenCheck) {
        let doubtful = |test: &TestResult| !test.passed && test.name.as_ref() == Some(&check.name);
        if self.tests.last().is_some_and(doubtful) {
            self.tests.clear();
        }
        if let Some(work) = self.agents.get_mut(agent)
            && work.tests.as_ref().is_some_and(doubtful)
        {
            work.tests = None;
        }
    }

    fn check_ended(
        &mut self,
        agent: &str,
        check: &SeenCheck,
        outcome: CheckOutcome,
        files: Vec<String>,
        seq: u64,
        at: Timestamp,
    ) {
        let work = self.agents.entry(agent.to_owned()).or_default();
        if check.is_test {
            let result = TestResult {
                passed: outcome.passed,
                count: outcome.count,
                failed: outcome.failed,
                name: Some(check.name.clone()),
                at,
                source: check.source,
                changes_since: 0,
            };
            work.tests = Some(result.clone());
            work.changed.clear();
            push_last(&mut self.tests, result, MAX_FACTS);
        }
        work.checked_at = Some(at);
        if outcome.passed {
            work.passed(check, at);
            return;
        }
        let attempt = StallAttempt {
            at,
            text: outcome.failure.unwrap_or_else(|| check.name.clone()),
            files,
        };
        work.failed(check, attempt, seq);
    }
}

/// Another plan, not the same one gone further.
fn is_another(before: &Progress, now: &Progress) -> bool {
    if before.steps.is_empty() || now.steps.is_empty() {
        return now.current < before.current;
    }
    let kept = |title: &str| before.steps.iter().any(|s| s.title == title);
    !now.steps.iter().any(|s| kept(&s.title))
}

/// Whether the check `key` also runs `other`: `cargo test` runs what `cargo test menu` does.
fn covers(key: &str, other: &str) -> bool {
    let parts = |key: &str| {
        let (command, folder) = key.rsplit_once(" @").unwrap_or((key, ""));
        (command.to_owned(), folder.to_owned())
    };
    let ((command, folder), (other, elsewhere)) = (parts(key), parts(other));
    let narrower = |rest: &str| rest.starts_with(' ') && !rest.contains("&&");
    folder == elsewhere
        && other
            .strip_prefix(&command)
            .is_some_and(|rest| rest.is_empty() || narrower(rest))
}

impl AgentWork {
    /// The last tests it ran, and how many files it wrote after them.
    pub(super) fn tests_now(&self) -> Option<TestResult> {
        Some(TestResult {
            changes_since: self.changed.len() as u32,
            ..self.tests.clone()?
        })
    }

    fn passed(&mut self, check: &SeenCheck, at: Timestamp) {
        self.passed_at = Some(at);
        self.failing.retain(|f| !covers(&check.key, &f.key));
        // The formatter that passes says nothing about tests that still fail.
        if check.is_test || self.failing.is_empty() {
            self.rewritten.clear();
            self.failures.clear();
        }
    }

    fn failed(&mut self, check: &SeenCheck, attempt: StallAttempt, seq: u64) {
        for file in &mut self.rewritten {
            file.since_write += 1;
        }
        push_last(&mut self.failures, attempt.clone(), MAX_ATTEMPTS);
        let known = self.failing.iter().position(|f| f.key == check.key);
        let mut failing = match known {
            Some(at) => self.failing.remove(at),
            None => FailingCheck {
                key: check.key.clone(),
                name: check.name.clone(),
                count: 0,
                first_seq: seq,
                first_at: attempt.at,
                attempts: Vec::new(),
            },
        };
        failing.count += 1;
        push_last(&mut failing.attempts, attempt, MAX_ATTEMPTS);
        push_last(&mut self.failing, failing, MAX_FAILING);
    }

    fn rewrote(&mut self, key: String, path: &str, seq: u64, at: Timestamp) {
        if self.tests.is_some() && self.changed.len() < MAX_WRITTEN {
            self.changed.insert(key.clone());
        }
        let known = self.rewritten.iter().position(|f| f.key == key);
        let mut file = match known {
            Some(at) => self.rewritten.remove(at),
            None => RewrittenFile {
                key,
                path: path.to_owned(),
                writes: 0,
                failures: 0,
                since_write: 0,
                first_seq: seq,
                first_at: at,
                last_seq: seq,
            },
        };
        file.writes += 1;
        file.failures += std::mem::take(&mut file.since_write);
        file.last_seq = seq;
        push_last(&mut self.rewritten, file, MAX_REWRITTEN);
    }

    /// It is over: what it tried is history.
    fn over(&mut self) {
        self.failing.clear();
        self.rewritten.clear();
        self.failures.clear();
        self.compactions.clear();
    }
}

impl ExecutionState {
    /// Folds an event, before it changes the pulse of its agent: a result needs its call.
    pub(super) fn see_work(&mut self, event: &ExecutionEvent, seq: u64, at: Timestamp) {
        // The human told it something: its memory was shortened for a good reason.
        if let ExecutionEvent::HumanMessage { agent, .. } = event
            && let Some(work) = self.work.agents.get_mut(agent)
        {
            work.compactions.clear();
        }
        let Some(agent) = doer(event) else {
            return;
        };
        match event {
            ExecutionEvent::ToolCall {
                tool,
                input,
                call_id: Some(call),
                ..
            } => {
                if let Some(check) = check_of(tool, input, &self.resolved_config) {
                    let open = OpenCheck {
                        agent: agent.to_owned(),
                        call: call.clone(),
                        check,
                        asked: bare(tool) == "run_check",
                    };
                    push_last(&mut self.work.open, open, MAX_OPEN);
                }
            }
            ExecutionEvent::ToolResult {
                call_id,
                output,
                is_error,
                ..
            } => self.see_result(agent, call_id, output, *is_error, (seq, at)),
            ExecutionEvent::AgentMessage { text, .. } => {
                if let Some(text) = last_sentence(text) {
                    self.work.said = Some(LastWords {
                        agent: agent.to_owned(),
                        text,
                        at,
                    });
                }
            }
            ExecutionEvent::ConversationCompacted { .. } => {
                let work = self.work.agents.entry(agent.to_owned()).or_default();
                push_last(
                    &mut work.compactions,
                    Compaction { seq, at },
                    MAX_COMPACTIONS,
                );
            }
            ExecutionEvent::AgentStatusChanged { status, .. } if !status.is_live() => {
                self.work.open.retain(|o| o.agent != agent);
                if let Some(work) = self.work.agents.get_mut(agent) {
                    work.over();
                }
            }
            // No call outlives its turn or its process.
            ExecutionEvent::AgentTurnCompleted { .. }
            | ExecutionEvent::AgentTurnStopped { .. }
            | ExecutionEvent::AgentError { .. }
            | ExecutionEvent::AgentSessionStarted { .. } => {
                self.work.open.retain(|o| o.agent != agent);
            }
            _ => {}
        }
    }

    fn see_result(
        &mut self,
        agent: &str,
        call: &str,
        output: &Value,
        failed: bool,
        (seq, at): (u64, Timestamp),
    ) {
        if let Some(OpenCheck { check, asked, .. }) = self.work.taken(agent, call) {
            let outcome = if asked {
                // One that could not run says nothing about the code.
                let answer = check_answer(output).filter(|_| !failed);
                answer.map(|(passed, text)| check.told(passed, &text))
            } else {
                check.ended(output, failed, self.tells_failures(agent))
            };
            if let Some(outcome) = outcome {
                let files = self.changed_before(agent);
                self.work
                    .check_ended(agent, &check, outcome, files, seq, at);
            } else if check.is_test && !asked && !failed {
                self.work.failure_in_doubt(agent, &check);
            }
            return;
        }
        let Some(track) = self.agents.get(agent).filter(|_| !failed) else {
            return;
        };
        let action = track.pulse.actions.iter().find(|a| a.call == call);
        let written = action
            .filter(|a| a.activity == Activity::Editing)
            .and_then(|a| a.target.clone());
        if let Some(path) = written {
            let key = file_key(track, &path);
            self.work.wrote(agent, key, &path, seq, at);
            self.team_wrote(agent, &path, at);
        }
    }

    /// Whether the harness of `agent` calls the result of a command that fails an error. The
    /// generic protocol and those that follow it do not always.
    fn tells_failures(&self, agent: &str) -> bool {
        let harness = self.agents.get(agent).and_then(|a| a.harness);
        !matches!(
            harness,
            Some(HarnessKind::Acp | HarnessKind::Opencode | HarnessKind::Antigravity)
        )
    }

    /// The files written since the last check of `agent`, by it or by those it created, latest
    /// first.
    fn changed_before(&self, agent: &str) -> Vec<String> {
        let since = self.work.agents.get(agent).and_then(|w| w.checked_at);
        let mut files: Vec<&Written> = self
            .work
            .written
            .values()
            .filter(|w| since.is_none_or(|since| w.at > since))
            .filter(|w| self.is_below(&w.by, agent))
            .collect();
        files.sort_by(|a, b| b.at.cmp(&a.at).then_with(|| a.path.cmp(&b.path)));
        let paths = files.into_iter().map(|w| w.path.clone());
        paths.take(MAX_ATTEMPT_FILES).collect()
    }

    /// Whether `agent` is `chief`, or was created by it or by one of those it created.
    pub(crate) fn is_below(&self, agent: &str, chief: &str) -> bool {
        let mut id = agent;
        for _ in 0..MAX_DEPTH {
            if id == chief {
                return true;
            }
            match self.agents.get(id).and_then(|a| a.parent.as_deref()) {
                Some(parent) => id = parent,
                None => return false,
            }
        }
        false
    }
}

/// The check a call runs. One left in the background answers before it ends: not awaited.
fn check_of(tool: &str, input: &Value, resolved_config: &Value) -> Option<SeenCheck> {
    if bare(tool) == "run_check" {
        let name = input.get("check")?.as_str()?;
        return Some(SeenCheck::of_project(
            name,
            &declared_checks(resolved_config),
        ));
    }
    let shell = match tool {
        "PowerShell" => Shell::PowerShell,
        "Bash" | "Shell" => Shell::Posix,
        _ => return None,
    };
    if input["run_in_background"] == true {
        return None;
    }
    let line = input.get("command")?.as_str()?;
    SeenCheck::of_command(line, shell, &declared_checks(resolved_config))
}

/// The answer of `run_check`: whether it passed, and what it printed.
fn check_answer(output: &Value) -> Option<(bool, String)> {
    let passed = passed(output)?;
    let text = crate::stall::error_text(output);
    let printed = match serde_json::from_str::<Value>(&text) {
        Ok(answer) => answer["output"].as_str().map(str::to_owned),
        // Its end was cut.
        Err(_) => Some(text.replace("\\n", "\n").replace("\\\"", "\"")),
    };
    let field = || output.get("output")?.as_str().map(str::to_owned);
    Some((passed, field().or(printed).unwrap_or_default()))
}

#[cfg(test)]
mod tests;
