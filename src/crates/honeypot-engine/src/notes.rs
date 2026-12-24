//! Working notes the agents leave for each other: one Markdown file per topic, only added to.
//!
//! Those of a task are deleted with it; those of a project last.

use std::io::Write;
use std::path::Path;

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::documents::document_name;
use crate::tools::ToolError;

/// Longest note shown to the human in the thread.
pub const MAX_UPDATE_CHARS: usize = 600;
/// Below this, `read_notes` without a topic returns everything.
const MAX_ALL_CHARS: usize = 8_000;
/// Longest topic returned: its end is the most recent.
const MAX_TOPIC_CHARS: usize = 30_000;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoteScope {
    /// The agents of this task.
    #[default]
    Task,
    /// Every task of the project, now and later.
    Project,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Topic {
    pub topic: String,
    /// Size of the file, in bytes.
    pub size: u64,
    pub updated_at: Option<Timestamp>,
}

fn internal(e: std::io::Error) -> ToolError {
    ToolError::new(crate::tools::ToolErrorCode::Internal, e.to_string())
}

/// Adds a note at the end of a topic, signed by `author`. Returns the name of the topic.
pub fn write(
    dir: &Path,
    topic: &str,
    author: &str,
    at: Timestamp,
    text: &str,
) -> Result<String, ToolError> {
    let topic = document_name(topic)?;
    if text.trim().is_empty() {
        return Err(ToolError::invalid("the note is empty"));
    }
    std::fs::create_dir_all(dir).map_err(internal)?;
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join(format!("{topic}.md")))
        .map_err(internal)?;
    // In one write: two agents never mix their lines.
    let entry = format!(
        "**{author}, {}**\n\n{}\n\n",
        at.strftime("%Y-%m-%d %H:%M UTC"),
        text.trim()
    );
    file.write_all(entry.as_bytes()).map_err(internal)?;
    Ok(topic)
}

/// The topics of `dir`, by name.
pub fn topics(dir: &Path) -> Vec<Topic> {
    let mut out: Vec<Topic> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let topic = name.strip_suffix(".md")?.to_owned();
            let meta = entry.metadata().ok().filter(std::fs::Metadata::is_file)?;
            Some(Topic {
                topic,
                size: meta.len(),
                updated_at: meta.modified().ok().and_then(|t| t.try_into().ok()),
            })
        })
        .collect();
    out.sort_by(|a, b| a.topic.cmp(&b.topic));
    out
}

pub fn topic_text(dir: &Path, topic: &str) -> std::io::Result<String> {
    std::fs::read_to_string(dir.join(format!("{topic}.md")))
}

/// What `read_notes` returns: one topic, all of them when they are short, or their list.
pub fn read(dir: &Path, topic: Option<&str>) -> Result<String, ToolError> {
    let all = topics(dir);
    let list = |all: &[Topic]| -> String {
        let lines = all
            .iter()
            .map(|t| format!("- {} ({} bytes)", t.topic, t.size));
        lines.collect::<Vec<_>>().join("\n")
    };
    if let Some(topic) = topic.filter(|t| !t.trim().is_empty()) {
        let topic = document_name(topic)?;
        if !all.iter().any(|t| t.topic == topic) {
            return Err(ToolError::not_found(format!(
                "no notes about {topic:?}; topics:\n{}",
                list(&all)
            )));
        }
        let text = topic_text(dir, &topic).map_err(internal)?;
        let skipped = text.chars().count().saturating_sub(MAX_TOPIC_CHARS);
        let start = text.char_indices().nth(skipped).map_or(0, |(ix, _)| ix);
        return Ok(if start == 0 {
            text
        } else {
            format!("[The oldest notes are not shown.]\n\n{}", &text[start..])
        });
    }
    if all.is_empty() {
        return Ok("There are no notes yet.".to_owned());
    }
    if all.iter().map(|t| t.size).sum::<u64>() > MAX_ALL_CHARS as u64 {
        return Ok(format!("Topics (read one with `topic`):\n\n{}", list(&all)));
    }
    let mut out = String::new();
    for t in &all {
        let text = topic_text(dir, &t.topic).map_err(internal)?;
        out.push_str(&format!("# {}\n\n{text}", t.topic));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_are_signed_and_added() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("notes");
        let at: Timestamp = "2026-12-22T14:03:00Z".parse().unwrap();
        assert_eq!(read(&dir, None).unwrap(), "There are no notes yet.");
        write(&dir, "Cache", "dev-1", at, "The key is built in `x`.\n").unwrap();
        let topic = write(&dir, "cache.md", "dev-2", at, "It ignores the locale.").unwrap();
        assert_eq!(topic, "cache");
        let text = read(&dir, Some("cache")).unwrap();
        assert_eq!(
            text,
            "**dev-1, 2026-12-22 14:03 UTC**\n\nThe key is built in `x`.\n\n\
             **dev-2, 2026-12-22 14:03 UTC**\n\nIt ignores the locale.\n\n"
        );
        assert!(read(&dir, None).unwrap().starts_with("# cache\n\n**dev-1"));
        assert!(write(&dir, "cache", "dev-1", at, "  ").is_err());
        let error = read(&dir, Some("api")).unwrap_err();
        assert!(error.message.contains("- cache"), "{error}");
    }

    #[test]
    fn long_notes_are_listed_or_cut() {
        let tmp = tempfile::tempdir().unwrap();
        let at = Timestamp::UNIX_EPOCH;
        let long = format!("{}END", "é".repeat(MAX_TOPIC_CHARS));
        write(tmp.path(), "api", "dev-1", at, &long).unwrap();
        let all = read(tmp.path(), None).unwrap();
        assert!(all.contains("- api (") && !all.contains("END"), "{all}");
        let one = read(tmp.path(), Some("api")).unwrap();
        assert!(one.contains("oldest") && one.trim_end().ends_with("END"));
    }
}
