//! A document of a task as one of its versions was published.

use super::{Projection, TaskState};
use crate::{DocumentRecord, EventEnvelope, TaskEvent};

impl TaskState {
    /// The document `name` right after its version `version` was published: the title, the
    /// author and the items of that moment. `None` when `events`, the journal of the task from
    /// its start, does not have this version.
    pub fn document_as_published(
        events: &[EventEnvelope<TaskEvent>],
        name: &str,
        version: u32,
    ) -> Option<DocumentRecord> {
        let published = events.iter().position(|e| {
            matches!(&e.event, TaskEvent::DocumentPublished { document, version: v, .. }
                if document == name && *v == version)
        })?;
        Self::replay(&events[..=published]).documents.remove(name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::projection::test_util::envelopes;
    use crate::{Actor, DocumentKind, ItemSpec, ItemStatus};

    fn published(document: &str, version: u32, items: &[(&str, &str)]) -> TaskEvent {
        TaskEvent::DocumentPublished {
            document: document.into(),
            kind: DocumentKind::Audit,
            title: format!("Pass {version}"),
            summary: String::new(),
            version,
            by: Actor::Human,
            items: items
                .iter()
                .map(|&(id, title)| ItemSpec {
                    id: id.into(),
                    title: title.into(),
                    severity: None,
                    waits_for: Vec::new(),
                    files: Vec::new(),
                })
                .collect(),
            execution: None,
            step: None,
            code: None,
            questions: vec![],
            tries: vec![],
        }
    }

    #[test]
    fn a_version_has_the_items_of_its_moment() {
        let events = envelopes(vec![
            published("audit", 1, &[("F1", "Slow query")]),
            TaskEvent::ItemUpdated {
                document: "audit".into(),
                item: "F1".into(),
                status: ItemStatus::Done,
                by: Actor::Human,
                note: Some("Index added.".into()),
                agent: None,
            },
            published("plan", 2, &[("1", "Queries")]),
            published("audit", 2, &[("F1", "Slow list"), ("F2", "Big images")]),
        ]);
        let read = |version| TaskState::document_as_published(&events, "audit", version);
        let first = read(1).unwrap();
        assert_eq!((first.title.as_str(), first.version), ("Pass 1", 1));
        assert_eq!(first.items.len(), 1);
        assert_eq!(first.items[0].title, "Slow query");
        assert_eq!(first.items[0].status, ItemStatus::Todo);
        let second = read(2).unwrap();
        assert_eq!(second.items.len(), 2);
        assert_eq!(second.items[0].title, "Slow list");
        assert_eq!(second.items[0].status, ItemStatus::Done);
        assert_eq!(read(3), None);
    }
}
