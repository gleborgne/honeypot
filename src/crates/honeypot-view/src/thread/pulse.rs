//! What an agent does right now, in words, under what it announced itself, and for how long it
//! has not said where it is. Only what its events
//! show: when they show nothing, the screen says that.

use honeypot_client::board::{RunAgents, TaskAgent};
use honeypot_core::projection::{Activity, AgentPulse, FileOutcome, OpenAction, WaitReason};
use honeypot_core::{AgentRef, AgentRunStatus};
use honeypot_i18n::{tr, trf, trn};
use jiff::Timestamp;

use super::age;
use super::agents::find_agent;
use super::tool_line::Verb;
use crate::viewmodel;

/// Running actions shown for one agent; the others are counted.
const SHOWN: usize = 5;
/// An agent at work without news of its progress for that long: the screen says so, in seconds.
const QUIET: u64 = 5 * 60;

/// A tool that runs: "Runs cargo test", "3 min".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Doing {
    pub text: String,
    pub time: String,
}

/// The facts under the name of a live agent.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Facts {
    pub doing: Vec<Doing>,
    /// Running actions not in `doing`.
    pub more: usize,
    /// Why nothing runs, or that nothing says why.
    pub still: Option<String>,
    /// "No news of its progress for 25 min (18 actions since)".
    pub quiet: Option<String>,
    /// "3 files changed, 1 failed attempt".
    pub files: Option<String>,
    /// Whether its last check passed, and the sentence that says it.
    pub check: Option<(bool, String)>,
    /// "1 request of another agent waits for it".
    pub requests: Option<String>,
    /// "1 request without an answer in time": it holds another agent back.
    pub overdue: Option<String>,
    /// "Same file as dev-2: src/lib.rs": one may undo the work of the other.
    pub shared: Option<String>,
}

impl Facts {
    /// For a small place: one action, and only a check that failed.
    pub fn shorten(&mut self) {
        self.more += self.doing.len().saturating_sub(1);
        self.doing.truncate(1);
        self.files = None;
        self.check.take_if(|(passed, _)| *passed);
    }
}

pub(super) fn facts(run: &RunAgents, agent: &TaskAgent, now: Timestamp) -> Facts {
    if !agent.status.is_live() {
        return Facts::default();
    }
    let pulse = &agent.pulse;
    let doing: Vec<Doing> = pulse
        .actions
        .iter()
        .take(SHOWN)
        .map(|action| Doing {
            text: action_text(action),
            time: viewmodel::format_span(viewmodel::seconds_since(action.started_at, now)),
        })
        .collect();
    Facts {
        more: pulse.actions.len() - doing.len() + pulse.more_actions as usize,
        still: still(run, agent, now),
        quiet: quiet(agent, now),
        files: files(pulse),
        check: pulse.check.as_ref().map(|check| {
            let key = if check.passed {
                "ui.thread.pulse.check_passed"
            } else {
                "ui.thread.pulse.check_failed"
            };
            let args = [("name", check.name.clone()), ("age", age(check.at, now))];
            (check.passed, trf(key, &args))
        }),
        requests: (agent.requests.waiting > 0)
            .then(|| trn("ui.thread.pulse.requests", agent.requests.waiting)),
        overdue: (agent.requests.overdue > 0)
            .then(|| trn("ui.thread.pulse.overdue", agent.requests.overdue)),
        shared: shared(run, agent),
        doing,
    }
}

/// The latest file another agent changes too, and how many more there are.
fn shared(run: &RunAgents, agent: &TaskAgent) -> Option<String> {
    let file = agent.shared_files.first()?;
    let args = [
        ("agents", titles(run, &file.agents)),
        ("file", short_path(&file.path)),
    ];
    let mut text = trf("ui.thread.pulse.shared", &args);
    let more = agent.shared_files.len() - 1;
    if more > 0 {
        text = format!("{text} {}", trn("ui.thread.pulse.shared_more", more));
    }
    Some(text)
}

fn titles(run: &RunAgents, ids: &[String]) -> String {
    let title = |id: &String| {
        let known = run.agents.iter().find(|a| a.id == *id);
        known.map_or_else(|| id.clone(), TaskAgent::title)
    };
    ids.iter().map(title).collect::<Vec<_>>().join(", ")
}

pub(super) fn action_text(action: &OpenAction) -> String {
    let lower = action.tool.to_ascii_lowercase();
    let target = action.target.as_deref();
    let verb = match action.activity {
        Activity::Checking => {
            let name = target.unwrap_or_default().to_owned();
            return trf("ui.thread.pulse.checking", &[("name", name)]);
        }
        Activity::Editing if lower == "delete" => Verb::Use,
        Activity::Editing => Verb::Write,
        Activity::Exploring => match lower.as_str() {
            "grep" | "glob" => Verb::Search,
            "webfetch" | "websearch" | "web_fetch" | "web_search" => Verb::Web,
            _ => Verb::Read,
        },
        Activity::Unknown
            if matches!(
                lower.as_str(),
                "bash" | "powershell" | "shell" | "exec" | "run_command"
            ) =>
        {
            Verb::Run
        }
        Activity::Unknown | Activity::Coordinating | Activity::Waiting => Verb::Use,
    };
    let tool = action.tool.rsplit("__").next().unwrap_or(&action.tool);
    let what = match (verb, target) {
        (Verb::Use, Some(target)) => format!("{tool} {target}"),
        (Verb::Read | Verb::Write, Some(path)) => short_path(path),
        (_, Some(target)) => target.to_owned(),
        (_, None) => tool.to_owned(),
    };
    format!("{} {what}", verb.text())
}

/// The end of a long path: the start of a worktree says nothing to the human.
fn short_path(path: &str) -> String {
    let path = path.replace('\\', "/");
    let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
    match parts.as_slice() {
        [.., folder, file] if parts.len() > 3 => format!("…/{folder}/{file}"),
        _ => path,
    }
}

/// What an agent without a running action waits for. The state of its row says the rest: a
/// question, a free place, a sign-in.
fn still(run: &RunAgents, agent: &TaskAgent, now: Timestamp) -> Option<String> {
    if let Some(wait) = &agent.wait {
        return match wait.reason {
            WaitReason::Children if !wait.agents.is_empty() => {
                let args = [("agents", titles(run, &wait.agents))];
                Some(trf("ui.thread.pulse.waits_for", &args))
            }
            WaitReason::Quota => Some(tr("ui.thread.pulse.quota")),
            WaitReason::Paused => Some(tr("ui.thread.pulse.paused")),
            _ => None,
        };
    }
    let pulse = &agent.pulse;
    if agent.status != AgentRunStatus::Running || !pulse.actions.is_empty() {
        return None;
    }
    if pulse.partial {
        return Some(tr("ui.thread.pulse.partial"));
    }
    let seen = age(pulse.seen_at?, now);
    Some(match &pulse.last_action {
        Some(last) => {
            let args = [("what", action_text(last)), ("age", seen)];
            trf("ui.thread.pulse.last", &args)
        }
        None => trf("ui.thread.pulse.nothing", &[("age", seen)]),
    })
}

/// It works, but says nothing of its progress. One that waits has nothing to say.
fn quiet(agent: &TaskAgent, now: Timestamp) -> Option<String> {
    let tracking = &agent.pulse.tracking;
    let working = agent.status == AgentRunStatus::Running && agent.wait.is_none();
    if !working || tracking.quiet_actions == 0 {
        return None;
    }
    let seconds = viewmodel::seconds_since(tracking.quiet_since?, now);
    (seconds >= QUIET).then(|| {
        let args = [
            ("span", viewmodel::format_span(seconds)),
            (
                "actions",
                trn("ui.thread.pulse.actions", tracking.quiet_actions),
            ),
        ];
        trf("ui.thread.pulse.quiet", &args)
    })
}

/// How often each agent of a run said where it is: its name, then "2 signs for 42 actions,
/// 1 reminder". Not the ones that did nothing yet.
pub fn tracking(run: &RunAgents) -> Vec<(String, String)> {
    let worked = run.agents.iter().filter(|a| a.pulse.tracking.actions > 0);
    worked
        .map(|agent| {
            let tracking = &agent.pulse.tracking;
            let args = [
                ("signs", trn("ui.thread.tracking.signs", tracking.signs)),
                ("actions", trn("ui.thread.pulse.actions", tracking.actions)),
            ];
            let mut text = trf("ui.thread.tracking.count", &args);
            if tracking.reminders > 0 {
                let reminders = trn("ui.thread.tracking.reminders", tracking.reminders);
                text = format!("{text}, {reminders}");
            }
            if tracking.large_turns > 0 {
                let turns = trf(
                    "ui.thread.tracking.large_turns",
                    &[
                        ("with_step", tracking.large_turns_with_step.to_string()),
                        ("total", tracking.large_turns.to_string()),
                    ],
                );
                text = format!("{text}, {turns}");
            }
            (agent.title(), text)
        })
        .collect()
}

/// Under the point or the item an agent handles: what it does or did last, and its silence.
/// Nothing once it is no longer at work.
pub fn at_work(runs: &[RunAgents], agent: &AgentRef, now: Timestamp) -> Vec<String> {
    let Some(run) = runs.iter().find(|run| run.execution == agent.execution) else {
        return Vec::new();
    };
    let Some(agent) = find_agent(runs, agent) else {
        return Vec::new();
    };
    let facts = facts(run, agent, now);
    let doing = facts.doing.last();
    doing
        .map(|doing| format!("{} · {}", doing.text, doing.time))
        .or(facts.still)
        .into_iter()
        .chain(facts.quiet)
        .collect()
}

/// Only the changes a result confirmed count as done.
fn files(pulse: &AgentPulse) -> Option<String> {
    let count = |outcome| pulse.files.iter().filter(|f| f.outcome == outcome).count();
    let (done, failed) = (count(FileOutcome::Confirmed), count(FileOutcome::Failed));
    let done = (done > 0).then(|| {
        if pulse.more_files {
            trf("ui.thread.pulse.many_files", &[("n", done.to_string())])
        } else {
            trn("ui.thread.pulse.files", done)
        }
    });
    let failed = (failed > 0).then(|| trn("ui.thread.pulse.failed", failed));
    let parts: Vec<String> = done.into_iter().chain(failed).collect();
    (!parts.is_empty()).then(|| parts.join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;
    use honeypot_client::board::BoardClient;
    use honeypot_client::mock::MockClient;
    use honeypot_client::mock::board::BIG_TASK;
    use honeypot_core::TaskId;
    use honeypot_core::projection::{AgentWait, Tracking};

    fn run() -> RunAgents {
        MockClient::new()
            .task_agents(&TaskId::from(BIG_TASK))
            .unwrap()
            .remove(0)
    }

    fn working(pulse: AgentPulse) -> TaskAgent {
        let mut agent = run().agents.into_iter().find(|a| a.id == "lot-5").unwrap();
        agent.pulse = pulse;
        agent
    }

    fn at(minute: i64) -> Timestamp {
        Timestamp::from_second(1_800_000_000 + minute * 60).unwrap()
    }

    fn action(n: i64, tool: &str, activity: Activity, target: &str) -> OpenAction {
        OpenAction {
            call: n.to_string(),
            tool: tool.into(),
            activity,
            target: Some(target.into()),
            agents: Vec::new(),
            purpose: None,
            started_at: at(n),
            seq: n as u64,
        }
    }

    #[test]
    fn running_actions_show_with_their_time_and_the_others_are_counted() {
        let mut actions = vec![
            action(0, "Bash", Activity::Unknown, "cargo test"),
            action(1, "Edit", Activity::Editing, r"C:\work\tree\src\lib.rs"),
            action(2, "mcp__other__frob", Activity::Unknown, "x"),
        ];
        actions.extend((3..8).map(|n| action(n, "Read", Activity::Exploring, "a.rs")));
        let agent = working(AgentPulse {
            actions,
            more_actions: 2,
            ..AgentPulse::default()
        });
        let facts = facts(&run(), &agent, at(10));
        assert_eq!(facts.doing.len(), SHOWN);
        assert_eq!(facts.more, 3 + 2);
        let run_text = format!("{} cargo test", Verb::Run.text());
        assert_eq!(facts.doing[0].text, run_text);
        assert_eq!(facts.doing[0].time, viewmodel::format_span(600));
        assert!(facts.doing[1].text.ends_with("…/src/lib.rs"));
        assert!(
            facts.doing[2].text.ends_with("frob x"),
            "unknown, not hidden"
        );
        assert_eq!(facts.still, None);
        let mut short = facts;
        short.shorten();
        assert_eq!((short.doing.len(), short.more), (1, 5 + SHOWN - 1));
    }

    #[test]
    fn a_command_reads_as_a_command_in_every_shell() {
        for shell in ["Bash", "PowerShell"] {
            let text = action_text(&action(0, shell, Activity::Unknown, "cargo test"));
            assert_eq!(text, format!("{} cargo test", Verb::Run.text()));
        }
        let gone = action_text(&action(0, "Delete", Activity::Editing, "a.rs"));
        assert!(gone.ends_with("Delete a.rs"), "nothing was written: {gone}");
    }

    #[test]
    fn an_agent_that_shows_nothing_is_said_to_show_nothing() {
        let seen = AgentPulse {
            seen_at: Some(at(0)),
            ..AgentPulse::default()
        };
        let mut agent = working(seen);
        let run = run();
        let still = facts(&run, &agent, at(30)).still.unwrap();
        assert!(still.contains(&viewmodel::format_span(30 * 60)), "{still}");
        agent.pulse.partial = true;
        let partial = facts(&run, &agent, at(30)).still;
        assert_eq!(partial, Some(tr("ui.thread.pulse.partial")));
        // Its wait explains the silence.
        agent.wait = Some(AgentWait {
            reason: WaitReason::Children,
            since: None,
            agents: vec!["lot-6".into(), "gone".into()],
        });
        let waits = facts(&run, &agent, at(30)).still.unwrap();
        let lot_6 = run.agents.iter().find(|a| a.id == "lot-6").unwrap();
        assert!(waits.contains(&lot_6.title()) && waits.contains("gone"));
        // Over: nothing to say.
        agent.status = AgentRunStatus::Succeeded;
        assert_eq!(facts(&run, &agent, at(30)), Facts::default());
    }

    #[test]
    fn a_file_two_agents_change_names_the_other_one() {
        use honeypot_core::projection::SharedFile;
        let run = run();
        let lot_6 = run.agents.iter().find(|a| a.id == "lot-6").unwrap();
        let mut agent = working(AgentPulse::default());
        let file = |path: &str| SharedFile {
            path: path.into(),
            agents: vec!["lot-6".into()],
        };
        agent.shared_files = vec![file(r"C:\w\tree\src\lib.rs")];
        let one = facts(&run, &agent, at(1)).shared.unwrap();
        assert!(one.contains(&lot_6.title()) && one.contains("…/src/lib.rs"));
        agent.shared_files.push(file("a.rs"));
        let two = facts(&run, &agent, at(1)).shared.unwrap();
        assert!(two.starts_with(&one) && two.len() > one.len());
        agent.shared_files.clear();
        assert_eq!(facts(&run, &agent, at(1)).shared, None);
    }

    #[test]
    fn an_agent_that_works_without_news_says_for_how_long() {
        let run = run();
        let mut agent = working(AgentPulse {
            tracking: Tracking {
                actions: 18,
                quiet_actions: 18,
                quiet_since: Some(at(0)),
                ..Tracking::default()
            },
            ..AgentPulse::default()
        });
        assert_eq!(facts(&run, &agent, at(4)).quiet, None);
        let quiet = facts(&run, &agent, at(25)).quiet.unwrap();
        assert!(
            quiet.contains(&viewmodel::format_span(25 * 60)) && quiet.contains("18"),
            "{quiet}"
        );
        // It waits for somebody: that is no silence.
        agent.wait = Some(AgentWait {
            reason: WaitReason::Human,
            since: None,
            agents: Vec::new(),
        });
        assert_eq!(facts(&run, &agent, at(25)).quiet, None);
        agent.wait = None;
        // It just said where it is.
        agent.pulse.tracking.quiet_actions = 0;
        assert_eq!(facts(&run, &agent, at(25)).quiet, None);
    }

    #[test]
    fn the_signs_of_each_agent_are_counted() {
        let mut run = run();
        let mut agent = working(AgentPulse {
            tracking: Tracking {
                actions: 42,
                signs: 2,
                ..Tracking::default()
            },
            ..AgentPulse::default()
        });
        // Over or not: this is to compare them.
        agent.status = AgentRunStatus::Succeeded;
        run.agents = vec![agent.clone(), working(AgentPulse::default())];
        let rows = tracking(&run);
        assert_eq!(rows.len(), 1, "the other one did nothing: {rows:?}");
        assert_eq!(rows[0].0, agent.title());
        assert!(rows[0].1.contains('2') && rows[0].1.contains("42"));
        run.agents[0].pulse.tracking.reminders = 3;
        assert!(tracking(&run)[0].1.contains('3'));
        run.agents[0].pulse.tracking.large_turns = 4;
        run.agents[0].pulse.tracking.large_turns_with_step = 1;
        assert!(tracking(&run)[0].1.contains("1/4"));
    }

    #[test]
    fn the_point_an_agent_handles_shows_its_last_action_and_its_silence() {
        let mut run = run();
        let mut agent = working(AgentPulse {
            seen_at: Some(at(20)),
            last_action: Some(action(19, "Bash", Activity::Unknown, "cargo test")),
            tracking: Tracking {
                quiet_actions: 3,
                quiet_since: Some(at(0)),
                ..Tracking::default()
            },
            ..AgentPulse::default()
        });
        let who = AgentRef {
            execution: run.execution.clone(),
            agent: agent.id.clone(),
        };
        run.agents = vec![agent.clone()];
        let lines = at_work(std::slice::from_ref(&run), &who, at(22));
        assert_eq!(lines.len(), 2, "{lines:?}");
        assert!(lines[0].contains("cargo test"), "{lines:?}");
        assert!(
            lines[1].contains(&viewmodel::format_span(22 * 60)),
            "{lines:?}"
        );
        agent.status = AgentRunStatus::Succeeded;
        run.agents = vec![agent];
        assert!(at_work(&[run], &who, at(22)).is_empty(), "it is over");
    }
}
