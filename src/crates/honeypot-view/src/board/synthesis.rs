//! A task's reading order. References always belong to this task and name a specific version.
use honeypot_client::{
    Decision,
    board::{BoardTask, DocumentName},
};
use honeypot_core::ExecutionId;
use honeypot_i18n::tr;
use serde::Serialize;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Block {
    pub id: String,
    pub title: String,
    pub markdown: String,
    pub document: String,
    pub item: Option<String>,
    pub version: Option<u32>,
    pub previous: bool,
}

fn matches_run(doc: &DocumentName, run: Option<&ExecutionId>) -> bool {
    doc.execution.as_ref().zip(run).is_none_or(|(a, b)| a == b)
}

fn words(doc: &DocumentName) -> &str {
    doc.report
        .as_ref()
        .map(|r| r.summary.as_str())
        .unwrap_or(&doc.conclusion)
        .trim()
}

pub fn result<'a>(task: &'a BoardTask, decision: Option<&Decision>) -> Option<&'a DocumentName> {
    let run = decision
        .map(|d| &d.execution)
        .or(task.latest_execution.as_ref());
    task.document_names
        .iter()
        .filter(|d| matches_run(d, run) && !words(d).is_empty())
        .max_by_key(|d| (d.execution.is_some(), d.report.is_some(), d.published_at))
}

fn editors<'a>(
    task: &'a BoardTask,
    decision: Option<&Decision>,
) -> impl Iterator<Item = &'a honeypot_core::edition::Entry> {
    let run = decision
        .map(|d| d.execution.clone())
        .or_else(|| task.latest_execution.clone());
    task.edition.blocks.iter().filter(move |entry| {
        entry.block.refs.iter().all(|key| {
            let Some((name, v, _)) = honeypot_core::edition::reference(key) else {
                return false;
            };
            task.document_names
                .iter()
                .any(|d| d.name == name && d.version == v && matches_run(d, run.as_ref()))
        })
    })
}

pub(super) fn editorial<'a>(task: &'a BoardTask, decision: Option<&Decision>) -> Option<&'a str> {
    let entry = editors(task, decision).next()?;
    (entry.block.kind == honeypot_core::edition::Kind::Conclusion)
        .then_some(entry.block.markdown.as_str())
}

pub fn review(task: &BoardTask, decision: &Decision) -> String {
    if let Some(text) = editorial(task, Some(decision)) {
        return crate::thread::one_line(text);
    }
    result(task, Some(decision))
        .map(|d| crate::thread::one_line(words(d)))
        .or_else(|| {
            super::last_result(&task.glance)
                .filter(|_| task.latest_execution.as_ref() == Some(&decision.execution))
                .map(|(_, say)| say.text)
        })
        .unwrap_or_else(|| tr("ui.board.say.result"))
}

pub fn sources(task: &BoardTask, decision: Option<&Decision>) -> Vec<Block> {
    let run = decision
        .map(|d| &d.execution)
        .or(task.latest_execution.as_ref());
    let mut docs = task.document_names.iter().collect::<Vec<_>>();
    docs.sort_by_key(|d| {
        std::cmp::Reverse((
            matches_run(d, run),
            !words(d).is_empty(),
            d.execution.is_some(),
            d.report.is_some(),
            d.published_at,
        ))
    });
    let make = |d: &DocumentName, item: Option<&str>, id: String, markdown: &str| Block {
        id,
        title: d.title.clone(),
        markdown: markdown.to_owned(),
        document: d.name.clone(),
        version: (d.version > 0).then_some(d.version),
        previous: !matches_run(d, run),
        item: item.map(str::to_owned),
    };
    let mut sources = Vec::new();
    for entry in editors(task, decision) {
        for (i, key) in entry.block.refs.iter().enumerate() {
            let Some((name, _, item)) = honeypot_core::edition::reference(key) else {
                continue;
            };
            let Some(doc) = docs.iter().find(|d| d.name == name) else {
                continue;
            };
            let text = if i == 0 && !entry.block.markdown.is_empty() {
                &entry.block.markdown
            } else {
                words(doc)
            };
            sources.push(make(doc, item, format!("editor/{}/{i}", entry.id), text));
        }
    }
    for doc in docs {
        if !sources.iter().any(|s| s.document == doc.name) {
            sources.push(make(
                doc,
                None,
                format!("document/{}", doc.name),
                words(doc),
            ));
        }
    }
    sources
}

/// Urgent facts never depend on which source is being read.
pub fn warning(row: &super::Row) -> Option<String> {
    let task = &row.task;
    let tests = task.glance.tests.as_ref().filter(|t| t.changes_since > 0);
    if let Some(tests) = tests {
        return Some(format!(
            "{} · {}",
            tr("ui.board.outdated"),
            super::tests_standing(tests, task.glance.files)
        ));
    }
    let report = result(task, row.decision.as_ref())?.report.as_ref()?;
    crate::thread::report_changed(report.changes_since)
        .map(|s| format!("{s} {}", tr("ui.board.since_report")))
}

pub fn parallel(row: &super::Row) -> Option<String> {
    (row.decision.is_some() && super::at_work(&row.task) > 0).then(|| {
        let text = tr("ui.board.parallel");
        row.task
            .glance
            .plans
            .iter()
            .find_map(|p| p.current.as_ref())
            .map_or(text.clone(), |plan| format!("{text} · {plan}"))
    })
}
