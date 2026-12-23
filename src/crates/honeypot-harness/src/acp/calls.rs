//! The tool calls of a turn, put together from what the agent says of them.
//!
//! An agent may announce a call before it knows its input (`pending`), give the input in a later
//! update, and ask the permission with yet another description. HoneyPot writes a call once, so
//! it is told when its input is known: at the latest when it runs, ends, or the turn ends.

use std::time::SystemTime;

use serde_json::Value;

use super::AcpSession;
use crate::HarnessEvent;

/// A tool call whose result has not come.
pub(super) struct Call {
    pub id: String,
    /// The first message about it, completed by the next ones.
    wire: Value,
    /// Its name and input, as told to HoneyPot.
    pub told: Option<(String, Value)>,
    pub since: SystemTime,
}

impl AcpSession {
    /// `tool_call`, or a `tool_call_update` of a call that is known.
    pub(super) fn call_seen(&mut self, update: &Value) {
        let id = update["toolCallId"].as_str().unwrap_or_default();
        let at = match self.calls.iter().position(|c| c.id == id) {
            Some(at) => {
                complete(&mut self.calls[at].wire, update);
                at
            }
            None if update["sessionUpdate"] == "tool_call" => self.add(id, update),
            None => return,
        };
        let wire = &self.calls[at].wire;
        // The protocol's default status is `pending`.
        let started = wire["status"].as_str().is_some_and(|s| s != "pending");
        if started || (!self.options.late_input && has_input(wire)) {
            self.tell(at);
        }
    }

    fn add(&mut self, id: &str, wire: &Value) -> usize {
        self.calls.push(Call {
            id: id.to_owned(),
            wire: wire.clone(),
            told: None,
            since: SystemTime::now(),
        });
        self.calls.len() - 1
    }

    fn tell(&mut self, at: usize) {
        if self.calls[at].told.is_some() {
            return;
        }
        let (name, input) = self.name_and_input(&self.calls[at].wire);
        self.flush_message();
        self.events.push_back(HarnessEvent::ToolCall {
            id: self.calls[at].id.clone(),
            name: name.clone(),
            input: input.clone(),
        });
        self.calls[at].told = Some((name, input));
    }

    /// What a permission request is about: its own words, completed by what is known of the
    /// call. The call is told before the request, unless its input is still to come.
    pub(super) fn asked_about(&mut self, tool_call: &Value) -> (String, Value) {
        let id = tool_call["toolCallId"].as_str().unwrap_or_default();
        let at = match self.calls.iter().position(|c| c.id == id) {
            Some(at) => at,
            None if id.is_empty() => return self.name_and_input(tool_call),
            // Some agents ask first, and announce the call once it is allowed.
            None => self.add(id, tool_call),
        };
        let mut wire = self.calls[at].wire.clone();
        complete(&mut wire, tool_call);
        if has_input(&wire) {
            self.tell(at);
        }
        self.name_and_input(&wire)
    }

    /// The turn ended: the calls that got no result are told, and forgotten.
    pub(super) fn end_calls(&mut self) {
        for at in 0..self.calls.len() {
            self.tell(at);
        }
        self.calls.clear();
    }

    fn name_and_input(&self, wire: &Value) -> (String, Value) {
        if let Some(tools) = &self.options.tools {
            return tools.translate(wire);
        }
        let name = ["title", "name", "kind", "toolCallId"]
            .iter()
            .find_map(|key| wire[key].as_str())
            .unwrap_or("tool");
        (name.to_owned(), wire["rawInput"].clone())
    }
}

fn is_blank(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::Object(fields) => fields.is_empty(),
        Value::Array(items) => items.is_empty(),
        _ => false,
    }
}

fn has_input(wire: &Value) -> bool {
    ["rawInput", "args"].iter().any(|key| !is_blank(&wire[key]))
}

/// Adds what `newer` says to `known`. The first title stays: it is the name of the tool, or the
/// closest to it, when the next ones are sentences. The fields of an input are added one by one,
/// as a permission request may carry a part of them only.
fn complete(known: &mut Value, newer: &Value) {
    let (Some(known), Some(newer)) = (known.as_object_mut(), newer.as_object()) else {
        return;
    };
    for (key, value) in newer {
        let old = known.get_mut(key);
        match (key.as_str(), old, value) {
            // Read from the update itself, once: a result may be large.
            ("rawOutput", ..) => {}
            (_, _, value) if is_blank(value) => {}
            ("title", Some(Value::String(old)), _) if !old.trim().is_empty() => {}
            ("rawInput" | "args", Some(Value::Object(old)), Value::Object(new)) => {
                old.extend(new.clone());
            }
            _ => {
                known.insert(key.clone(), value.clone());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_call_is_completed_and_keeps_its_first_title() {
        let mut known = json!({"title": "edit", "status": "pending", "rawInput": {}});
        complete(
            &mut known,
            &json!({"title": "src/a.rs", "status": "in_progress", "rawInput": {"filePath": "a"},
                "kind": null}),
        );
        complete(
            &mut known,
            &json!({"rawInput": {"diff": "-x"}, "rawOutput": {"output": "ok"}}),
        );
        assert_eq!(
            known,
            json!({"title": "edit", "status": "in_progress",
                "rawInput": {"filePath": "a", "diff": "-x"}})
        );
    }
}
