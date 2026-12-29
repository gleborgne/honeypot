//! The to-do tools of Claude Code, turned into the whole list ([`PlanStep`]).
//!
//! `TodoWrite` `{todos: [{content, status, activeForm}]}` rewrites the list. Newer versions
//! use `TaskCreate` `{subject, ...}`, whose id only comes in the tool result ("Task #1
//! created successfully: ..."), and `TaskUpdate` `{taskId, status?, subject?}`. A change is
//! applied when its call succeeds.
//!
//! No version surely gives them: recent ones often have none, so an agent is also told to use
//! `report_progress`.
//!
//! The list lives as long as the parser: after a resume, updates of tasks created before it
//! are unknown, hence ignored.

use std::collections::HashMap;

use serde_json::Value;

use crate::{PlanStatus, PlanStep};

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
                                result: None,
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
                self.steps.push((
                    task,
                    PlanStep {
                        title,
                        status,
                        result: None,
                    },
                ));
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
