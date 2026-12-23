//! What a tool call gave back, pictures included.
//!
//! An agent says it twice: `rawOutput`, in the words of the tool, and `content`, for a client to
//! show. HoneyPot keeps the first, except when only the second holds a picture. A picture may
//! also be named by its file (`codex-acp`: `savedPath`, or a resource link), or by nothing at all
//! ([`super::ToolTranslator::drawn`]).

use std::path::Path;
use std::time::SystemTime;

use serde_json::{Value, json};

use super::AcpSession;
use crate::{HarnessEvent, pictures};

/// A tool call whose result has not come.
pub(super) struct RunningCall {
    tool: String,
    input: Value,
    since: SystemTime,
}

impl AcpSession {
    /// Remembers a call, for an agent whose results do not name the pictures they made.
    pub(super) fn call_started(&mut self, id: &str, tool: &str, input: &Value) {
        if self.options.tools.is_some() {
            let call = RunningCall {
                tool: tool.to_owned(),
                input: input.clone(),
                since: SystemTime::now(),
            };
            self.running.insert(id.to_owned(), call);
        }
    }

    /// Emits a `ToolResult` when the update carries a terminal status.
    pub(super) fn maybe_tool_result(&mut self, update: &Value) {
        let status = update.get("status").and_then(Value::as_str);
        if !matches!(status, Some("completed" | "failed")) {
            return;
        }
        let id = update
            .get("toolCallId")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let call = self.running.remove(id);
        let is_error = status == Some("failed");
        let mut output = output_of(update);
        if !is_error
            && !pictures::has_picture(&output)
            && let (Some(call), Some(tools)) = (call, &self.options.tools)
            && let Some(file) = tools.drawn(&self.session_id, &call.tool, &call.input, call.since)
            && let Some(picture) = pictures::block_of_file(&file)
        {
            output = with_picture(output, picture);
        }
        self.events.push_back(HarnessEvent::ToolResult {
            id: id.to_owned(),
            output,
            is_error,
        });
    }
}

fn output_of(update: &Value) -> Value {
    let given = |key: &str| update.get(key).filter(|v| !v.is_null());
    let content = given("content").cloned().unwrap_or(Value::Null);
    let Some(raw) = given("rawOutput") else {
        return match named_picture(&Value::Null, &content) {
            Some(picture) if !pictures::has_picture(&content) => with_picture(content, picture),
            _ => content,
        };
    };
    if pictures::has_picture(raw) {
        raw.clone()
    } else if pictures::has_picture(&content) {
        content
    } else if let Some(picture) = named_picture(raw, &content) {
        with_picture(raw.clone(), picture)
    } else {
        raw.clone()
    }
}

/// The picture whose file the result names.
fn named_picture(raw: &Value, content: &Value) -> Option<Value> {
    let saved = ["savedPath", "saved_path"]
        .iter()
        .filter_map(|key| raw.get(key)?.as_str());
    let links = content.as_array().into_iter().flatten().filter_map(|item| {
        let block = item.get("content").unwrap_or(item);
        (block.get("type")? == "resource_link").then(|| block.get("uri")?.as_str())?
    });
    saved
        .chain(links)
        .find_map(|path| pictures::block_of_file(Path::new(path)))
}

fn with_picture(output: Value, picture: Value) -> Value {
    match output {
        Value::Null => json!([picture]),
        Value::Array(mut items) => {
            items.push(picture);
            Value::Array(items)
        }
        other => json!([other, picture]),
    }
}

#[cfg(test)]
mod tests {
    use base64::Engine as _;

    use super::*;

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\nrest";

    #[test]
    fn a_generated_picture_of_codex_is_kept() {
        let data = base64::engine::general_purpose::STANDARD.encode(PNG);
        let update = json!({"rawOutput": {"status": "completed", "result": data}, "content": [
            {"type": "content", "content": {"type": "text", "text": "A red circle"}},
            {"type": "content", "content": {"type": "image", "data": data, "mimeType": "image/png"}}]});
        let mut output = output_of(&update);
        assert_eq!(pictures::take(&mut output)[0].data, PNG);
        assert_eq!(output.as_array().unwrap().len(), 1);
    }

    #[test]
    fn a_picture_named_by_its_file_is_read() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.png");
        std::fs::write(&file, PNG).unwrap();
        let link = json!([{"type": "content",
            "content": {"type": "resource_link", "name": "a.png", "uri": file}}]);
        for update in [
            json!({"rawOutput": {"savedPath": file}}),
            json!({"rawOutput": {"status": "ok"}, "content": link}),
            json!({"content": link}),
        ] {
            let mut output = output_of(&update);
            assert_eq!(pictures::take(&mut output).len(), 1, "{update}");
        }
    }

    #[test]
    fn without_a_picture_the_raw_output_wins() {
        let raw = json!({"stdout": "file.txt"});
        let content = json!([{"type": "content", "content": {"type": "text", "text": "file"}}]);
        assert_eq!(
            output_of(&json!({"rawOutput": raw, "content": content})),
            raw
        );
        assert_eq!(output_of(&json!({"content": content})), content);
        assert_eq!(output_of(&json!({})), Value::Null);
    }
}
