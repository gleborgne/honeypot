//! The document list in the task summary.
use honeypot_client::board::{DocumentName, DocumentSummary};
use honeypot_core::DocumentKind;
use std::collections::BTreeMap;

pub struct DocumentGroup<'a> {
    pub label_key: &'static str,
    pub documents: Vec<&'a DocumentName>,
}

pub fn document_groups<'a>(
    names: &'a [DocumentName],
    details: &[DocumentSummary],
) -> Vec<DocumentGroup<'a>> {
    use DocumentKind::*;
    let kinds: BTreeMap<_, _> = details.iter().map(|d| (d.name.as_str(), d.kind)).collect();
    let mut groups = BTreeMap::<_, Vec<_>>::new();
    for doc in names {
        // Keep links available while the thread catches up with the board.
        let kind = kinds
            .get(doc.name.as_str())
            .copied()
            .unwrap_or_else(|| if doc.report.is_some() { Report } else { Other });
        groups.entry(kind).or_default().push(doc);
    }
    [
        (Report, "ui.thread.groups.reports"),
        (Plan, "ui.thread.groups.plans"),
        (Audit, "ui.thread.groups.audits"),
        (Other, "ui.thread.groups.other"),
    ]
    .into_iter()
    .filter_map(|(kind, label_key)| {
        let mut documents = groups.remove(&kind)?;
        documents.sort_by_key(|doc| std::cmp::Reverse(doc.published_at));
        Some(DocumentGroup {
            label_key,
            documents,
        })
    })
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::tests::sample::ago;
    use crate::thread::sample::document;

    #[test]
    fn groups_use_published_types_and_keep_unclassified_links() {
        let entry = |name: &str, minutes| DocumentName {
            name: name.into(),
            title: "Same title".into(),
            version: 2,
            published_at: Some(ago(minutes)),
            execution: None,
            conclusion: String::new(),
            report: None,
        };
        let names = [
            entry("old", 30),
            entry("unknown", 5),
            entry("plan", 20),
            entry("new", 10),
        ];
        let mut details = names
            .iter()
            .map(|d| document(&d.name, &d.title, 2))
            .collect::<Vec<_>>();
        details[0].kind = DocumentKind::Audit;
        details[3].kind = DocumentKind::Audit;
        details.remove(1);
        let groups = document_groups(&names, &details);
        assert_eq!(groups.len(), 3);
        assert_eq!(groups[0].documents, [&names[2]]);
        assert_eq!(groups[1].documents, [&names[3], &names[0]]);
        assert_eq!(groups[2].documents, [&names[1]]);
        assert!(document_groups(&[], &details).is_empty());
    }
}
