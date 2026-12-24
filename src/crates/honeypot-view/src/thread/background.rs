//! A command the agent left running while it did something else, in words.

use honeypot_core::{BackgroundCommand, BackgroundKind, BackgroundStatus};
use honeypot_i18n::{tr, trf};
use jiff::Timestamp;

use crate::viewmodel;

#[derive(Debug, Clone, PartialEq)]
pub struct BackgroundLine {
    /// Its name in the journal of the agent.
    pub id: String,
    /// What the agent said it does; may be empty.
    pub what: String,
    /// Another agent, and not a command.
    pub agent: bool,
    pub status: BackgroundStatus,
    pub at: Timestamp,
    pub ended_at: Option<Timestamp>,
}

impl BackgroundLine {
    pub(crate) fn new(
        command: &BackgroundCommand,
        at: Timestamp,
        ended_at: Option<Timestamp>,
    ) -> Self {
        Self {
            id: command.id.clone(),
            what: command.description.trim().to_owned(),
            agent: command.kind == BackgroundKind::Agent,
            status: command.status,
            at,
            ended_at,
        }
    }

    /// `working`: the agent works or waits. Without it, nobody tells how the command goes.
    pub fn runs(&self, working: bool) -> bool {
        working && self.status == BackgroundStatus::Running
    }

    /// "Background command: runs the tests".
    pub fn title(&self) -> String {
        let kind = if self.agent { "agent" } else { "command" };
        if self.what.is_empty() {
            tr(&format!("ui.talk.background.{kind}"))
        } else {
            trf(
                &format!("ui.talk.background.{kind}_what"),
                &[("what", self.what.clone())],
            )
        }
    }

    /// "running for 2 min", "failed after 40 s".
    pub fn state(&self, working: bool, now: Timestamp) -> String {
        let key = match self.status {
            BackgroundStatus::Running if working => "running",
            BackgroundStatus::Running => return tr("ui.talk.background.lost"),
            BackgroundStatus::Done => "done",
            BackgroundStatus::Failed => "failed",
            BackgroundStatus::Stopped => "stopped",
        };
        let seconds = viewmodel::seconds_since(self.at, self.ended_at.unwrap_or(now));
        trf(
            &format!("ui.talk.background.{key}"),
            &[("time", viewmodel::format_span(seconds))],
        )
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Talk, Work, talk};
    use super::*;
    use honeypot_core::projection::{TranscriptEntry, TranscriptItem};

    fn at(minute: i64) -> Timestamp {
        Timestamp::from_second(1_800_000_000 + minute * 60).unwrap()
    }

    fn background(status: BackgroundStatus, ended: Option<i64>) -> TranscriptItem {
        TranscriptItem::BackgroundCommand {
            command: BackgroundCommand {
                id: "b1".into(),
                kind: BackgroundKind::Command,
                description: "Runs the tests".into(),
                status,
            },
            ended_at: ended.map(at),
        }
    }

    fn read(items: Vec<TranscriptItem>, working: bool) -> Talk {
        let entries: Vec<TranscriptEntry> = (1..)
            .zip(items)
            .map(|(seq, item)| TranscriptEntry {
                seq,
                ts: at(seq as i64),
                item,
            })
            .collect();
        talk(&entries, &[], working)
    }

    fn call(output: Option<&str>) -> TranscriptItem {
        TranscriptItem::ToolCall {
            call_id: None,
            tool: "Bash".into(),
            input: serde_json::json!({ "command": "cargo test" }),
            output: output.map(Into::into),
            is_error: false,
            ended_at: None,
            attachments: Vec::new(),
        }
    }

    fn says(text: &str) -> TranscriptItem {
        TranscriptItem::AgentMessage { text: text.into() }
    }

    #[test]
    fn an_agent_that_said_its_piece_waits_for_its_command() {
        let items = |last: Vec<TranscriptItem>| {
            let mut items = vec![
                call(Some("started")),
                background(BackgroundStatus::Running, None),
            ];
            items.extend(last);
            items
        };
        let waiting = read(items(vec![says("I wait.")]), true);
        assert_eq!(waiting.background().len(), 1);
        assert_eq!(waiting.waits_since(), Some(at(3)));
        // It does something else meanwhile.
        let busy = read(items(vec![says("Meanwhile."), call(None)]), true);
        assert_eq!((busy.background().len(), busy.waits_since()), (1, None));
        // Nobody follows the command any more.
        let over = read(items(vec![says("I wait.")]), false);
        assert_eq!((over.background().len(), over.waits_since()), (0, None));
        assert_eq!(over.find("the tests").len(), 1);
    }

    #[test]
    fn a_command_ends_where_it_started_and_folds_with_the_work() {
        let talk = read(
            vec![
                call(Some("started")),
                background(BackgroundStatus::Done, Some(6)),
                says("I wait."),
                says("The tests pass."),
            ],
            false,
        );
        let turn = &talk.turns[0];
        let Work::Background { line, .. } = &turn.steps[1] else {
            panic!("{:?}", turn.steps);
        };
        assert_eq!(line.ended_at, Some(at(6)));
        assert!(!line.runs(true));
        assert!(matches!(&turn.answer[..], [Work::Said { text, .. }] if text == "The tests pass."));
        assert_eq!(turn.last_sign(), at(6));
    }
}
