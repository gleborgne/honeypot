//! The raw log: kinds, rows, plain text copy and filter.

use std::ops::Range;

use honeypot_client::*;
use honeypot_i18n::tr;

use crate::palette as theme;

pub fn log_kind_key(kind: LogKind) -> &'static str {
    match kind {
        LogKind::Read => "ui.log.kind.read",
        LogKind::Write => "ui.log.kind.write",
        LogKind::Command => "ui.log.kind.command",
        LogKind::Mcp => "ui.log.kind.mcp",
        LogKind::You => "ui.log.kind.you",
        LogKind::Message => "ui.log.kind.message",
        LogKind::Event => "ui.log.kind.event",
    }
}

pub fn log_kind_color(kind: LogKind) -> theme::Color {
    match kind {
        LogKind::Read => theme::TEXT_SUBTLE,
        LogKind::Write => theme::WRITE,
        LogKind::Command => theme::TEXT,
        LogKind::Mcp => theme::LINK,
        LogKind::You => theme::SUCCESS,
        LogKind::Message => theme::TEXT,
        LogKind::Event => theme::TEXT_SUBTLE,
    }
}

/// Width of the kind column, in characters.
const KIND_WIDTH: usize = 10;

/// One log line as a single selectable string, with the byte ranges to color.
#[derive(Debug, Clone, PartialEq)]
pub struct LogRow {
    pub text: String,
    pub time: Range<usize>,
    pub kind: Range<usize>,
    pub kind_color: theme::Color,
    /// The agent column (empty range when the line names no agent).
    pub agent: Range<usize>,
}

/// Width of the agent column, in characters.
const AGENT_WIDTH: usize = 12;

pub fn log_row(entry: &LogEntry) -> LogRow {
    let label = tr(log_kind_key(entry.kind)).to_string();
    let padded = format!("{label:<KIND_WIDTH$}");
    let time = 0..entry.time.len();
    let kind_start = entry.time.len() + 2;
    let agent = entry.agent.as_deref().unwrap_or("");
    let agent_start = kind_start + padded.len();
    let text = format!(
        "{}  {}{:<AGENT_WIDTH$} {}",
        entry.time, padded, agent, entry.text
    );
    LogRow {
        text,
        time,
        kind: kind_start..kind_start + label.len(),
        kind_color: if entry.is_error() {
            theme::DANGER
        } else {
            log_kind_color(entry.kind)
        },
        agent: agent_start..agent_start + agent.len(),
    }
}

/// The whole log as plain text, one line per entry (what "Copy all" puts in the clipboard).
pub fn log_to_text(entries: &[LogEntry]) -> String {
    let mut out = String::with_capacity(entries.len() * 64);
    for entry in entries {
        out.push_str(&log_row(entry).text);
        out.push('\n');
    }
    out
}

/// What the raw log shows: the kinds picked (none picked = all), reads hidden by default, and
/// a search text.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LogFilter {
    pub writes: bool,
    pub commands: bool,
    pub errors: bool,
    pub show_reads: bool,
    pub search: String,
}

impl LogFilter {
    pub fn any_kind(&self) -> bool {
        self.writes || self.commands || self.errors
    }

    pub fn keeps(&self, entry: &LogEntry) -> bool {
        if entry.kind == LogKind::Read && !self.show_reads {
            return false;
        }
        if self.any_kind() {
            let kept = (self.writes && entry.kind == LogKind::Write)
                || (self.commands && entry.kind == LogKind::Command)
                || (self.errors && entry.is_error());
            if !kept {
                return false;
            }
        }
        let needle = self.search.trim().to_lowercase();
        needle.is_empty()
            || entry.text.to_lowercase().contains(&needle)
            || entry
                .agent
                .as_deref()
                .is_some_and(|a| a.to_lowercase().contains(&needle))
    }
}

/// The indexes of the log lines the filter keeps.
pub fn filter_log(entries: &[LogEntry], filter: &LogFilter) -> Vec<usize> {
    entries
        .iter()
        .enumerate()
        .filter(|(_, e)| filter.keeps(e))
        .map(|(i, _)| i)
        .collect()
}

#[cfg(test)]
mod tests;
