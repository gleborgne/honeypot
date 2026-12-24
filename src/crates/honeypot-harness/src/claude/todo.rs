//! The to-do tools of Claude Code, turned into the whole list ([`PlanStep`]).
//!
//! `TodoWrite` `{todos: [{content, status, activeForm}]}` rewrites the list. Newer versions
//! use `TaskCreate` `{subject, ...}`, whose id only comes in the tool result ("Task #1
//! created successfully: ..."), and `TaskUpdate` `{taskId, status?, subject?}`. A change is
//! applied when its call succeeds.
//!
//! The list lives as long as the parser: after a resume, updates of tasks created before it
//! are unknown, hence ignored.

use std::collections::HashMap;

use honeypot_core::ToolSelection;
use serde_json::Value;

use crate::{PlanStatus, PlanStep};

/// The tools of the list: the old one, and the two that replace it.
const LIST_TOOLS: [&str; 3] = ["TodoWrite", "TaskCreate", "TaskUpdate"];

/// Whether an agent with these tools surely has a to-do list, whatever the version.
pub(super) fn is_available(tools: &ToolSelection) -> bool {
    let kept = |tool: &&str| {
        let named = |list: &[String]| list.iter().any(|t| t == tool);
        tools.allow.as_deref().is_none_or(named) && !named(tools.denied())
    };
    let wildcard = tools.denied().iter().any(|t| t.contains('*'));
    !wildcard && LIST_TOOLS.iter().all(kept)
}

#[derive(Debug, Default)]
pub(super) struct TodoList {
    /// Task id (empty for `TodoWrite` entries) and step, in creation order.
    steps: Vec<(String, PlanStep)>,
    /// To-do calls waiting for their result, by tool use id.
    pending: HashMap<String, Call>,
}

#[derive(Debug)]
enum Call {
    Write(Vec<PlanStep>),
    Create(String),
    Update(Value),
}

impl TodoList {
    /// Remembers a to-do tool call; other tools and unusable inputs are ignored.
    pub(super) fn tool_call(&mut self, id: &str, name: &str, input: Option<&Value>) {
        let Some(input) = input else { return };
        let call = match name {
            "TodoWrite" => input.get("todos").and_then(Value::as_array).map(|todos| {
                Call::Write(
                    todos
                        .iter()
                        .filter_map(|todo| {
                            Some(PlanStep {
                                title: text(todo, "content")?,
                                status: status(todo).unwrap_or_default(),
                            })
                        })
                        .collect(),
                )
            }),
            "TaskCreate" => text(input, "subject").map(Call::Create),
            "TaskUpdate" => Some(Call::Update(input.clone())),
            _ => None,
        };
        if let Some(call) = call {
            self.pending.insert(id.to_owned(), call);
        }
    }

    /// Applies the call this result answers. Returns the whole list when it changed.
    pub(super) fn tool_result(
        &mut self,
        id: &str,
        output: &Value,
        is_error: bool,
    ) -> Option<Vec<PlanStep>> {
        let call = self.pending.remove(id)?;
        if is_error {
            return None;
        }
        match call {
            Call::Write(steps) => {
                self.steps = steps.into_iter().map(|s| (String::new(), s)).collect();
            }
            Call::Create(title) => {
                let task = created_id(output)?;
                self.steps.retain(|(known, _)| *known != task);
                let status = PlanStatus::Pending;
                self.steps.push((task, PlanStep { title, status }));
            }
            Call::Update(input) => self.update(&input)?,
        }
        Some(self.steps.iter().map(|(_, step)| step.clone()).collect())
    }

    /// `None` when nothing changed (unknown id, no field of the list touched).
    fn update(&mut self, input: &Value) -> Option<()> {
        let task = match input.get("taskId")? {
            Value::String(s) => s.trim_start_matches('#').to_owned(),
            Value::Number(n) => n.to_string(),
            _ => return None,
        };
        if task.is_empty() {
            return None;
        }
        let index = self.steps.iter().position(|(known, _)| *known == task)?;
        if input.get("status").and_then(Value::as_str) == Some("deleted") {
            self.steps.remove(index);
            return Some(());
        }
        let step = &mut self.steps.get_mut(index)?.1;
        let before = step.clone();
        if let Some(title) = text(input, "subject") {
            step.title = title;
        }
        if let Some(status) = status(input) {
            step.status = status;
        }
        (*step != before).then_some(())
    }
}

/// A non-empty string field.
fn text(v: &Value, key: &str) -> Option<String> {
    let s = v.get(key)?.as_str()?;
    (!s.trim().is_empty()).then(|| s.to_owned())
}

fn status(v: &Value) -> Option<PlanStatus> {
    v.get("status")
        .and_then(Value::as_str)
        .map(PlanStatus::from_wire)
}

/// The id in a `TaskCreate` result: a string or text blocks holding "Task #<id> ...".
fn created_id(output: &Value) -> Option<String> {
    let text = match output {
        Value::String(s) => s.as_str(),
        Value::Array(blocks) => blocks.iter().find_map(|b| b.get("text")?.as_str())?,
        _ => return None,
    };
    let (_, tail) = text.split_once("Task #")?;
    let id: String = tail
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .collect();
    (!id.is_empty()).then_some(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_is_there_unless_the_tools_say_otherwise() {
        let tools = |allow: Option<&[&str]>, deny: &[&str]| {
            let owned = |list: &[&str]| list.iter().map(|t| (*t).to_owned()).collect();
            is_available(&ToolSelection {
                allow: allow.map(owned),
                deny: Some(owned(deny)),
            })
        };
        assert!(tools(None, &[]));
        assert!(tools(None, &["Bash"]));
        assert!(tools(Some(&LIST_TOOLS), &[]));
        // One is missing: the version that uses it has no list.
        assert!(!tools(Some(&["Read", "TodoWrite"]), &[]));
        assert!(!tools(None, &["TaskCreate"]));
        assert!(!tools(None, &["Task*"]));
    }
}
