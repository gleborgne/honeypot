//! What the pointer shows over a task that waits for the human: the request itself, short enough
//! to read at a glance. The whole of it, and most answers, are in the task.

use crate::board::{Group, Row};
use crate::viewmodel::{self, DecisionKind};
use honeypot_client::DecisionBody;
use honeypot_i18n::{tr, trf, trn};

/// Most commands, steps or answers listed.
const ITEMS: usize = 6;
/// Most lines and characters of one text.
const TEXT_LINES: usize = 8;
const TEXT_CHARS: usize = 420;
/// The same for one item of a list.
const ITEM_LINES: usize = 3;
const ITEM_CHARS: usize = 160;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Part {
    Text(String),
    /// Said in grey: why, by whom, what is left out.
    Note(String),
    /// What cannot be undone.
    Warning(String),
    /// Commands or an error, word for word.
    Code(Vec<String>),
    /// The answers offered.
    Choices(Vec<String>),
    /// The steps of a plan, in order.
    Steps(Vec<String>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RequestPreview {
    /// `None`: the run stopped and asks for nothing precise.
    pub kind: Option<DecisionKind>,
    pub heading: String,
    /// Since when it waits.
    pub when: String,
    /// The whole title: the list cuts it.
    pub title: String,
    pub parts: Vec<Part>,
}

/// The preview of a row; `None` when the task does not wait for the human.
pub fn request_preview(row: &Row) -> Option<RequestPreview> {
    if row.group != Group::YourTurn {
        return None;
    }
    let kind = row.decision.as_ref().map(viewmodel::decision_kind);
    let mut parts = match &row.decision {
        Some(decision) => body_parts(&decision.body),
        None => Vec::new(),
    };
    if parts.is_empty() {
        parts.push(Part::Text(row.sentence.clone()));
    }
    if row.more > 0 {
        parts.push(Part::Note(trn("ui.board.more", row.more)));
    }
    Some(RequestPreview {
        kind,
        heading: tr(kind.map_or(Group::YourTurn.title_key(), DecisionKind::label_key)),
        when: row.when.clone(),
        title: row.task.title.clone(),
        parts,
    })
}

fn body_parts(body: &DecisionBody) -> Vec<Part> {
    let mut parts = Vec::new();
    match body {
        DecisionBody::Permission {
            agent,
            command,
            reason,
            tool,
            input,
        } => {
            let facts = viewmodel::permission_facts(tool, input, None);
            parts.push(Part::Text(viewmodel::wants_text(&facts, agent, tool)));
            let (steps, hidden) = viewmodel::folded_steps(&facts.steps);
            let whole = facts.target.as_deref().unwrap_or(command);
            if !steps.is_empty() {
                parts.push(Part::Code(items(steps.iter().map(|s| s.text.as_str()))));
            } else if !whole.trim().is_empty() {
                parts.push(Part::Code(vec![text(whole)]));
            }
            if hidden > 0 {
                parts.push(Part::Note(trn("ui.permission.reads", hidden)));
            }
            if !reason.trim().is_empty() {
                let reason = [("reason", text(reason))];
                parts.push(Part::Note(trf("ui.inbox.permission.why", &reason)));
            }
            if facts.irreversible {
                parts.push(Part::Warning(tr("ui.permission.irreversible")));
            }
        }
        DecisionBody::Question {
            text: asked,
            options,
        } => {
            push_text(&mut parts, asked);
            if !options.is_empty() {
                parts.push(Part::Choices(items(options.iter().map(String::as_str))));
            }
        }
        DecisionBody::PlanReview { title, steps, .. } => {
            push_text(&mut parts, title);
            if !steps.is_empty() {
                parts.push(Part::Steps(items(steps.iter().map(String::as_str))));
            }
        }
        DecisionBody::DiffReview {
            summary,
            files,
            verdict,
            ..
        } => {
            let rule = viewmodel::quick_review(verdict.as_ref());
            if let Some(notice) = rule.notice() {
                parts.push(if rule.is_blocked() {
                    Part::Warning(text(&notice))
                } else {
                    Part::Note(notice)
                });
            }
            push_text(&mut parts, summary);
            if *files > 0 {
                parts.push(Part::Note(trn("ui.inbox.diff.files", *files)));
            }
        }
        DecisionBody::StepFailure { agent, error } => {
            if let Some(agent) = agent.as_ref().filter(|a| !a.is_empty()) {
                let agent = [("agent", agent.clone())];
                parts.push(Part::Note(trf("ui.inbox.failure.agent", &agent)));
            }
            if !error.trim().is_empty() {
                parts.push(Part::Code(vec![text(error)]));
            }
        }
        // They hold no work: a task never waits for the human because of them.
        DecisionBody::TaskProposal { .. } | DecisionBody::StuckAlert { .. } => {}
    }
    parts
}

fn push_text(parts: &mut Vec<Part>, said: &str) {
    if !said.trim().is_empty() {
        parts.push(Part::Text(text(said)));
    }
}

fn text(said: &str) -> String {
    cut(said, TEXT_LINES, TEXT_CHARS)
}

/// The first items, each one cut; "…" when some are left out.
fn items<'a>(all: impl ExactSizeIterator<Item = &'a str>) -> Vec<String> {
    let more = all.len() > ITEMS;
    let mut shown: Vec<String> = all
        .take(ITEMS)
        .map(|item| cut(item, ITEM_LINES, ITEM_CHARS))
        .collect();
    if more {
        shown.push("…".into());
    }
    shown
}

fn cut(said: &str, lines: usize, chars: usize) -> String {
    let whole = said.trim().lines().collect::<Vec<_>>().join("\n");
    let start = whole.lines().take(lines).collect::<Vec<_>>().join("\n");
    let start: String = start.chars().take(chars).collect();
    if start.len() < whole.len() {
        format!("{}…", start.trim_end())
    } else {
        start
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::board;
    use honeypot_client::ServiceClient;
    use honeypot_client::board::BoardClient;
    use honeypot_client::mock::MockClient;
    use jiff::Timestamp;

    fn row(task: &str) -> Row {
        let mock = MockClient::new();
        let (tasks, cards) = (mock.board().unwrap(), mock.kanban().unwrap());
        let inbox = mock.inbox().unwrap();
        let board = board(&tasks, &cards, &inbox, None, Timestamp::now());
        board.find(&task.into()).unwrap().clone()
    }

    #[test]
    fn a_question_shows_its_answers() {
        let preview = request_preview(&row("t-csv")).unwrap();
        assert_eq!(preview.kind, Some(DecisionKind::Question));
        assert!(matches!(&preview.parts[0], Part::Text(t) if t.contains("UTC")));
        assert!(matches!(&preview.parts[1], Part::Choices(c) if c.len() == 2));
    }

    #[test]
    fn a_deletion_shows_the_command_and_the_warning() {
        let mut row = row("t-dates");
        row.more = 2;
        row.decision.as_mut().unwrap().body = DecisionBody::Permission {
            agent: "dev-1".into(),
            command: String::new(),
            reason: "Cleans up".into(),
            tool: "Bash".into(),
            input: serde_json::json!({ "command": "rm -rf target" }),
        };
        let parts = request_preview(&row).unwrap().parts;
        assert!(parts.contains(&Part::Code(vec!["rm -rf target".into()])));
        assert!(parts.contains(&Part::Warning(tr("ui.permission.irreversible"))));
        assert!(matches!(&parts[2], Part::Note(n) if n.contains("Cleans up")));
        assert_eq!(
            parts.last(),
            Some(&Part::Note(trn("ui.board.more", 2usize)))
        );
    }

    #[test]
    fn without_a_request_the_sentence_is_said() {
        let mut row = row("t-csv");
        row.decision = None;
        let preview = request_preview(&row).unwrap();
        assert_eq!(preview.kind, None);
        assert_eq!(preview.parts[0], Part::Text(row.sentence.clone()));
        row.group = Group::Moving;
        assert_eq!(request_preview(&row), None);
    }

    #[test]
    fn what_is_long_is_cut() {
        assert_eq!(cut("a\nb\nc", 2, 10), "a\nb…");
        assert_eq!(cut("abcdef", 2, 3), "abc…");
        assert_eq!(cut(" abc \r\n", 2, 3), "abc");
        let many = ["x"; ITEMS + 1];
        assert_eq!(items(many.into_iter()).last().unwrap(), "…");
        assert_eq!(items(many[1..].iter().copied()).len(), ITEMS);
    }
}
