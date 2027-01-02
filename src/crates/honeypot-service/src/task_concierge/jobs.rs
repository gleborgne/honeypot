//! The small jobs of the concierge: one message, no tool, a JSON answer that is checked.
//!
//! They only write text that helps to read. Nothing waits for them and nothing depends on them:
//! off, busy, out of budget or wrong, a job fails with its reason ([`Unavailable`]) and the facts
//! are still there. A task whose text comes from outside (§5) never has one.

use std::collections::VecDeque;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use honeypot_config::model::Effort;
use honeypot_config::resolve::ResolvedAgent;
use honeypot_core::TaskId;
use honeypot_core::concierge::{ConciergeEvent, SmallJob};
use honeypot_engine::{ConciergeOutcome, ConciergeRun, ConciergeWork};
use serde::de::DeserializeOwned;
use tokio::sync::OnceCell;
use tokio::time::Instant;

use super::size::chars;
use crate::concierge::{self, JOB_PREFIX, WakeSession};
use crate::core::{Core, lock};
use crate::error::{ApiError, ApiResult};

pub(crate) mod note;
pub(crate) mod pull_request;
pub(crate) mod since;
pub(crate) mod split;
pub(crate) mod versions;

/// Longest job, once it has its slot.
const JOB_MAX: Duration = Duration::from_secs(60);
/// What the fallback agent gets at least, when the first one is out of quota.
const FALLBACK_MIN: Duration = Duration::from_secs(15);
/// Longest wait for a slot when a person waits.
const PERSON_WAIT: Duration = Duration::from_secs(10);
/// Longest wait for a slot when nobody waits.
const BACKGROUND_WAIT: Duration = Duration::from_secs(600);
/// Most texts kept in memory.
const MAX_KEPT: usize = 100;

/// Why a small job gives nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Unavailable {
    /// The human turned the concierge off.
    Off,
    /// It is on, but its agent file is wrong, or no harness can run it.
    NoAgent,
    ExternalContent,
    Budget,
    Quota,
    /// No free slot, or the same text is being written.
    Busy,
    Timeout,
    Harness(String),
    /// Its answer was refused.
    Unusable,
}

impl Unavailable {
    /// Clients translate it (`ui.concierge.unavailable.*`).
    pub fn code(&self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::NoAgent => "no_agent",
            Self::ExternalContent => "external_content",
            Self::Budget => "budget",
            Self::Quota => "quota",
            Self::Busy => "busy",
            Self::Timeout => "timeout",
            Self::Harness(_) => "harness_error",
            Self::Unusable => "unusable_answer",
        }
    }
}

impl From<Unavailable> for ApiError {
    fn from(why: Unavailable) -> Self {
        let message = match &why {
            Unavailable::Harness(message) => format!("the concierge failed: {message}"),
            _ => format!("the concierge cannot write this now ({})", why.code()),
        };
        Self::conflict("concierge_unavailable", message).with("reason", why.code())
    }
}

/// Why no job can start now. `task`: the one it is about.
pub(crate) fn reason_now(core: &Core, task: Option<&TaskId>) -> Option<Unavailable> {
    if task.is_some_and(|task| is_external(core, task)) {
        return Some(Unavailable::ExternalContent);
    }
    if !core.concierge.settings().enabled {
        return Some(Unavailable::Off);
    }
    if !concierge::is_on(core) {
        return Some(Unavailable::NoAgent);
    }
    let max = core.concierge.settings().max_task_wakeups_per_day;
    if core.concierge.task_wakeups_today(core.now()) >= max {
        return Some(Unavailable::Budget);
    }
    concierge::small_jobs_agent(core)
        .is_none()
        .then_some(Unavailable::Quota)
}

fn is_external(core: &Core, task: &TaskId) -> bool {
    let board = core.board();
    board.tasks.get(task).is_none_or(|r| r.external_content)
}

struct Ask {
    job: SmallJob,
    /// `None`: it is about several tasks.
    task: Option<TaskId>,
    /// The rules, with the shape of the answer.
    system: String,
    /// The data.
    prompt: String,
    /// Nobody waits for it.
    background: bool,
}

/// Runs one job and reads its answer.
async fn ask<T: DeserializeOwned>(core: &Arc<Core>, ask: Ask) -> Result<T, Unavailable> {
    if let Some(why) = reason_now(core, ask.task.as_ref()) {
        return Err(why);
    }
    let mut agent = concierge::small_jobs_agent(core).ok_or(Unavailable::Quota)?;
    let at = core.now();
    // Another job may take the last one meanwhile.
    if !core.concierge.reserve_task_wake(at) {
        return Err(Unavailable::Budget);
    }
    let wake = format!("{JOB_PREFIX}{}", uuid::Uuid::new_v4());
    let event = ConciergeEvent::SmallJob {
        wake: wake.clone(),
        job: ask.job,
        task: ask.task.clone(),
        harness: agent.harness,
        model: agent.model.clone(),
        prompt_chars: u64::try_from(chars(&ask.prompt)).ok(),
    };
    if let Err(e) = core.concierge.append_task_wake(event, at) {
        core.concierge.give_back_task_wake(at);
        return Err(Unavailable::Harness(e.to_string()));
    }
    let max_wait = if ask.background {
        BACKGROUND_WAIT
    } else {
        PERSON_WAIT
    };
    let started = Instant::now();
    let mut max_duration = JOB_MAX;
    loop {
        let fallback = agent.fallback.take();
        let (harness, model) = (agent.harness, agent.model.clone());
        let end = core
            .engine
            .run_concierge(ConciergeRun {
                wake: wake.clone(),
                agent: small(agent, &ask.system),
                prompt: ask.prompt.clone(),
                max_duration,
                max_wait: Some(max_wait),
                work: ConciergeWork::Job {
                    background: ask.background,
                    job: ask.job,
                    task: ask.task.clone(),
                },
            })
            .await;
        let session = WakeSession {
            wake: &wake,
            task: ask.task.as_ref(),
            harness,
            model,
        };
        core.concierge
            .session_ended(&session, end.session, core.now());
        match (end.outcome, fallback) {
            (ConciergeOutcome::Finished, _) => {
                return parse(&end.answer).ok_or_else(|| {
                    tracing::info!(%wake, job = ?ask.job, "the answer of a small job is not the JSON it was asked for");
                    Unavailable::Unusable
                });
            }
            (ConciergeOutcome::Quota, Some(other)) if !core.engine.quota_paused(other.harness) => {
                agent = *other;
                max_duration = JOB_MAX.saturating_sub(started.elapsed()).max(FALLBACK_MIN);
            }
            (ConciergeOutcome::Quota, _) => return Err(Unavailable::Quota),
            (ConciergeOutcome::Busy, _) => return Err(Unavailable::Busy),
            (ConciergeOutcome::Timeout, _) => return Err(Unavailable::Timeout),
            (ConciergeOutcome::HarnessError(message), _) => {
                return Err(Unavailable::Harness(message));
            }
        }
    }
}

/// The agent of the file, with the rules of the job and little thinking.
fn small(mut agent: ResolvedAgent, system: &str) -> ResolvedAgent {
    agent.instructions = Some(system.to_owned());
    if agent.effort.is_none() {
        agent.effort = Effort::new("low").ok();
    }
    agent
}

/// The JSON object of an answer. Some models put it in a code block; nothing else is forgiven.
fn parse<T: DeserializeOwned>(answer: &str) -> Option<T> {
    let (start, end) = (answer.find('{')?, answer.rfind('}')?);
    serde_json::from_str(answer.get(start..=end)?).ok()
}

/// The lines of a text, once they are written.
type Text = Arc<OnceCell<Vec<String>>>;

/// Texts by what they are written from.
#[derive(Default)]
struct Shelf(Mutex<VecDeque<(u64, Text)>>);

impl Shelf {
    fn cell(&self, key: u64) -> Text {
        let mut kept = lock(&self.0);
        if let Some((_, cell)) = kept.iter().find(|(k, _)| *k == key) {
            return Arc::clone(cell);
        }
        if kept.len() >= MAX_KEPT {
            kept.pop_front();
        }
        let cell = Text::default();
        kept.push_back((key, Arc::clone(&cell)));
        cell
    }

    fn remove(&self, key: u64) {
        lock(&self.0).retain(|(k, _)| *k != key);
    }
}

/// The texts already written, and those being written again.
#[derive(Default)]
pub(crate) struct Kept {
    texts: Shelf,
    again: Shelf,
}

impl Kept {
    /// `lines` take the place of the text of `key`.
    fn replace(&self, key: u64, lines: &[String]) {
        self.texts.remove(key);
        // Never written yet: the cell is new.
        let _ = self.texts.cell(key).set(lines.to_vec());
        self.again.remove(key);
    }
}

fn key(question: &Ask) -> u64 {
    let mut hasher = DefaultHasher::new();
    (question.job, &question.system, &question.prompt).hash(&mut hasher);
    hasher.finish()
}

/// Runs the job of `question` and checks its answer.
async fn run<T, C>(core: &Arc<Core>, question: Ask, check: C) -> Result<Vec<String>, Unavailable>
where
    T: DeserializeOwned,
    C: FnOnce(T, &str) -> Option<Vec<String>>,
{
    let prompt = question.prompt.clone();
    let answer: T = ask(core, question).await?;
    check(answer, &prompt).ok_or(Unavailable::Unusable)
}

/// The text of `ask`, written once: the same question again gives the same text, and two at the
/// same time share one job. `check` makes the lines of the answer, or refuses it.
async fn once<T, C>(core: &Arc<Core>, question: Ask, check: C) -> ApiResult<Vec<String>>
where
    T: DeserializeOwned + Send + 'static,
    C: FnOnce(T, &str) -> Option<Vec<String>> + Send + 'static,
{
    let cell = core.kept.texts.cell(key(&question));
    // On its own: a client that leaves does not cut a session half way.
    let core = Arc::clone(core);
    let work = tokio::spawn(async move {
        let write = || run(&core, question, check);
        cell.get_or_try_init(write).await.cloned()
    });
    Ok(work.await.map_err(ApiError::internal)??)
}

/// The text of `ask`, written again whatever is kept, then kept in its place. A failure leaves the
/// text that was there. Two at the same time share one job.
async fn again<T, C>(core: &Arc<Core>, question: Ask, check: C) -> ApiResult<Vec<String>>
where
    T: DeserializeOwned + Send + 'static,
    C: FnOnce(T, &str) -> Option<Vec<String>> + Send + 'static,
{
    let key = key(&question);
    let cell = core.kept.again.cell(key);
    let core = Arc::clone(core);
    let work = tokio::spawn(async move {
        let write = || async {
            let lines = run(&core, question, check).await?;
            core.kept.replace(key, &lines);
            Ok::<_, Unavailable>(lines)
        };
        cell.get_or_try_init(write).await.cloned()
    });
    Ok(work.await.map_err(ApiError::internal)??)
}

/// Reads files and journals, off the async threads.
async fn reading<T: Send + 'static>(
    read: impl FnOnce() -> ApiResult<T> + Send + 'static,
) -> ApiResult<T> {
    tokio::task::spawn_blocking(read)
        .await
        .map_err(ApiError::internal)?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, PartialEq, serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Answer {
        text: String,
    }

    #[test]
    fn only_the_json_asked_for_is_read() {
        let read = |answer: &str| parse::<Answer>(answer).map(|a| a.text);
        assert_eq!(read(r#"{"text":"a"}"#).as_deref(), Some("a"));
        let block = "```json\n{\"text\":\"a {b}\"}\n```";
        assert_eq!(read(block).as_deref(), Some("a {b}"));
        for wrong in ["", "a", "}{", r#"{"text":1}"#, r#"{"text":"a","more":1}"#] {
            assert_eq!(read(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn the_kept_texts_are_bounded() {
        let kept = Shelf::default();
        for key in 0..500 {
            kept.cell(key);
        }
        assert_eq!(lock(&kept.0).len(), MAX_KEPT);
        assert!(Arc::ptr_eq(&kept.cell(499), &kept.cell(499)));
    }

    #[test]
    fn a_text_written_again_takes_the_place_of_the_first() {
        let kept = Kept::default();
        let first = kept.texts.cell(1);
        first.set(vec!["old".into()]).unwrap();
        let redo = kept.again.cell(1);
        assert_eq!(kept.texts.cell(1).get(), first.get());
        kept.replace(1, &["new".into()]);
        assert_eq!(kept.texts.cell(1).get().unwrap(), &["new"]);
        // The next one is another job.
        assert!(!Arc::ptr_eq(&kept.again.cell(1), &redo));
    }
}
