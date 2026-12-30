//! What a task leaves once nobody works on it: its summary, or the last words of its agents.

use honeypot_client::api;
use honeypot_client::board::{BoardTask, DocumentSummary, RunAgents, TaskThread};
use honeypot_core::is_summary;
use honeypot_core::projection::ThreadItem;
use honeypot_i18n::{trf, trn};
use jiff::Timestamp;

use super::{handled_text, stamp};
use crate::board::Row;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Recap {
    /// "Ended: 9:14 · 3 agents · 7 of 9 handled".
    pub facts: String,
    /// The document to read; the screen loads its text.
    pub document: Option<String>,
    /// The last thing an agent said, in Markdown.
    pub words: Option<String>,
}

/// The last report, as the service says it. An older service does not: then the summary by its
/// name, the one of the task before the one of a part of it (`review-summary`).
pub fn summary_document(documents: &[DocumentSummary]) -> Option<&DocumentSummary> {
    let said = documents.iter().find(|d| d.latest_report);
    said.or_else(|| {
        (documents.iter())
            .filter_map(|d| Some((is_summary(&d.name)?, d)))
            .max_by_key(|(whole, d)| (*whole, d.updated_at))
            .map(|(_, d)| d)
    })
}

/// The same document, from what the board knows of the task.
pub fn report_name(task: &BoardTask) -> Option<&str> {
    let documents = &task.document_names;
    let said = documents.iter().find(|d| d.report.is_some());
    let said = said.or_else(|| {
        let named = documents.iter().filter(|d| is_summary(&d.name).is_some());
        named.max_by_key(|d| (is_summary(&d.name), d.published_at))
    });
    said.map(|d| d.name.as_str())
}

/// The document to read once the work is over: the last report, else the last one published.
pub fn result_document(task: &BoardTask) -> Option<&str> {
    report_name(task).or_else(|| {
        let last = task.document_names.iter().max_by_key(|d| d.published_at)?;
        Some(last.name.as_str())
    })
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

/// A single paragraph for the sidebar. Prefer an explicit call for attention
/// even when it follows pages of implementation notes.
pub fn attention_preview(text: &str) -> String {
    use honeypot_core::projection::plain;
    match striking(text) {
        Some((_, line)) => cut(line),
        None => plain(text).chars().take(LIMIT).collect(),
    }
}

/// The paragraph of a report that asks something of the human, or warns them. `None` without one.
pub fn asked_attention(text: &str) -> Option<String> {
    let (rank, line) = striking(text)?;
    (rank == ASKS).then(|| cut(line))
}

const LIMIT: usize = 320;
/// The rank of a paragraph that calls for attention.
const ASKS: u8 = 2;

/// The first paragraph of the highest rank, and that rank.
fn striking(text: &str) -> Option<(u8, String)> {
    use honeypot_core::projection::plain;
    let mut priority = 0;
    let mut best = None;
    let mut code = false;
    let normalized = without_title(text)
        .replace("\r\n", "\n")
        .replace("\n#", "\n\n#");
    for block in normalized.split("\n\n") {
        let mut paragraph = Vec::new();
        for line in block.lines().map(str::trim) {
            if line.starts_with("```") || line.starts_with("~~~") {
                code = !code;
                continue;
            }
            if code || line.starts_with(['|', '!']) || line.is_empty() {
                continue;
            }
            let heading = line.starts_with('#');
            let line = line.trim_start_matches(['#', '>', '-', '*', ' ']);
            if line.is_empty() {
                continue;
            }
            let key = line.to_lowercase();
            let important = [
                "à décider",
                "décision",
                "risque",
                "risk",
                "à vérifier",
                "à valider",
                "à faire",
                "attention",
                "blocage",
                "ce que vous devez",
                "ce que tu dois",
                "action required",
                "to check",
                "needs review",
                "decision",
                "blocker",
                "warning",
            ];
            let rank = if important.iter().any(|prefix| key.starts_with(prefix)) {
                ASKS
            } else if key.starts_with("la suite") || key.starts_with("next steps") {
                1
            } else {
                0
            };
            if heading {
                priority = rank;
                continue;
            }
            if paragraph.is_empty() {
                priority = priority.max(rank);
            }
            paragraph.push(line);
        }
        if paragraph.is_empty() {
            continue;
        }
        if best.as_ref().is_none_or(|(score, _)| priority > *score) {
            best = Some((priority, plain(&paragraph.join(" "))));
        }
        if priority == ASKS {
            break;
        }
    }
    best
}

fn cut(line: String) -> String {
    let Some((end, _)) = line.char_indices().nth(LIMIT - 1) else {
        return line;
    };
    let prefix = &line[..end];
    let cut = prefix
        .rfind(' ')
        .filter(|&i| i > prefix.len() / 2)
        .unwrap_or(end);
    format!("{}…", &prefix[..cut])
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
        let mut finished = board.finished.iter();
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
    fn sidebar_highlights_action_in_a_long_summary() {
        let report = format!(
            "# Résumé\n\n{}\n\n## Ce que vous devez faire\n\n**Valider** le projet.\nPuis tester.\n\n## Détails\n\nFin.",
            "Déjà fait. ".repeat(100)
        );
        assert_eq!(
            attention_preview(&report),
            "Valider le projet. Puis tester."
        );
        assert_eq!(attention_preview("Done.\n\nDetails."), "Done.");
        assert_eq!(
            attention_preview("Done.\r\n## Action required\r\n\r\nCheck it.\r\n\r\nDetails."),
            "Check it."
        );
        assert_eq!(
            attention_preview("Done.\n\n## Next steps\n\nCheck it."),
            "Check it."
        );
        let preview = attention_preview(&"é".repeat(900));
        assert_eq!(preview.chars().count(), 320);
        assert!(preview.ends_with('…'));
    }

    #[test]
    fn the_title_of_a_summary_is_not_said_twice() {
        assert_eq!(without_title("# Summary\n\nDone.\n"), "Done.");
        assert_eq!(without_title("Done.\n\n# Next\n"), "Done.\n\n# Next");
        assert_eq!(without_title("# Alone"), "");
    }
}
