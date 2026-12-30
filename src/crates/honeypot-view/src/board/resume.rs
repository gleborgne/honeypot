//! A task opening and a document read never acknowledge the summary.
use super::{
    Row,
    results::{fact_text, tests_standing},
};
use honeypot_core::Visit;
use honeypot_core::projection::FactKind;
use jiff::Timestamp;

#[derive(Clone, Debug)]
pub struct Resume {
    pub through: Timestamp,
    pub changes: Vec<String>,
}

pub fn baseline(row: &Row, visit: Option<&Visit>) -> Option<Timestamp> {
    visit?.summaries.get(&row.task.id).copied()
}

/// Recompute from the frozen baseline while the panel stays visible. Only acknowledge
/// the first snapshot, so work arriving mid-read is still new on the next visit.
pub fn resume(row: &Row, since: Option<Timestamp>) -> Resume {
    let task = &row.task;
    let glance = &task.glance;
    let mut news = Vec::new();
    if let Some(entry) = &task.recap {
        let at = entry.noted_at.unwrap_or(entry.ended_at);
        if let Some(text) = entry.note.done.first().or(entry.note.now.as_ref()) {
            news.push((at, text.clone()));
        }
    }
    for doc in &task.document_names {
        if let Some(at) = doc.published_at {
            let title = if doc.title.is_empty() {
                &doc.name
            } else {
                &doc.title
            };
            news.push((at, format!("{title} · v{}", doc.version)));
        }
    }
    if let Some(test) = &glance.tests {
        news.push((test.at, tests_standing(test, glance.files)));
    }
    for fact in &glance.facts {
        match &fact.kind {
            FactKind::PointDone { text, .. } => {
                if let Some(label) = fact_text(&fact.kind) {
                    news.push((fact.at, format!("{label} · {text}")));
                }
            }
            FactKind::StepDone { text } if !text.is_empty() => news.push((fact.at, text.clone())),
            _ => {}
        }
    }
    news.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
    let through = news.first().map_or(task.created_at, |(at, _)| *at);
    let mut changes = Vec::new();
    for (at, text) in news {
        if !since.is_some_and(|mark| at > mark) {
            break;
        }
        if !changes.contains(&text) {
            changes.push(text);
        }
        if changes.len() == 2 {
            break;
        }
    }
    Resume { through, changes }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::tests::sample::*;
    #[test]
    fn only_the_first_exposed_revision_is_seen_on_the_other_device() {
        let mut one = One::running();
        let mut visit = Visit::starting(ago(60));
        let id = one.task.id.clone();
        let read = |one: &One, v: &Visit| one.on(|row, _| resume(row, baseline(row, Some(v))));
        let first = read(&one, &visit);
        assert!(first.changes.is_empty());
        visit.summary_seen(id.clone(), first.through);
        one.glance().tests = Some(failed(1, 8, 8));
        visit.opened.insert(id.clone(), ago(1));
        assert!(one.on(|row, scene| super::super::is_new(row, scene, Some(&visit))));
        let opened = read(&one, &visit);
        assert_eq!(opened.changes.len(), 1);
        one.glance().tests = Some(passed(8, 4));
        visit.summary_seen(id.clone(), opened.through);
        let phone = read(&one, &visit);
        assert_eq!(phone.changes.len(), 1);
        assert_ne!(opened.changes, phone.changes);
        visit.summary_seen(id, phone.through);
        assert!(read(&one, &visit).changes.is_empty());
    }
}
