//! The short lines beside "Where it stands": what a document asks for, and the counts of the
//! headings.

use honeypot_client::board::{BoardTask, DocumentSummary, TaskProgress};
use honeypot_core::PrivateNote;
use honeypot_i18n::{tr, trf, trn};
use jiff::Timestamp;

use super::stamp;
use crate::points::handled;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocumentLine {
    pub title: String,
    /// "2 to decide", "2 to handle", "version 3, not read yet".
    pub note: String,
    /// "10:20".
    pub when: String,
}

/// What waits in the document first, then whether the human has read it.
pub fn document_line(document: &DocumentSummary, now: Timestamp) -> DocumentLine {
    let counts = &document.counts;
    let open = counts.todo + counts.doing;
    let version = [("version", document.version.to_string())];
    // An older service does not know what was read: nothing is said of it.
    let unread = (document.read_version).is_some_and(|read| read < document.version);
    let note = if document.open_questions > 0 {
        trn("ui.glance.to_decide", document.open_questions)
    } else if open > 0 {
        trn("ui.home.document.open", open)
    } else if unread {
        trf("ui.home.document.unread", &version)
    } else if counts.total > 0 {
        tr("ui.home.document.handled")
    } else {
        trf("ui.home.document.version", &version)
    };
    DocumentLine {
        title: document.title.trim().to_owned(),
        note,
        when: stamp(document.updated_at, now),
    }
}

/// "Plan, version 3, 10:31": where a private note was taken.
pub fn note_place(note: &PrivateNote, documents: &[DocumentSummary], now: Timestamp) -> String {
    let known = documents.iter().find(|d| d.name == note.document);
    let title = known.map(|d| d.title.trim()).filter(|t| !t.is_empty());
    let title = title.unwrap_or(&note.document).to_owned();
    let place = trf(
        "ui.document.named_version",
        &[("title", title), ("version", note.version.to_string())],
    );
    format!("{place}, {}", stamp(note.at, now))
}

/// "3 done out of 6".
pub fn steps_count(progress: &TaskProgress) -> String {
    let done = ("done", progress.done.to_string());
    let total = ("total", progress.total.to_string());
    trf("ui.home.steps.done_of", &[done, total])
}

/// "2 left of 5", "5 handled".
pub fn points_count(task: &BoardTask) -> String {
    let (done, total) = handled(task);
    if done == total {
        return trn("ui.home.points.handled", total);
    }
    let open = ("open", (total - done).to_string());
    trf(
        "ui.home.points.open_of",
        &[open, ("total", total.to_string())],
    )
}

#[cfg(test)]
mod tests {
    use honeypot_client::board::BoardClient;
    use honeypot_client::mock::MockClient;
    use honeypot_core::projection::{PointView, TaskPoint};
    use honeypot_core::{ItemCounts, ItemStatus};

    use super::super::sample::document;
    use super::*;
    use crate::board::tests::sample::{both, noon};

    #[test]
    fn a_document_says_what_waits_in_it_before_its_version() {
        let mut plan = document("plan", "Plan", 3);
        let note = |plan: &DocumentSummary| both(|| document_line(plan, noon()).note);
        plan.read_version = None;
        assert_eq!(note(&plan), ["version 3", "version 3"]);
        plan.read_version = Some(2);
        assert_eq!(
            note(&plan),
            ["version 3, pas encore lue", "version 3, not read yet"]
        );
        plan.counts = ItemCounts {
            total: 4,
            todo: 1,
            doing: 1,
            done: 2,
            ..ItemCounts::default()
        };
        assert_eq!(note(&plan), ["2 à traiter", "2 to handle"]);
        plan.open_questions = 1;
        assert_eq!(note(&plan)[0], "1 à décider");
        plan.open_questions = 0;
        plan.read_version = Some(3);
        plan.counts = ItemCounts {
            total: 2,
            verified: 2,
            ..ItemCounts::default()
        };
        assert_eq!(note(&plan), ["tout est traité", "all handled"]);
    }

    #[test]
    fn a_private_note_says_where_it_was_taken() {
        let note = PrivateNote {
            id: "n".into(),
            at: noon(),
            text: "Ask Lea".into(),
            document: "plan".into(),
            version: 2,
            quote: String::new(),
        };
        let place = |documents: &[DocumentSummary]| both(|| note_place(&note, documents, noon()));
        let known = place(&[document("plan", "Plan du menu", 3)]);
        assert!(known[0].starts_with("Plan du menu, version 2, "));
        assert!(place(&[])[1].starts_with("plan, version 2, "));
    }

    #[test]
    fn the_points_say_what_is_left_then_what_was_handled() {
        let mut task = MockClient::new().board().unwrap().remove(0);
        let point = |id, status| {
            let mut point = TaskPoint::new(id, noon(), "Look at it", false);
            point.item.status = status;
            PointView::new(&point, |_| true)
        };
        let (done, todo) = (ItemStatus::Dropped, ItemStatus::Todo);
        task.points = vec![point(1, done), point(2, todo), point(3, todo)];
        assert_eq!(
            both(|| points_count(&task)),
            ["reste 2 sur 3", "2 left of 3"]
        );
        // Done by an agent is not handled: the human has not looked at it.
        task.points = [1, 2, 3].map(|id| point(id, ItemStatus::Dropped)).into();
        assert_eq!(both(|| points_count(&task)), ["3 traités", "3 handled"]);
    }
}
