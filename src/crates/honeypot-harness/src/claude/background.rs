//! The commands Claude leaves running while it does something else, from its `system` lines:
//!
//! ```text
//! {"subtype":"background_tasks_changed","tasks":[{"task_id":ID,"task_type":"local_bash","description":D}]}
//! {"subtype":"task_started","task_id":ID,"is_backgrounded":true,"task_type":"local_bash","description":D}
//! {"subtype":"task_updated","task_id":ID,"patch":{"status":"killed"}}
//! {"subtype":"task_notification","task_id":ID,"status":"completed","summary":S}
//! ```

use std::collections::{BTreeMap, BTreeSet};

use honeypot_core::{BackgroundCommand, BackgroundKind, BackgroundStatus};
use serde_json::Value;

use crate::HarnessEvent;

#[derive(Debug, Default)]
pub(super) struct Background {
    running: BTreeMap<String, BackgroundCommand>,
    /// Told as ended: a late list does not bring them back.
    ended: BTreeSet<String>,
}

impl Background {
    pub(super) fn running(&self) -> Vec<String> {
        self.running.keys().cloned().collect()
    }

    /// Reads a `system` line. Lines about something else yield nothing.
    pub(super) fn system_line(&mut self, v: &Value) -> Vec<HarnessEvent> {
        let id = text(v, "task_id");
        match (text(v, "subtype"), id) {
            (Some("background_tasks_changed"), _) => self.list(v),
            (Some("task_started"), Some(id)) if v["is_backgrounded"] == true => {
                self.ended.remove(id);
                self.start(v).into_iter().collect()
            }
            // The notification follows, unless something else ended the command.
            (Some("task_updated"), Some(id)) => {
                let status = v.pointer("/patch/status").and_then(Value::as_str);
                if let (Some(command), Some(status)) =
                    (self.running.get_mut(id), status.and_then(ended_as))
                {
                    command.status = status;
                }
                Vec::new()
            }
            (Some("task_notification"), Some(id)) => {
                let status = text(v, "status").and_then(ended_as);
                status
                    .and_then(|status| self.end(id, Some(status)))
                    .into_iter()
                    .collect()
            }
            _ => Vec::new(),
        }
    }

    /// The whole list of what runs.
    fn list(&mut self, v: &Value) -> Vec<HarnessEvent> {
        let Some(tasks) = v.get("tasks").and_then(Value::as_array) else {
            return Vec::new();
        };
        let ids: BTreeSet<&str> = tasks.iter().filter_map(|t| text(t, "task_id")).collect();
        let gone: Vec<String> = self
            .running
            .keys()
            .filter(|id| !ids.contains(id.as_str()))
            .cloned()
            .collect();
        let mut out: Vec<HarnessEvent> = gone.iter().filter_map(|id| self.end(id, None)).collect();
        out.extend(tasks.iter().filter_map(|task| self.start(task)));
        out
    }

    fn start(&mut self, task: &Value) -> Option<HarnessEvent> {
        let id = text(task, "task_id")?;
        if self.running.contains_key(id) || self.ended.contains(id) {
            return None;
        }
        let agent = text(task, "task_type").is_some_and(|kind| kind.contains("agent"));
        let command = BackgroundCommand {
            id: id.to_owned(),
            kind: if agent {
                BackgroundKind::Agent
            } else {
                BackgroundKind::Command
            },
            description: text(task, "description").unwrap_or_default().to_owned(),
            status: BackgroundStatus::Running,
        };
        self.running.insert(id.to_owned(), command.clone());
        Some(HarnessEvent::BackgroundCommand(command))
    }

    /// `status`: how it ended, when Claude said it.
    fn end(&mut self, id: &str, status: Option<BackgroundStatus>) -> Option<HarnessEvent> {
        if !self.ended.insert(id.to_owned()) {
            return None;
        }
        // Not in the list: a command of the process before this one, cut with it.
        let mut command = self
            .running
            .remove(id)
            .unwrap_or_else(|| BackgroundCommand {
                id: id.to_owned(),
                kind: BackgroundKind::Command,
                description: String::new(),
                status: BackgroundStatus::Stopped,
            });
        command.status = match (status, command.status) {
            (Some(status), _) => status,
            (None, BackgroundStatus::Running) => BackgroundStatus::Stopped,
            (None, known) => known,
        };
        Some(HarnessEvent::BackgroundCommand(command))
    }
}

fn text<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(Value::as_str)
}

/// `None`: it still runs, as far as this status tells.
fn ended_as(status: &str) -> Option<BackgroundStatus> {
    match status {
        "completed" => Some(BackgroundStatus::Done),
        "failed" => Some(BackgroundStatus::Failed),
        "killed" | "stopped" => Some(BackgroundStatus::Stopped),
        _ => None,
    }
}

/// Whether the line shows that a turn runs: Claude also prints lines while it only waits.
pub(super) fn starts_a_turn(line: &str) -> bool {
    let Ok(v) = serde_json::from_str::<Value>(line.trim()) else {
        return false;
    };
    match text(&v, "type") {
        Some("assistant" | "user" | "stream_event" | "result") => true,
        Some("system") => match text(&v, "subtype") {
            Some("init") => true,
            Some("session_state_changed") => text(&v, "state") == Some("running"),
            _ => false,
        },
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn told(events: &[HarnessEvent]) -> Vec<(&str, BackgroundStatus)> {
        events
            .iter()
            .filter_map(|e| match e {
                HarnessEvent::BackgroundCommand(c) => Some((c.id.as_str(), c.status)),
                _ => None,
            })
            .collect()
    }

    fn list(ids: &[&str]) -> Value {
        let tasks: Vec<Value> = ids
            .iter()
            .map(|id| json!({"task_id": id, "task_type": "local_bash", "description": "Tests"}))
            .collect();
        json!({"subtype": "background_tasks_changed", "tasks": tasks})
    }

    #[test]
    fn a_command_is_told_once_when_it_starts_and_once_when_it_ends() {
        let mut background = Background::default();
        let started = background.system_line(&list(&["a"]));
        assert_eq!(told(&started), [("a", BackgroundStatus::Running)]);
        let again = json!({"subtype": "task_started", "task_id": "a", "is_backgrounded": true});
        assert!(background.system_line(&again).is_empty());
        assert_eq!(background.running(), ["a"]);
        let end = json!({"subtype": "task_notification", "task_id": "a", "status": "failed"});
        let ended = background.system_line(&end);
        assert_eq!(told(&ended), [("a", BackgroundStatus::Failed)]);
        // A list written before the end comes after it.
        assert!(background.system_line(&list(&["a"])).is_empty());
        assert!(background.system_line(&list(&[])).is_empty());
        assert!(background.running().is_empty());
    }

    #[test]
    fn a_command_that_leaves_the_list_without_a_word_ended_as_last_told() {
        let mut background = Background::default();
        background.system_line(&list(&["a", "b"]));
        let update = json!({"subtype": "task_updated", "task_id": "a",
            "patch": {"status": "completed"}});
        assert!(background.system_line(&update).is_empty());
        assert_eq!(
            told(&background.system_line(&list(&[]))),
            [
                ("a", BackgroundStatus::Done),
                ("b", BackgroundStatus::Stopped)
            ]
        );
    }

    #[test]
    fn a_command_in_the_foreground_is_not_one() {
        let mut background = Background::default();
        let line = json!({"subtype": "task_started", "task_id": "a", "is_backgrounded": false});
        assert!(background.system_line(&line).is_empty());
        assert!(background.running().is_empty());
    }

    #[test]
    fn only_some_lines_start_a_turn() {
        let line = |v: Value| starts_a_turn(&v.to_string());
        assert!(line(json!({"type": "system", "subtype": "init"})));
        assert!(line(json!({"type": "assistant"})));
        let state =
            |s: &str| json!({"type": "system", "subtype": "session_state_changed", "state": s});
        assert!(line(state("running")));
        assert!(!line(state("idle")));
        assert!(!line(json!({"type": "system", "subtype": "task_updated"})));
        assert!(!line(json!({"type": "rate_limit_event"})));
        assert!(!starts_a_turn("not json"));
    }
}
