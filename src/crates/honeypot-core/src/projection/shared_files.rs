//! Two agents at work that change the same file. An advice, never a lock: what a command or an
//! unknown tool writes is not seen.

use serde::{Deserialize, Serialize};

use super::execution::AgentTrack;
use super::{ExecutionState, FileOutcome, WaitReason};

/// A file of an agent that others change too.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SharedFile {
    pub path: String,
    /// Running ids of the other agents.
    pub agents: Vec<String>,
}

/// A file as the disk knows it. The full path of a file holds its worktree; a relative one is
/// only comparable in the same worktree and repository.
#[derive(PartialEq, Debug)]
struct Place<'a> {
    path: String,
    folder: Option<(Option<&'a str>, Option<&'a str>)>,
}

impl ExecutionState {
    /// The files `agent` changed which another agent at work changed too, its latest first.
    /// An agent that waits for its own agents or is over does not count: it is not writing.
    pub fn shared_files(&self, agent: &str) -> Vec<SharedFile> {
        let Some(track) = self.agents.get(agent).filter(|_| self.writes(agent)) else {
            return Vec::new();
        };
        let others: Vec<(&String, Vec<Place>)> = self
            .agents
            .iter()
            .filter(|(id, _)| *id != agent && self.writes(id))
            .map(|(id, other)| (id, written(other).map(|(_, place)| place).collect()))
            .collect();
        let shared = written(track).filter_map(|(path, place)| {
            let agents: Vec<String> = others
                .iter()
                .filter(|(_, places)| places.contains(&place))
                .map(|(id, _)| (*id).clone())
                .collect();
            (!agents.is_empty()).then(|| SharedFile {
                path: path.to_owned(),
                agents,
            })
        });
        shared.collect()
    }

    fn writes(&self, agent: &str) -> bool {
        let live = self.agents.get(agent).is_some_and(|t| t.status.is_live());
        let wait = self.agent_wait(agent).map(|w| w.reason);
        live && wait != Some(WaitReason::Children)
    }
}

fn written(track: &AgentTrack) -> impl Iterator<Item = (&str, Place<'_>)> {
    let files = track.pulse.files.iter().rev();
    files
        .filter(|f| f.outcome != FileOutcome::Failed)
        .map(|f| (&*f.path, place(track, &f.path)))
}

/// The place of a file an agent names, in one word.
pub(super) fn file_key(track: &AgentTrack, path: &str) -> String {
    let place = place(track, path);
    match place.folder {
        None => place.path,
        Some((worktree, repo)) => format!(
            "{}|{}|{}",
            worktree.unwrap_or_default(),
            repo.unwrap_or_default(),
            place.path
        ),
    }
}

fn place<'a>(track: &'a AgentTrack, path: &str) -> Place<'a> {
    let path = path.replace('\\', "/");
    let drive = path.as_bytes().get(1) == Some(&b':');
    if drive {
        // The disks of Windows do not tell `A.rs` from `a.rs`.
        return Place {
            path: path.to_lowercase(),
            folder: None,
        };
    }
    Place {
        folder: (!path.starts_with('/'))
            .then_some((track.worktree.as_deref(), track.repo.as_deref())),
        path: path.strip_prefix("./").unwrap_or(&path).to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::event::ExecutionEvent;
    use crate::projection::Projection;
    use crate::projection::test_util::envelopes;
    use crate::{AgentRole, AgentRunStatus};

    fn agent(id: &str, worktree: Option<&str>) -> Vec<ExecutionEvent> {
        let registered = ExecutionEvent::AgentRegistered {
            step: "build".into(),
            agent: id.into(),
            name: "dev".into(),
            role: AgentRole::SubAgent,
            repo: None,
            parent: None,
            label: None,
            worktree: worktree.map(str::to_owned),
            key: None,
            prompt: None,
            optional: false,
            early_result: false,
            worker: false,
            runs_on: Default::default(),
        };
        vec![registered, status(id, AgentRunStatus::Running)]
    }

    fn status(agent: &str, status: AgentRunStatus) -> ExecutionEvent {
        ExecutionEvent::AgentStatusChanged {
            step: "build".into(),
            agent: agent.into(),
            status,
        }
    }

    fn edit(agent: &str, path: &str) -> ExecutionEvent {
        ExecutionEvent::ToolCall {
            step: "build".into(),
            agent: agent.into(),
            tool: "Edit".into(),
            input: json!({ "file_path": path }),
            call_id: Some(format!("{agent}-{path}")),
        }
    }

    /// `(path, other agents)` for `a`.
    fn shared(events: Vec<ExecutionEvent>) -> Vec<(String, String)> {
        let state = ExecutionState::replay(&envelopes(events));
        let files = state.shared_files("a").into_iter();
        files.map(|f| (f.path, f.agents.join(","))).collect()
    }

    #[test]
    fn two_agents_at_work_on_one_file_are_told() {
        let mut events = [agent("a", None), agent("b", None), agent("c", None)].concat();
        events.extend([
            edit("a", r"C:\w\src\Lib.rs"),
            edit("b", "C:/w/src/lib.rs"),
            edit("a", "./src/a.rs"),
            edit("b", "src/a.rs"),
            edit("c", "src/a.rs"),
            edit("a", "/w/x.rs"),
            edit("b", "x.rs"),
        ]);
        let expected = [
            ("./src/a.rs".to_owned(), "b,c".to_owned()),
            (r"C:\w\src\Lib.rs".to_owned(), "b".to_owned()),
        ];
        assert_eq!(shared(events.clone()), expected);
        // Who sleeps or is over writes nothing.
        events.push(status("b", AgentRunStatus::Asleep));
        events.push(status("c", AgentRunStatus::Succeeded));
        assert_eq!(shared(events), []);
    }

    #[test]
    fn a_parent_that_waits_for_its_child_is_no_conflict() {
        let mut events = [agent("a", None), agent("b", None)].concat();
        events.extend([edit("a", "src/a.rs"), edit("b", "src/a.rs")]);
        assert_eq!(shared(events.clone()).len(), 1);
        events.push(ExecutionEvent::ToolCall {
            step: "build".into(),
            agent: "a".into(),
            tool: "mcp__honeypot__wait_agent".into(),
            input: json!({ "agent": "b" }),
            call_id: Some("w1".into()),
        });
        assert_eq!(shared(events), []);
    }

    #[test]
    fn a_worktree_of_its_own_and_a_failed_write_are_no_conflict() {
        let mut events = [
            agent("a", None),
            agent("b", Some("lot-2")),
            agent("c", None),
        ]
        .concat();
        events.extend([
            edit("a", "src/a.rs"),
            edit("b", "src/a.rs"),
            edit("c", "src/a.rs"),
            ExecutionEvent::ToolResult {
                step: "build".into(),
                agent: "c".into(),
                call_id: "c-src/a.rs".into(),
                output: json!("no such text"),
                is_error: true,
                attachments: Vec::new(),
            },
        ]);
        assert_eq!(shared(events), []);
    }
}
