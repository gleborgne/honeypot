//! Small facts read from what the service sends: the files a conversation touched, the counts
//! of a test run, what still runs. Used to build the DTOs, and again by the views.

use honeypot_core::projection::{TranscriptEntry, TranscriptItem};
use honeypot_core::{ExecutionStatus, ProjectId};

use crate::{FileChange, TaskCard};

/// Executions of `project` that the service still holds live: it refuses to remove the project
/// while one exists (`project_busy`). Everything but a finished or interrupted execution counts.
pub fn running_executions(tasks: &[TaskCard], project: &ProjectId) -> usize {
    tasks
        .iter()
        .filter(|t| &t.project == project)
        .filter(|t| {
            matches!(
                t.status,
                Some(
                    ExecutionStatus::Queued
                        | ExecutionStatus::Running
                        | ExecutionStatus::WaitingAnswer
                        | ExecutionStatus::WaitingReview
                        | ExecutionStatus::PausedQuota
                        | ExecutionStatus::Paused
                )
            )
        })
        .count()
}

/// What an agent did, in one line of its chat bubble.
#[derive(Debug, Clone, PartialEq)]
pub enum ToolUse {
    Read(String),
    Write(String),
    Command(String),
    Web(String),
    /// Any other tool (MCP...): its name and a short input.
    Other {
        tool: String,
        detail: String,
    },
}

/// The tool line of a call: the kind of action and its main argument.
pub fn tool_use(tool: &str, input: &serde_json::Value) -> ToolUse {
    let detail = crate::api::input_summary(Some(input));
    let lower = tool.to_ascii_lowercase();
    match lower.as_str() {
        "read" | "glob" | "grep" | "ls" | "read_file" | "read_artifact" | "notebookread" => {
            ToolUse::Read(detail)
        }
        "write" | "edit" | "multiedit" | "notebookedit" | "write_file" | "write_artifact" => {
            ToolUse::Write(detail)
        }
        "bash" | "powershell" | "shell" | "exec" | "run_check" | "run_command" => {
            ToolUse::Command(detail)
        }
        "webfetch" | "websearch" | "web_fetch" | "web_search" => ToolUse::Web(detail),
        _ => ToolUse::Other {
            tool: tool.to_owned(),
            detail,
        },
    }
}

/// Tool names that write a file.
pub fn is_write_tool(lower: &str) -> bool {
    matches!(
        lower,
        "write" | "edit" | "multiedit" | "notebookedit" | "write_file"
    )
}

/// The path a tool call acts on (`file_path` or `path`).
pub fn tool_path(input: &serde_json::Value) -> Option<&str> {
    ["file_path", "path", "notebook_path"]
        .iter()
        .find_map(|key| input.get(*key).and_then(serde_json::Value::as_str))
        .filter(|p| !p.is_empty())
}

/// `/` separators, no Windows verbatim prefix, no doubled separators, no trailing one.
pub fn slashed(path: &str) -> String {
    let path = path.trim().replace('\\', "/");
    let path = path.strip_prefix("//?/").unwrap_or(&path);
    let mut out = String::with_capacity(path.len());
    for ch in path.chars() {
        if ch == '/' && out.ends_with('/') {
            continue;
        }
        out.push(ch);
    }
    while out.len() > 1 && out.ends_with('/') {
        out.pop();
    }
    out
}

/// A file path relative to the chat's home folder when it lies inside it.
pub fn relative_to(path: &str, home: &str) -> String {
    let (path, home) = (slashed(path), slashed(home));
    if !home.is_empty() {
        let (p, h) = (path.to_ascii_lowercase(), home.to_ascii_lowercase());
        if p.starts_with(&format!("{h}/")) {
            return path[home.len() + 1..].to_owned();
        }
    }
    path
}

/// The files the agent of a chat wrote, in first-touch order. A file is "created" when it was
/// written without having been read or edited before in the conversation, else "modified".
/// The engine does not track files: this reads the tool calls.
pub fn chat_changed(entries: &[TranscriptEntry], home: &str) -> Vec<(String, FileChange)> {
    let mut seen: Vec<String> = Vec::new();
    let mut out: Vec<(String, FileChange)> = Vec::new();
    for entry in entries {
        let TranscriptItem::ToolCall {
            tool,
            input,
            is_error,
            ..
        } = &entry.item
        else {
            continue;
        };
        let Some(path) = tool_path(input) else {
            continue;
        };
        let lower = tool.to_ascii_lowercase();
        let path = relative_to(path, home);
        let known = seen.contains(&path);
        if !is_write_tool(&lower) {
            if matches!(tool_use(tool, input), ToolUse::Read(_)) && !known {
                seen.push(path);
            }
            continue;
        }
        if *is_error {
            continue;
        }
        let change = if lower == "write" && !known {
            FileChange::Created
        } else {
            FileChange::Modified
        };
        if !known {
            seen.push(path.clone());
        }
        if !out.iter().any(|(name, _)| *name == path) {
            out.push((path, change));
        }
    }
    out
}

/// The file the agent is writing right now: the last tool call, still without result, of a
/// running turn.
pub fn chat_writing(entries: &[TranscriptEntry], busy: bool) -> Option<String> {
    if !busy {
        return None;
    }
    match &entries.last()?.item {
        TranscriptItem::ToolCall {
            tool,
            input,
            output: None,
            ..
        } if is_write_tool(&tool.to_ascii_lowercase()) => tool_path(input).map(slashed),
        _ => None,
    }
}

/// Media type of an image file the agents can read, from its name.
pub fn image_media_type(name: &str) -> Option<&'static str> {
    let ext = name.rsplit_once('.')?.1.to_ascii_lowercase();
    match ext.as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "gif" => Some("image/gif"),
        "webp" => Some("image/webp"),
        _ => None,
    }
}

/// The counts of a test run read from a command's output: `(passed, failed)`. Knows the cargo,
/// pytest and jest summaries; `None` when the text holds no test summary.
pub fn test_counts(text: &str) -> Option<(u32, u32)> {
    /// The number just before `word` in `line` ("11 passed" → 11), skipping the places where
    /// no number precedes it ("test result: failed. 2 failed").
    fn before(line: &str, word: &str) -> Option<u32> {
        line.match_indices(word).find_map(|(at, _)| {
            line[..at]
                .trim_end()
                .rsplit(|c: char| !c.is_ascii_digit())
                .next()
                .and_then(|n| n.parse().ok())
        })
    }
    let mut found: Option<(u32, u32)> = None;
    for line in text.lines() {
        let lower = line.to_ascii_lowercase();
        // cargo: "test result: ok. 11 passed; 0 failed; ...", jest: "Tests: 1 failed, 11 passed",
        // pytest: "=== 11 passed, 1 failed in 0.4s ===".
        if !(lower.contains("passed") || lower.contains("failed")) {
            continue;
        }
        if !(lower.contains("test") || lower.contains("===")) {
            continue;
        }
        let passed = before(&lower, "passed");
        let failed = before(&lower, "failed");
        if passed.is_none() && failed.is_none() {
            continue;
        }
        let (p, f) = found.unwrap_or((0, 0));
        found = Some((p + passed.unwrap_or(0), f + failed.unwrap_or(0)));
    }
    found
}
