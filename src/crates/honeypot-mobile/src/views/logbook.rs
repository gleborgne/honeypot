//! What a task did and what it asks: its standing, its questions, its batches, its result.

use honeypot_client::board::{DocumentSummary, RunAgents, TaskThread};
use honeypot_client::logbook::Logbook;
use honeypot_client::results::TaskQuestion;
use honeypot_client::{ClientError, ClientResult};
use honeypot_core::TaskId;
use honeypot_core::projection::ResultTarget;
use honeypot_view::board::Row;
use honeypot_view::documents::QuestionCard;
use honeypot_view::thread::{
    self as model, BatchCard, BatchFact, Depth, LogbookView, Opens, Page, Report, StandingText,
    Wait, Waits,
};

use super::board::Read;
use super::glance::mood_view;
use super::links::document_text;
use crate::caller::{Pc, is_name};
use crate::dto::{
    AnsweredView, BatchLineView, BatchRowView, BatchView, CurrentBatchView, DocumentLink,
    DocumentPlace, ErasesView, FactKind, FactView, LatestReportView, LogbookPage, QuestionChoice,
    QuestionView, RedoView, ReportView, StandingView,
};
use crate::paths::without_folders;
use crate::refusal::{Answer, Refusal};

/// What an older service does not know is left out; a service that is not there is told.
pub(super) fn or_nothing<T: Default>(read: ClientResult<T>) -> Answer<T> {
    match read {
        Ok(read) => Ok(read),
        Err(
            error
            @ (ClientError::Unavailable(_) | ClientError::Unauthorized | ClientError::Loading),
        ) => Err(error.into()),
        Err(ClientError::NotFound(_)) => Ok(T::default()),
        Err(error) => {
            tracing::warn!(%error, "a part of a task is left out");
            Ok(T::default())
        }
    }
}

/// Everything the page of one task is made from.
pub(super) struct Known {
    read: Read,
    logbook: Logbook,
    pub thread: TaskThread,
    pub runs: Vec<RunAgents>,
    pub documents: Vec<DocumentSummary>,
    pub questions: Vec<TaskQuestion>,
}

impl Known {
    pub fn of(pc: &Pc<'_>, id: &TaskId) -> Answer<Self> {
        let read = Read::of(pc)?;
        if !read.knows(id) {
            return Err(Refusal::not_found());
        }
        Ok(Self {
            read,
            logbook: or_nothing(pc.logbook(id))?,
            thread: pc.thread(id)?,
            runs: or_nothing(pc.task_agents(id))?,
            documents: or_nothing(pc.documents(id))?,
            questions: or_nothing(pc.task_questions(id))?,
        })
    }

    /// Gives `work` the page and what waits for the human on it.
    pub fn page<T>(
        &self,
        pc: &Pc<'_>,
        id: &TaskId,
        work: impl FnOnce(&Page<'_>, &Waits) -> Answer<T>,
    ) -> Answer<T> {
        let scene = self.read.scene(pc);
        let board = scene.board(None);
        let row: &Row = board.find(id).ok_or_else(Refusal::not_found)?;
        let page = Page {
            row,
            scene: &scene,
            logbook: &self.logbook,
            thread: &self.thread,
            runs: &self.runs,
            documents: &self.documents,
            questions: &self.questions,
            // The page of the phone tells a cut itself.
            cut: None,
        };
        let blocks = model::blocks(&self.thread, &self.runs, pc.now);
        let talk = model::home_talk(blocks, scene.inbox, id);
        let waits = model::waits(&page, &talk);
        work(&page, &waits)
    }

    pub fn names(&self) -> Vec<&str> {
        self.documents.iter().map(|d| d.name.as_str()).collect()
    }

    /// An agent has worked on the task: it can be asked.
    pub fn has_agents(&self) -> bool {
        self.runs.iter().any(|run| !run.agents.is_empty())
    }
}

/// The questions of the documents, the most pressing first.
pub(super) fn questions(waits: &Waits) -> impl Iterator<Item = &QuestionCard> {
    waits.list.iter().filter_map(|wait| match wait {
        Wait::Question(card) => Some(card),
        Wait::Card(_) => None,
    })
}

pub(super) fn question_view(card: &QuestionCard) -> QuestionView {
    QuestionView {
        document: card.document.clone(),
        id: card.id.clone(),
        mark: card.mark.clone(),
        title: card.head.title.clone(),
        detail: card.head.detail.clone(),
        mood: mood_view(card.head.mood),
        text: card.text.clone(),
        why: card.why.clone(),
        asked: card.asked.clone(),
        choices: (card.choices.iter())
            .map(|choice| QuestionChoice {
                id: choice.id.clone(),
                label: choice.label.clone(),
                recommended: choice.recommended.clone(),
            })
            .collect(),
        answered: card.answered.as_ref().map(|given| AnsweredView {
            text: given.text.clone(),
            note: given.note.clone(),
            change: given.change.clone(),
            kept: given.kept,
        }),
    }
}

/// `tests`: a fact that opens nothing is about the tests, and `passed` is how they went.
fn fact_view(fact: &BatchFact, tests: bool, passed: bool) -> FactView {
    let mut view = FactView {
        kind: FactKind::Plain,
        text: without_folders(&fact.text),
        changes: false,
        document: None,
    };
    let mut place = |name: &String, version| {
        view.document = is_name(name).then(|| DocumentPlace {
            name: name.clone(),
            version,
        });
    };
    view.kind = match &fact.opens {
        // The phone has the changes of a run, not those of one batch: only words.
        Some(Opens::BatchFiles(_) | Opens::File(_)) => FactKind::Files,
        Some(Opens::TaskFiles) => {
            view.changes = true;
            FactKind::Files
        }
        Some(Opens::Document { name, version }) => {
            place(name, Some(*version));
            FactKind::Document
        }
        Some(Opens::Items { document }) => {
            place(document, None);
            FactKind::Points
        }
        Some(Opens::Points(_)) => FactKind::Points,
        None if tests && passed => FactKind::TestsPassed,
        None if tests => FactKind::TestsFailed,
        None => FactKind::Plain,
    };
    view
}

pub(super) fn standing_view(
    pc: &Pc<'_>,
    page: &Page<'_>,
    names: &[&str],
) -> Answer<Option<StandingView>> {
    let Some(standing) = model::standing(page) else {
        return Ok(None);
    };
    let id = &page.row.task.id;
    let passed = (page.row.task.glance.tests.as_ref()).is_some_and(|tests| tests.passed);
    let (text, document) = match standing.text {
        StandingText::Plain(text) | StandingText::Quote(text) => (without_folders(&text), None),
        StandingText::Document { name, open } => {
            let text = or_nothing(pc.document(id, &name).map(|detail| detail.text))?;
            (
                document_text(id, &name, names, model::without_title(&text)),
                is_name(&name).then_some(DocumentLink { name, title: open }),
            )
        }
    };
    Ok(Some(StandingView {
        title: standing.title,
        when: standing.when,
        text,
        document,
        author: standing.author,
        facts: (standing.facts.iter())
            .map(|fact| fact_view(fact, true, passed))
            .collect(),
        before: standing.before.map(|before| without_folders(&before)),
    }))
}

/// `None`: no agent wrote one.
pub(super) fn latest_report(pc: &Pc<'_>, page: &Page<'_>) -> Answer<Option<LatestReportView>> {
    let task = &page.row.task;
    let Some(document) = model::summary_document(page.documents) else {
        return Ok(None);
    };
    if !is_name(&document.name) {
        return Ok(None);
    }
    let text = or_nothing(pc.document(&task.id, &document.name).map(|d| Some(d.text)))?;
    let Some(report) = model::report_card(page.documents, |_| text, pc.now) else {
        return Ok(None);
    };
    let offer = model::report_offer(task, page.row.decision.as_ref());
    let reading = honeypot_view::board::synthesis::reading(task, page.row.decision.as_ref())
        .filter(|doc| doc.name == report.document && doc.version == document.version);
    Ok(Some(LatestReportView {
        document: report.document,
        title: report.title,
        when: report.when,
        unread: report.unread,
        text: reading
            .and(page.row.decision.as_ref())
            .map(|decision| honeypot_view::board::synthesis::review(task, decision))
            .or(report.text)
            .map(|text| without_folders(&text)),
        attention: report.attention.map(|words| without_folders(&words)),
        changed: report.changed,
        first: offer.is_some_and(|offer| offer.first && offer.document == document.name)
            && page.row.more == 0,
    }))
}

/// `None`: nothing was ever asked of an agent here.
pub(super) fn logbook_view(page: &Page<'_>) -> Option<LogbookPage> {
    let logbook: LogbookView = model::logbook(page);
    if logbook.is_empty() {
        return None;
    }
    Some(LogbookPage {
        current: logbook.current.map(|current| CurrentBatchView {
            text: without_folders(&current.text),
            asked: current.asked,
            turns: current.turns,
        }),
        batches: (logbook.cards.into_iter().rev())
            .map(|card| batch_view(card, page))
            .collect(),
        more: logbook.more,
        unavailable: logbook.unavailable,
    })
}

fn batch_view(card: BatchCard, page: &Page<'_>) -> BatchView {
    let entry = page.logbook.entries.iter().find(|e| e.batch == card.batch);
    let tests = entry.and_then(|entry| entry.facts.tests.as_ref());
    let passed = tests.is_some_and(|tests| tests.passed);
    BatchView {
        id: card.batch.as_str().to_owned(),
        number: card.number,
        title: card.title,
        when: card.when,
        took: card.took,
        stopped: card.stopped,
        folded: card.folded.map(|folded| without_folders(&folded.text)),
        open: card.open,
        rows: (card.rows.into_iter())
            .map(|row| BatchRowView {
                label: row.label,
                lines: (row.lines.into_iter())
                    .map(|line| BatchLineView {
                        text: without_folders(&line.text),
                        answer: line.answer,
                        when: line.when,
                    })
                    .collect(),
            })
            .collect(),
        author: card.author,
        // The phone has no page for a file: the count is enough.
        facts: (card.facts.iter())
            .filter(|fact| !matches!(fact.opens, Some(Opens::File(_))))
            .map(|fact| fact_view(fact, true, passed))
            .collect(),
        writing: card.writing,
        write: card.tools.write,
        redo: card.tools.redo.map(|title| RedoView {
            title,
            erases: card.tools.confirm_redo.map(|asks| ErasesView {
                text: asks.text,
                redo: asks.redo,
                keep: asks.keep,
            }),
        }),
    }
}

/// `None`: nothing was produced, or the service is older.
pub(super) fn report_view(pc: &Pc<'_>, target: &ResultTarget) -> Answer<Option<ReportView>> {
    let Some(result) = or_nothing(pc.result(target).map(Some))? else {
        return Ok(None);
    };
    let Some(report): Option<Report> = model::report(&result, Depth::Review, pc.now) else {
        return Ok(None);
    };
    let tests = result.facts.tests.as_ref();
    // "No file changed" opens nothing either, and comes before the tests.
    let mut no_file = result.facts.files.is_some_and(|files| files.count == 0);
    let passed = tests.is_some_and(|tests| tests.passed);
    let checkpoint = report.failed.as_ref().and_then(|f| f.checkpoint.clone());
    Ok(Some(ReportView {
        title: without_folders(&report.title),
        text: report.text.map(|text| without_folders(&text)),
        author: report.author,
        facts: (report.facts.iter())
            .map(|fact| {
                let of_files = fact.opens.is_none() && std::mem::take(&mut no_file);
                fact_view(fact, !of_files, passed)
            })
            .collect(),
        failed: report.failed.is_some(),
        notes: [checkpoint, report.stale, report.questions, report.orphans]
            .into_iter()
            .flatten()
            .map(|note| without_folders(&note))
            .collect(),
        document: match report.opens {
            Some(Opens::Document { name, version }) => is_name(&name).then_some(DocumentPlace {
                name,
                version: Some(version),
            }),
            _ => None,
        },
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use honeypot_client::DecisionBody;
    use honeypot_client::mock::MockClient;
    use honeypot_core::answered::DeviceRef;

    #[test]
    fn a_question_of_the_document_and_of_the_conversation_is_one_card() {
        let client = MockClient::new();
        let free = || Ok(());
        let device = DeviceRef {
            id: "d".into(),
            name: "Phone".into(),
        };
        let pc = Pc::new(&client, &free, device);
        let inbox = pc.inbox().expect("inbox");
        let (task, request, text) = (inbox.iter())
            .find_map(|decision| match &decision.body {
                DecisionBody::Question { text, .. } if decision.task.as_str() == "t-csv" => {
                    Some((&decision.task, &decision.id, text))
                }
                _ => None,
            })
            .expect("a question of the conversation");
        let mut known = Known::of(&pc, task).expect("known");
        assert!(known.questions.is_empty());
        let mut other = pc.task_questions(&"t-schema".into()).expect("questions");
        other[0].asked.question.text = text.lines().next().expect("a line").to_owned();
        known.questions = other;
        let card = known.page(&pc, task, |_, waits| {
            let cards: Vec<_> = questions(waits).cloned().collect();
            Ok((cards, waits.list.len()))
        });
        let (cards, all) = card.expect("a page");
        assert_eq!((cards.len(), all), (1, 1));
        assert_eq!(cards[0].request.as_ref(), Some(request));
    }

    #[test]
    fn a_service_that_does_not_answer_is_not_taken_for_an_older_one() {
        let older: ClientResult<Vec<u32>> = Err(ClientError::NotFound("route".into()));
        assert_eq!(or_nothing(older).expect("nothing"), Vec::<u32>::new());
        let down: ClientResult<Vec<u32>> = Err(ClientError::Unavailable("closed".into()));
        assert_eq!(or_nothing(down).expect_err("told").code, "service_down");
    }
}
