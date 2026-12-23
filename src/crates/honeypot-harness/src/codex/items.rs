//! What Codex does (the *items* of a turn), in the vocabulary HoneyPot shows and checks:
//! `PowerShell` or `Bash` with `command`, `Write` and `Edit` with `file_path`,
//! `mcp__server__tool`, `WebSearch`…

use std::path::Path;

use serde_json::{Value, json};

use super::command_line;
use crate::pictures;

/// A tool call. One item may be several: a patch on three files is three calls.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Call {
    pub id: String,
    pub tool: String,
    pub input: Value,
}

/// What a finished item gave back.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Outcome {
    pub output: Value,
    pub is_error: bool,
}

/// The calls of an item; none when it is not a tool call.
pub(super) fn calls(item: &Value) -> Vec<Call> {
    let id = item["id"].as_str().unwrap_or_default();
    let one = |tool: &str, input: Value| {
        vec![Call {
            id: id.to_owned(),
            tool: tool.to_owned(),
            input,
        }]
    };
    match item["type"].as_str().unwrap_or_default() {
        "commandExecution" => {
            let (tool, input) = command(item);
            one(tool, input)
        }
        "fileChange" => {
            let changes = item["changes"].as_array().map_or(&[][..], Vec::as_slice);
            let several = changes.len() > 1;
            changes
                .iter()
                .enumerate()
                .map(|(i, change)| {
                    let (tool, input) = file_change(change);
                    Call {
                        id: if several {
                            format!("{id}#{i}")
                        } else {
                            id.to_owned()
                        },
                        tool: tool.to_owned(),
                        input,
                    }
                })
                .collect()
        }
        "mcpToolCall" => one(&mcp_tool(&item["server"], &item["tool"]), {
            item["arguments"].clone()
        }),
        "dynamicToolCall" => one(text(&item["tool"]), item["arguments"].clone()),
        "collabAgentToolCall" => one(
            text(&item["tool"]),
            kept(json!({"prompt": item["prompt"], "model": item["model"]})),
        ),
        "webSearch" => {
            let action = &item["action"];
            match action["url"].as_str() {
                Some(url) => one(
                    "WebFetch",
                    kept(json!({"url": url, "pattern": action["pattern"]})),
                ),
                None => one("WebSearch", json!({"query": item["query"]})),
            }
        }
        "imageView" => one("Read", json!({"file_path": item["path"]})),
        "imageGeneration" => one("Image generation", json!({})),
        _ => Vec::new(),
    }
}

/// Whether the start of an item says nothing worth showing: what is searched on the web is only
/// known at the end.
pub(super) fn known_at_the_end(item: &Value) -> bool {
    item["type"] == "webSearch"
}

/// The result of a finished item, the same for each of its calls.
pub(super) fn outcome(item: &Value) -> Outcome {
    let status = item["status"].as_str().unwrap_or_default();
    let mut is_error = matches!(status, "failed" | "declined");
    let output = match item["type"].as_str().unwrap_or_default() {
        "commandExecution" => {
            let printed = item["aggregatedOutput"].as_str().unwrap_or_default();
            match item["exitCode"].as_i64() {
                Some(code) if code != 0 => json!(format!("Exit code {code}\n{printed}")),
                _ if status == "declined" => json!(status),
                _ => json!(printed),
            }
        }
        "mcpToolCall" => match item["error"]["message"].as_str() {
            Some(message) => json!(message),
            None => match &item["result"]["content"] {
                Value::Null => json!(status),
                content => content.clone(),
            },
        },
        "dynamicToolCall" => {
            is_error |= item["success"] == false;
            json!(contents(&item["contentItems"]))
        }
        "collabAgentToolCall" => item["agentsStates"].clone(),
        "webSearch" if !item["results"].is_null() => item["results"].clone(),
        "imageGeneration" => {
            is_error |= !item["failure"].is_null();
            drawing(item)
        }
        // Never null, which reads as "no result yet".
        _ => json!(status),
    };
    Outcome { output, is_error }
}

/// The tool and the input of a command, from its item or its approval request.
pub(super) fn command(source: &Value) -> (&'static str, Value) {
    let (tool, command) = command_line::unwrap(text(&source["command"]));
    let input = json!({"command": command, "description": source["reason"]});
    (tool, kept(input))
}

/// The tool and the input of one entry of `changes`.
pub(super) fn file_change(change: &Value) -> (&'static str, Value) {
    let path = &change["path"];
    let diff = text(&change["diff"]);
    match text(&change["kind"]["type"]) {
        "add" => ("Write", json!({"file_path": path, "content": diff})),
        "delete" => ("Delete", json!({"file_path": path})),
        _ => (
            "Edit",
            kept(json!({
                "file_path": path,
                "edits": edits(diff),
                "moved_to": change["kind"]["move_path"],
            })),
        ),
    }
}

pub(super) fn mcp_tool(server: &Value, tool: &Value) -> String {
    format!("mcp__{}__{}", text(server), text(tool))
}

/// Each hunk of a unified diff, as the text it replaces and the new one.
fn edits(diff: &str) -> Vec<Value> {
    let mut hunks: Vec<(String, String)> = Vec::new();
    for line in diff.split_inclusive('\n') {
        if line.starts_with("@@") {
            hunks.push(Default::default());
            continue;
        }
        // Before the first hunk: the names of the files.
        let Some((old, new)) = hunks.last_mut() else {
            continue;
        };
        let (mark, rest) = line.split_at_checked(1).unwrap_or(("", line));
        match mark {
            "-" => old.push_str(rest),
            "+" => new.push_str(rest),
            " " => {
                old.push_str(rest);
                new.push_str(rest);
            }
            // `\ No newline at end of file`.
            _ => {}
        }
    }
    hunks
        .into_iter()
        .map(|(old, new)| json!({"old_string": old, "new_string": new}))
        .collect()
}

/// The result of a drawing: its prompt and its picture, or why there is none.
fn drawing(item: &Value) -> Value {
    let mut output = Vec::new();
    if let Some(prompt) = item["revisedPrompt"].as_str() {
        output.push(json!({"type": "text", "text": prompt}));
    }
    let bytes = item["result"].as_str().filter(|data| !data.is_empty());
    let picture = match bytes {
        Some(data) => Some(json!({"type": "image", "data": data})),
        None => item["savedPath"]
            .as_str()
            .and_then(|path| pictures::block_of_file(Path::new(path))),
    };
    output.extend(picture);
    if !item["failure"].is_null() {
        output.push(json!({"type": "text", "text": item["failure"].to_string()}));
    }
    json!(output)
}

/// The content of a dynamic tool as MCP writes it.
fn contents(items: &Value) -> Vec<Value> {
    let items = items.as_array().into_iter().flatten();
    items
        .map(|item| {
            let data = item["imageUrl"].as_str().and_then(|url| {
                let (kind, data) = url.strip_prefix("data:")?.split_once(',')?;
                kind.ends_with(";base64").then_some(data)
            });
            match data {
                Some(data) => json!({"type": "image", "data": data}),
                None => match item["text"].as_str() {
                    Some(text) => json!({"type": "text", "text": text}),
                    None => item.clone(),
                },
            }
        })
        .collect()
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}

/// The object without its null fields.
fn kept(mut object: Value) -> Value {
    if let Some(fields) = object.as_object_mut() {
        fields.retain(|_, value| !value.is_null());
    }
    object
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::Engine as _;

    fn call(item: Value) -> (String, Value) {
        let mut found = calls(&item);
        assert_eq!(found.len(), 1, "{item}");
        let call = found.remove(0);
        (call.tool, call.input)
    }

    #[test]
    fn a_patch_is_one_call_per_file() {
        let item = json!({"type": "fileChange", "id": "p", "status": "completed", "changes": [
            {"path": "a", "kind": {"type": "add"}, "diff": "hello\n"},
            {"path": "b", "kind": {"type": "delete"}, "diff": "x\n"},
            {"path": "c", "kind": {"type": "update", "move_path": null},
             "diff": "@@ -1,2 +1,2 @@\n one\n-two\n+2\n@@ -9 +9 @@\n--- x\n+++ y\n\\ No newline at end of file\n"},
            {"path": "d", "kind": {"type": "update", "move_path": "e"}, "diff": ""}
        ]});
        let found = calls(&item);
        let ids: Vec<&str> = found.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, ["p#0", "p#1", "p#2", "p#3"]);
        let shown: Vec<(&str, &Value)> =
            found.iter().map(|c| (c.tool.as_str(), &c.input)).collect();
        assert_eq!(
            shown,
            [
                ("Write", &json!({"file_path": "a", "content": "hello\n"})),
                ("Delete", &json!({"file_path": "b"})),
                (
                    "Edit",
                    &json!({"file_path": "c", "edits": [
                        {"old_string": "one\ntwo\n", "new_string": "one\n2\n"},
                        // A removed line may itself start with dashes.
                        {"old_string": "-- x\n", "new_string": "++ y\n"}
                    ]})
                ),
                (
                    "Edit",
                    &json!({"file_path": "d", "edits": [], "moved_to": "e"})
                ),
            ]
        );
        assert_eq!(outcome(&item).output, "completed");
    }

    #[test]
    fn the_other_tools_get_known_names() {
        let named = |tool: &str, input: Value| (tool.to_owned(), input);
        assert_eq!(
            call(json!({"type": "mcpToolCall", "server": "s", "tool": "t", "arguments": {"a": 1}})),
            named("mcp__s__t", json!({"a": 1}))
        );
        assert_eq!(
            call(json!({"type": "webSearch", "query": "rust", "action": {"type": "search"}})),
            named("WebSearch", json!({"query": "rust"}))
        );
        assert_eq!(
            call(
                json!({"type": "webSearch", "query": "", "action": {"type": "openPage", "url": "http://a"}})
            ),
            named("WebFetch", json!({"url": "http://a"}))
        );
        assert_eq!(
            call(json!({"type": "imageView", "path": "a.png"})),
            named("Read", json!({"file_path": "a.png"}))
        );
        assert!(calls(&json!({"type": "reasoning"})).is_empty());
    }

    #[test]
    fn a_command_says_how_it_ended() {
        let ended = |status: &str, code: Option<i64>| {
            outcome(&json!({"type": "commandExecution", "status": status,
                "exitCode": code, "aggregatedOutput": "out"}))
        };
        let result = |output: &str, is_error| Outcome {
            output: json!(output),
            is_error,
        };
        assert_eq!(ended("completed", Some(0)), result("out", false));
        assert_eq!(ended("failed", Some(2)), result("Exit code 2\nout", true));
        assert_eq!(ended("declined", None), result("declined", true));
    }

    #[test]
    fn a_drawing_carries_its_picture() {
        let png = base64::engine::general_purpose::STANDARD.encode(b"\x89PNG\r\n\x1a\nrest");
        let mut done = outcome(&json!({"type": "imageGeneration", "status": "completed",
            "revisedPrompt": "a cat", "failure": null, "result": png}));
        assert!(!done.is_error);
        assert_eq!(pictures::take(&mut done.output).len(), 1);
        assert_eq!(done.output, json!([{"type": "text", "text": "a cat"}]));
        let failed = outcome(&json!({"type": "imageGeneration", "failure": {"code": "x"}}));
        assert!(failed.is_error);
    }
}
