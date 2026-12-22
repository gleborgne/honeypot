//! The calm task screen's activity summary: a few facts per step.

use honeypot_client::*;
use honeypot_core::StepState;
use honeypot_i18n::{tr, trf, trn};

use crate::style::AppIcon;

/// One line of the activity summary: what happened in a step, in words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActivityFact {
    /// An agent modified `files` distinct files.
    Wrote {
        agent: String,
        files: usize,
    },
    /// An agent ran `n` commands.
    Ran {
        agent: String,
        n: usize,
    },
    /// The latest test run of the step.
    Tests {
        passed: u32,
        failed: u32,
    },
    /// An agent asked `n` permissions.
    Permission {
        agent: String,
        n: usize,
    },
    Question,
    Review,
    /// `n` errors (failed tool calls, agent errors).
    Errors {
        n: usize,
    },
    Artifact {
        name: String,
    },
    Checkpoint,
    /// The human answered `n` decisions.
    Answered {
        n: usize,
    },
    /// The human sent `n` instructions.
    Instructions {
        n: usize,
    },
    StepSucceeded,
    StepFailed,
}

impl ActivityFact {
    pub fn text(&self) -> String {
        match self {
            ActivityFact::Wrote { agent, files } => trf(
                if *files == 1 {
                    "ui.activity.wrote.one"
                } else {
                    "ui.activity.wrote.other"
                },
                &[("agent", agent.clone()), ("n", files.to_string())],
            )
            .to_string(),
            ActivityFact::Ran { agent, n } => trf(
                if *n == 1 {
                    "ui.activity.ran.one"
                } else {
                    "ui.activity.ran.other"
                },
                &[("agent", agent.clone()), ("n", n.to_string())],
            )
            .to_string(),
            ActivityFact::Tests { passed, failed: 0 } => trn("ui.activity.tests_ok", passed),
            ActivityFact::Tests { passed, failed } => trf(
                "ui.activity.tests_failed",
                &[
                    ("passed", passed.to_string()),
                    ("failed", failed.to_string()),
                ],
            )
            .to_string(),
            ActivityFact::Permission { agent, n } => trf(
                if *n == 1 {
                    "ui.activity.permission.one"
                } else {
                    "ui.activity.permission.other"
                },
                &[("agent", agent.clone()), ("n", n.to_string())],
            )
            .to_string(),
            ActivityFact::Question => tr("ui.activity.question"),
            ActivityFact::Review => tr("ui.activity.review"),
            ActivityFact::Errors { n } => trn(
                if *n == 1 {
                    "ui.activity.errors.one"
                } else {
                    "ui.activity.errors.other"
                },
                n,
            )
            .to_string(),
            ActivityFact::Artifact { name } => {
                trf("ui.activity.artifact", &[("name", name.clone())]).to_string()
            }
            ActivityFact::Checkpoint => tr("ui.activity.checkpoint"),
            ActivityFact::Answered { n } => trn(
                if *n == 1 {
                    "ui.activity.answered.one"
                } else {
                    "ui.activity.answered.other"
                },
                n,
            )
            .to_string(),
            ActivityFact::Instructions { n } => trn(
                if *n == 1 {
                    "ui.activity.instructions.one"
                } else {
                    "ui.activity.instructions.other"
                },
                n,
            )
            .to_string(),
            ActivityFact::StepSucceeded => tr("ui.activity.step_succeeded"),
            ActivityFact::StepFailed => tr("ui.activity.step_failed"),
        }
    }

    pub fn icon(&self) -> AppIcon {
        match self {
            ActivityFact::Wrote { .. } => AppIcon::FileWrite,
            ActivityFact::Ran { .. } => AppIcon::Terminal,
            ActivityFact::Tests { failed: 0, .. } | ActivityFact::StepSucceeded => {
                AppIcon::CircleCheck
            }
            ActivityFact::Tests { .. } | ActivityFact::Errors { .. } | ActivityFact::StepFailed => {
                AppIcon::CircleAlert
            }
            ActivityFact::Permission { .. } => AppIcon::Permission,
            ActivityFact::Question | ActivityFact::Review => AppIcon::HumanGate,
            ActivityFact::Artifact { .. } => AppIcon::FileNew,
            ActivityFact::Checkpoint => AppIcon::Rollback,
            ActivityFact::Answered { .. } | ActivityFact::Instructions { .. } => AppIcon::Chat,
        }
    }

    /// Red for errors and failed tests, else calm.
    pub fn is_problem(&self) -> bool {
        matches!(self, ActivityFact::Errors { .. } | ActivityFact::StepFailed)
            || matches!(self, ActivityFact::Tests { failed, .. } if *failed > 0)
    }
}

/// The facts of one step, for the activity tab.
#[derive(Debug, Clone, PartialEq)]
pub struct ActivityStep {
    pub step: String,
    pub state: Option<StepState>,
    pub facts: Vec<ActivityFact>,
}

/// At most this many facts per step: the summary stays a summary.
pub const ACTIVITY_MAX_FACTS: usize = 10;

/// Adds `n` to the counter of `key` in a small ordered map (keeps the first-seen order).
fn bump<K: PartialEq>(list: &mut Vec<(K, usize)>, key: K, n: usize) {
    if let Some(entry) = list.iter_mut().find(|(k, _)| *k == key) {
        entry.1 += n;
    } else {
        list.push((key, n));
    }
}

/// The activity summary: a few facts per step, built from the log, newest step first. `steps`
/// gives the order and the states; log lines without a step (status changes) are left out.
pub fn activity_summary(entries: &[LogEntry], steps: &[StepView]) -> Vec<ActivityStep> {
    // Steps in log order, then sorted by the orchestration order.
    let mut seen: Vec<String> = Vec::new();
    for entry in entries {
        if let Some(step) = &entry.step
            && !seen.contains(step)
        {
            seen.push(step.clone());
        }
    }
    let position = |step: &str| {
        steps
            .iter()
            .position(|s| s.id.as_str() == step)
            .unwrap_or(usize::MAX)
    };
    seen.sort_by_key(|s| position(s));
    seen.reverse();
    seen.into_iter()
        .map(|step| {
            let facts = step_facts(entries.iter().filter(|e| e.step.as_deref() == Some(&step)));
            let state = steps
                .iter()
                .find(|s| s.id.as_str() == step)
                .map(|s| s.state);
            ActivityStep { step, state, facts }
        })
        .filter(|s| !s.facts.is_empty())
        .collect()
}

fn step_facts<'a>(entries: impl Iterator<Item = &'a LogEntry>) -> Vec<ActivityFact> {
    let mut wrote: Vec<(String, Vec<String>)> = Vec::new();
    let mut ran: Vec<(String, usize)> = Vec::new();
    let mut permissions: Vec<(String, usize)> = Vec::new();
    let mut tests: Option<(u32, u32)> = None;
    let (mut errors, mut answered, mut instructions) = (0, 0, 0);
    let (mut question, mut review, mut checkpoint) = (false, false, false);
    let mut artifacts: Vec<String> = Vec::new();
    let mut end: Option<ActivityFact> = None;
    for entry in entries {
        let agent = entry.agent.clone().unwrap_or_default();
        match &entry.fact {
            LogFact::Wrote(path) => {
                let base = path.split("  ").next().unwrap_or(path).to_owned();
                match wrote.iter_mut().find(|(a, _)| *a == agent) {
                    Some((_, files)) => {
                        if !files.contains(&base) {
                            files.push(base);
                        }
                    }
                    None => wrote.push((agent, vec![base])),
                }
            }
            LogFact::Ran(_) => bump(&mut ran, agent, 1),
            LogFact::Tests { passed, failed } => tests = Some((*passed, *failed)),
            LogFact::Permission => bump(&mut permissions, agent, 1),
            LogFact::Question => question = true,
            LogFact::Review => review = true,
            LogFact::Error => errors += 1,
            LogFact::Artifact(name) => {
                if !artifacts.contains(name) {
                    artifacts.push(name.clone());
                }
            }
            LogFact::Checkpoint => checkpoint = true,
            LogFact::Answered => answered += 1,
            LogFact::Instruction => instructions += 1,
            LogFact::StepSucceeded => end = Some(ActivityFact::StepSucceeded),
            LogFact::StepFailed => end = Some(ActivityFact::StepFailed),
            LogFact::Message | LogFact::None => {}
        }
    }
    let mut facts = Vec::new();
    facts.extend(end);
    facts.extend(tests.map(|(passed, failed)| ActivityFact::Tests { passed, failed }));
    if errors > 0 {
        facts.push(ActivityFact::Errors { n: errors });
    }
    if review {
        facts.push(ActivityFact::Review);
    }
    if question {
        facts.push(ActivityFact::Question);
    }
    facts.extend(
        permissions
            .into_iter()
            .map(|(agent, n)| ActivityFact::Permission { agent, n }),
    );
    facts.extend(wrote.into_iter().map(|(agent, files)| ActivityFact::Wrote {
        agent,
        files: files.len(),
    }));
    facts.extend(
        ran.into_iter()
            .map(|(agent, n)| ActivityFact::Ran { agent, n }),
    );
    facts.extend(
        artifacts
            .into_iter()
            .map(|name| ActivityFact::Artifact { name }),
    );
    if answered > 0 {
        facts.push(ActivityFact::Answered { n: answered });
    }
    if instructions > 0 {
        facts.push(ActivityFact::Instructions { n: instructions });
    }
    if checkpoint {
        facts.push(ActivityFact::Checkpoint);
    }
    facts.truncate(ACTIVITY_MAX_FACTS);
    facts
}

#[cfg(test)]
mod tests;
