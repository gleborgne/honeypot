//! What a task leaves once nobody works on it: its summary, or the last words of its agents.

use honeypot_client::api;
use honeypot_client::board::{BoardTask, DocumentSummary, RunAgents, TaskThread};
use honeypot_core::projection::ThreadItem;
use honeypot_i18n::{trf, trn};
use jiff::Timestamp;

use super::{handled_text, stamp};
use crate::board::Row;

/// The document made from the `summary.md` of a run.
const SUMMARY: &str = "summary";

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Recap {
    /// "Ended: 9:14 · 3 agents · 7 of 9 handled".
    pub facts: String,
    /// The document to read; the screen loads its text.
    pub document: Option<String>,
    /// The last thing an agent said, in Markdown.
    pub words: Option<String>,
}

/// The latest summary: the one of the task before the one of a part of it (`review-summary`).
pub fn summary_document(documents: &[DocumentSummary]) -> Option<&DocumentSummary> {
    let documents = documents.iter();
    documents
        .filter_map(|d| Some((is_summary(&d.name)?, d)))
        .max_by_key(|(whole, d)| (*whole, d.updated_at))
        .map(|(_, d)| d)
}

/// The document to read once the work is over: the summary, else the last one published.
pub fn result_document(task: &BoardTask) -> Option<&str> {
    let documents = task.document_names.iter();
    documents
        .max_by_key(|d| (is_summary(&d.name), d.published_at))
        .map(|d| d.name.as_str())
}

/// Does this document sum up the task (`true`) or a part of it (`false`)? `None`: neither.
pub fn is_summary(name: &str) -> Option<bool> {
    let start = name.strip_suffix(SUMMARY)?;
    (start.is_empty() || start.ends_with('-')).then_some(start.is_empty())
}

/// `None` while the task is not over.
pub fn recap(
    row: &Row,
    runs: &[RunAgents],
    thread: &TaskThread,
    documents: &[DocumentSummary],
    now: Timestamp,
) -> Option<Recap> {
    let over = row.task.closed_at.is_some() || row.task.status.is_some_and(api::is_final);
    let agents = || runs.iter().flat_map(|run| &run.agents);
    if !over || agents().any(|a| a.status.is_live()) {
        return None;
    }
    let entries = || thread.entries.iter().rev();
    let ended = entries().find_map(|e| match e.item {
        ThreadItem::RunEnded { .. } => {
            Some(trf("ui.thread.recap.ended", &[("when", stamp(e.ts, now))]))
        }
        _ => None,
    });
    let count = agents().count();
    let facts: Vec<String> = ended
        .into_iter()
        .chain((count > 0).then(|| trn("ui.thread.recap.agents", count)))
        .chain(handled_items(&row.task))
        .collect();
    Some(Recap {
        facts: facts.join(" · "),
        document: summary_document(documents).map(|d| d.name.clone()),
        words: entries().find_map(|e| match &e.item {
            ThreadItem::AgentMessage { text, .. } if !text.trim().is_empty() => Some(text.clone()),
            _ => None,
        }),
    })
}

/// What was handled of the items of the documents. Not beside points, which are counted under it:
/// two counts of "handled" would contradict each other.
fn handled_items(task: &BoardTask) -> Option<String> {
    let items = &task.documents.items;
    (items.total > 0 && task.points.is_empty()).then(|| handled_text(items))
}

/// The text without its first title, which only repeats the one of the section.
pub fn without_title(text: &str) -> &str {
    let text = text.trim_start();
    match text.strip_prefix("# ") {
        Some(rest) => rest.split_once('\n').map_or("", |(_, body)| body).trim(),
        None => text.trim_end(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use honeypot_client::BoardClient;
    use honeypot_client::mock::MockClient;
    use honeypot_client::mock::board::BIG_TASK;
    use honeypot_core::{ExecutionStatus, TaskId};

    fn document(name: &str, minutes: i64) -> DocumentSummary {
        let client = MockClient::new();
        let mut document = client.documents(&TaskId::from(BIG_TASK)).unwrap().remove(0);
        document.name = name.into();
        document.updated_at = Timestamp::from_second(minutes * 60).unwrap();
        document
    }

    #[test]
    fn the_summary_of_the_task_comes_before_the_ones_of_its_parts() {
        let found = |names: &[(&str, i64)]| {
            let all: Vec<_> = names.iter().map(|(n, at)| document(n, *at)).collect();
            summary_document(&all).map(|d| d.name.clone())
        };
        assert_eq!(found(&[("audit", 1), ("nosummary", 2)]), None);
        assert_eq!(
            found(&[("review-summary", 9), ("summary", 1)]).as_deref(),
            Some("summary")
        );
        assert_eq!(
            found(&[("a-summary", 1), ("b-summary", 2)]).as_deref(),
            Some("b-summary")
        );
    }

    #[test]
    fn a_task_at_work_has_no_recap_and_a_finished_one_does() {
        let client = MockClient::new();
        let (tasks, cards) = (client.board().unwrap(), {
            use honeypot_client::ServiceClient;
            client.kanban().unwrap()
        });
        let board = crate::board::board(&tasks, &cards, &[], None, Timestamp::now());
        let of = |row: &Row| {
            let id = &row.task.id;
            recap(
                row,
                &client.task_agents(id).unwrap(),
                &client.thread(id).unwrap(),
                &client.documents(id).unwrap(),
                Timestamp::now(),
            )
        };
        assert!(board.moving.iter().all(|row| of(row).is_none()));
        let mut finished = board.done_today.iter().chain(&board.done_earlier);
        let row = finished
            .find(|row| row.task.status == Some(ExecutionStatus::Succeeded))
            .unwrap();
        let recap = of(row).unwrap();
        assert_eq!(recap.document.as_deref(), Some("summary"));
        assert!(!recap.facts.is_empty());
    }

    #[test]
    fn the_items_of_the_documents_are_not_counted_beside_the_points() {
        let mut tasks = MockClient::new().board().unwrap().into_iter();
        let mut task = tasks
            .find(|t| t.documents.items.total > 0 && !t.points.is_empty())
            .unwrap();
        assert_eq!(handled_items(&task), None);
        task.points.clear();
        assert!(handled_items(&task).is_some());
    }

    #[test]
    fn the_title_of_a_summary_is_not_said_twice() {
        assert_eq!(without_title("# Summary\n\nDone.\n"), "Done.");
        assert_eq!(without_title("Done.\n\n# Next\n"), "Done.\n\n# Next");
        assert_eq!(without_title("# Alone"), "");
    }
}
