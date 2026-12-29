//! The logbook of a task: one card for each batch of work, oldest first, then the batch in progress.

use honeypot_client::ClientError;
use honeypot_client::facts::relative_to;
use honeypot_client::places::TaskPlace;
use honeypot_core::batch::{BatchId, BatchOutcome};
use honeypot_core::projection::{BatchEntry, ThreadItem};
use honeypot_core::{Actor, AgentRef, ExecutionStatus};
use honeypot_i18n::{tr, trf, trn};
use jiff::Timestamp;

use super::asked::{Asked, all_asked};
use super::one_line;
use super::page::{Page, listed, written_by};
use crate::board::{
    agent_line, agent_name, at_words, at_work, full_stop, is_working, maybe_more_at_work,
    span_words, tests_standing, tests_text, upper_first,
};
use crate::points::human_words;
use honeypot_core::same_question;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct LogbookView {
    pub cards: Vec<BatchCard>,
    /// `None`: nobody works.
    pub current: Option<CurrentBatch>,
    /// "3 older batches are not shown."
    pub more: Option<String>,
    /// Why the concierge writes nothing now. `None` when the person turned it off.
    pub unavailable: Option<String>,
    /// The short list of the batches, the one in progress last.
    pub index: Vec<IndexLine>,
}

impl LogbookView {
    /// No batch and nobody at work: the logbook has no place on the screen.
    pub fn is_empty(&self) -> bool {
        self.cards.is_empty() && self.current.is_none()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct BatchCard {
    pub batch: BatchId,
    pub number: u32,
    /// "Batch 3: run option A", the first request on one line.
    pub title: String,
    /// All the requests, whole: for a tooltip, or the screen reader.
    pub asked: Vec<String>,
    /// "42 min, ended at 10:24".
    pub when: String,
    /// "42 min", while the card is edited.
    pub took: String,
    /// Why it stopped before the end: a sentence.
    pub stopped: Option<String>,
    /// What the folded card says. `None` when nothing at all is known.
    pub folded: Option<Folded>,
    /// Open when the page opens: the latest one.
    pub open: bool,
    pub rows: Vec<CardRow>,
    /// "Written by the concierge", "Corrected by you, at 10:52", "Observed by HoneyPot".
    pub author: String,
    pub facts: Vec<BatchFact>,
    /// "The concierge writes this card…": a small spinner may turn.
    pub writing: Option<String>,
    pub tools: Tools,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Folded {
    pub text: String,
    /// Whose words `text` quotes.
    pub author: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Done,
    Left,
    /// Drawn stronger.
    Decide,
    Answered,
    Now,
    /// The words of an agent, for want of a text.
    Said,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CardRow {
    pub part: Part,
    /// Where to read the full message behind a quotation.
    pub source: Option<(AgentRef, Timestamp)>,
    /// "Done", "Left", "To decide", "Dev says".
    pub label: String,
    pub lines: Vec<RowLine>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RowLine {
    pub text: String,
    /// The answer given to `text`, drawn stronger after it.
    pub answer: Option<String>,
    /// "said at 10:44", after the answer.
    pub when: Option<String>,
}

impl RowLine {
    pub(crate) fn plain(text: &str) -> Self {
        Self {
            text: text.trim().to_owned(),
            ..Self::default()
        }
    }
}

/// Most files a card names.
const MAX_NAMED: usize = 4;

/// What a fact opens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Opens {
    /// The changes of the task, at this batch.
    BatchFiles(BatchId),
    TaskFiles,
    /// One file of a batch, as its agent named it: [`file_in`] says where it is.
    File(String),
    Document {
        name: String,
        version: u32,
    },
    /// Their numbers, as the human reads them.
    Points(Vec<u32>),
    /// The points followed in a document.
    Items {
        document: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BatchFact {
    pub text: String,
    /// `None`: only read, it is no link.
    pub opens: Option<Opens>,
    /// Tests: whether they passed.
    pub passed: Option<bool>,
}

impl BatchFact {
    pub(crate) fn new(text: String, opens: Option<Opens>) -> Self {
        Self {
            text,
            opens,
            passed: None,
        }
    }

    pub(crate) fn tests(text: String, passed: bool) -> Self {
        Self {
            passed: Some(passed),
            ..Self::new(text, None)
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tools {
    /// "Correct this card", or "Write this card" when it has no text.
    pub write: String,
    /// "Write it again". `None` while it is written, or when the concierge cannot.
    pub redo: Option<String>,
    /// Asked before writing it again: the text of the human would be lost.
    pub confirm_redo: Option<ConfirmRedo>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfirmRedo {
    /// "Writing it again will erase your correction."
    pub text: String,
    /// "Write it again".
    pub redo: String,
    /// "Keep mine".
    pub keep: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CurrentBatch {
    pub number: u32,
    /// "Batch 4 in progress, 6 min. Dev checks the screen reader."
    pub text: String,
    /// What was asked, on one line.
    pub asked: Option<String>,
    /// Somebody works, as far as HoneyPot knows now: the sign may turn.
    pub turns: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexLine {
    /// `None`: the batch in progress.
    pub batch: Option<BatchId>,
    /// "4. Screen reader".
    pub text: String,
    pub took: Option<String>,
}

pub fn logbook(page: &Page<'_>) -> LogbookView {
    let book = page.logbook;
    let current = current(page);
    let asked = all_asked(page);
    let last = book.entries.len().saturating_sub(1);
    let cards: Vec<BatchCard> = (book.entries.iter().enumerate())
        .map(|(at, entry)| card(page, entry, &asked, at == last))
        .collect();
    let mut index: Vec<IndexLine> = (book.entries.iter())
        .map(|entry| IndexLine {
            batch: Some(entry.batch.clone()),
            text: index_text(entry.number, first_request(&entry.asked)),
            took: Some(took(entry)),
        })
        .collect();
    index.extend(current.as_ref().map(|now| IndexLine {
        batch: None,
        text: index_text(now.number, now.asked.clone()),
        took: current_since(page).and_then(|at| span_words(at, page.cut.unwrap_or(page.now()))),
    }));
    let why = book.note_unavailable.as_ref().filter(|why| *why != "off");
    LogbookView {
        cards,
        current,
        more: (book.more > 0).then(|| trn("ui.logbook.more", book.more)),
        unavailable: why.map(|why| ClientError::ConciergeUnavailable(why.clone()).to_string()),
        index,
    }
}

fn first_request(asked: &[String]) -> Option<String> {
    let mut asked = asked.iter().map(|text| one_line(text));
    asked.find(|text| !text.is_empty())
}

fn index_text(number: u32, asked: Option<String>) -> String {
    match asked {
        Some(asked) => format!("{number}. {}", upper_first(&asked)),
        None => trf("ui.logbook.batch", &[("n", number.to_string())]),
    }
}

fn took(entry: &BatchEntry) -> String {
    span_words(entry.started_at, entry.ended_at).unwrap_or_else(|| tr("ui.logbook.brief"))
}

fn card(page: &Page<'_>, entry: &BatchEntry, asked: &[Asked], latest: bool) -> BatchCard {
    let interrupted = entry.outcome == BatchOutcome::Interrupted;
    let number = ("n", entry.number.to_string());
    let took = took(entry);
    let ended = match interrupted {
        true => "ui.logbook.stopped_at",
        false => "ui.logbook.ended_at",
    };
    let when = at_words(entry.ended_at, page.now());
    let writing = page.logbook.writing.contains(&entry.batch);
    let title = |name: &str| page.document(name).map(|d| d.title.clone());
    let mut facts = batch_facts(entry, title);
    name_files(&mut facts, &entry.facts.paths);
    BatchCard {
        batch: entry.batch.clone(),
        number: entry.number,
        title: match first_request(&entry.asked) {
            Some(asked) => trf("ui.logbook.title", &[number, ("asked", asked)]),
            None => trf("ui.logbook.batch", &[number]),
        },
        asked: entry.asked.clone(),
        when: trf(ended, &[("took", took.clone()), ("when", when)]),
        took,
        stopped: interrupted.then(|| why_stopped(page, entry, latest)),
        folded: folded(page, entry, &facts),
        open: latest,
        rows: rows(page, entry, asked, latest),
        author: match &entry.note {
            Some(note) => written_by(&note.by, note.at, page.now()),
            None => tr("ui.logbook.observed"),
        },
        facts,
        writing: writing.then(|| tr("ui.logbook.writing")),
        tools: tools(page, entry, writing),
    }
}

fn tools(page: &Page<'_>, entry: &BatchEntry, writing: bool) -> Tools {
    let can_redo = !writing && page.logbook.note_unavailable.is_none() && page.cut.is_none();
    let by_human = entry.note.as_ref().is_some_and(|n| n.by == Actor::Human);
    Tools {
        write: tr(match entry.note {
            Some(_) => "ui.logbook.correct",
            None => "ui.logbook.write",
        }),
        redo: can_redo.then(|| tr("ui.logbook.redo")),
        confirm_redo: (can_redo && by_human).then(|| ConfirmRedo {
            text: tr("ui.logbook.redo_erases"),
            redo: tr("ui.board.story.again"),
            keep: tr("ui.logbook.keep_mine"),
        }),
    }
}

/// The data say that it stopped, not why: the conversation knows how its run ended, the task
/// whether it waits for its quota.
fn why_stopped(page: &Page<'_>, entry: &BatchEntry, latest: bool) -> String {
    let run = entry.batch.execution();
    let mut entries = page.logbook.entries.iter();
    let next = entries.find(|e| e.started_at > entry.ended_at);
    let ended = page
        .thread
        .entries
        .iter()
        .find_map(|line| match &line.item {
            ThreadItem::RunEnded {
                execution,
                status,
                reason,
            } if *execution == run
                && line.ts >= entry.ended_at - jiff::SignedDuration::from_mins(1)
                && next.is_none_or(|next| line.ts < next.started_at) =>
            {
                Some((*status, reason.clone()))
            }
            _ => None,
        });
    let status = page.row.task.status.filter(|_| latest);
    let (status, reason) = match (ended, status) {
        (Some((status, reason)), _) => (Some(status), reason),
        (None, status) => (status, None),
    };
    let because = |why: String| trf("ui.logbook.stopped.because", &[("why", full_stop(&why))]);
    match (status, reason.map(|r| one_line(&r))) {
        // Its reason is for developers, in English.
        (Some(ExecutionStatus::Interrupted), _) => tr("ui.logbook.stopped.service"),
        (_, Some(reason)) if !reason.is_empty() => because(reason),
        (Some(ExecutionStatus::PausedQuota), _) => tr("ui.logbook.stopped.quota"),
        (Some(ExecutionStatus::Paused), _) => tr("ui.logbook.stopped.paused"),
        (Some(ExecutionStatus::Cancelled), _) => tr("ui.logbook.stopped.cancelled"),
        (Some(ExecutionStatus::Failed), _) => tr("ui.logbook.stopped.failed"),
        _ => tr("ui.logbook.stopped.unknown"),
    }
}

/// The first line of what was done, else a fact, else the words of the agent.
fn folded(page: &Page<'_>, entry: &BatchEntry, facts: &[BatchFact]) -> Option<Folded> {
    let plain = |text: String| Folded { text, author: None };
    let note = entry.note.as_ref().map(|n| &n.note);
    let written = note.and_then(|n| {
        n.done
            .iter()
            .map(|line| one_line(line))
            .find(|l| !l.is_empty())
    });
    if let Some(done) = written {
        return Some(plain(done));
    }
    // Files alone say little: the words of the agent come before them.
    let useful = facts
        .iter()
        .find(|fact| !matches!(fact.opens, Some(Opens::BatchFiles(_) | Opens::File(_))));
    if let Some(fact) = useful {
        return Some(plain(full_stop(&fact.text)));
    }
    if let Some(said) = entry
        .last_words
        .as_ref()
        .filter(|s| !s.text.trim().is_empty())
    {
        let text = trf("ui.glance.quote", &[("text", one_line(&said.text))]);
        let author = crate::board::quoted(said, false, page.now()).words;
        return Some(Folded {
            text,
            author: Some(author),
        });
    }
    facts.first().map(|fact| plain(full_stop(&fact.text)))
}

pub(crate) fn row(part: Part, key: &str, lines: Vec<RowLine>) -> Option<CardRow> {
    let lines: Vec<RowLine> = lines.into_iter().filter(|l| !l.text.is_empty()).collect();
    (!lines.is_empty()).then(|| CardRow {
        part,
        source: None,
        label: tr(key),
        lines,
    })
}

fn rows(page: &Page<'_>, entry: &BatchEntry, asked: &[Asked], latest: bool) -> Vec<CardRow> {
    let answered_line = |question: &Asked, text: &str| {
        let (answer, at) = question.answer.as_ref()?;
        Some(RowLine {
            text: text.trim().to_owned(),
            answer: Some(answer.clone()),
            when: Some(trf(
                "ui.logbook.said_when",
                &[("when", at_words(*at, page.now()))],
            )),
        })
    };
    let (mut decide, mut answered) = (Vec::new(), Vec::new());
    let mut put = |text: &str, question: Option<&Asked>| match question
        .and_then(|question| answered_line(question, text))
    {
        Some(line) => answered.push(line),
        None => decide.push(RowLine::plain(text)),
    };
    let Some(record) = &entry.note else {
        let during = |q: &&Asked| q.at >= entry.started_at && q.at <= entry.ended_at;
        for question in asked.iter().filter(during) {
            put(&question.text, Some(question));
        }
        let said = entry.last_words.as_ref();
        let said = said
            .filter(|said| !said.text.trim().is_empty())
            .map(|said| {
                let who = agent_name(said.label.as_deref(), &said.agent);
                let text = trf("ui.glance.quote", &[("text", said.text.trim().to_owned())]);
                CardRow {
                    part: Part::Said,
                    source: Some((
                        AgentRef {
                            execution: said.execution.clone(),
                            agent: said.agent.clone(),
                        },
                        said.at,
                    )),
                    label: trf("ui.logbook.part.said", &[("who", who)]),
                    lines: vec![RowLine::plain(&text)],
                }
            });
        return said
            .into_iter()
            .chain(row(Part::Decide, "ui.logbook.part.decide", decide))
            .chain(row(Part::Answered, "ui.logbook.part.answered", answered))
            .collect();
    };
    let note = &record.note;
    for text in &note.decide {
        put(text, asked.iter().find(|q| same_question(&q.text, text)));
    }
    let plain = |lines: &[String]| lines.iter().map(|l| RowLine::plain(l)).collect::<Vec<_>>();
    let mut left = plain(&note.left);
    if latest && page.is_over() && left.iter().all(|l| l.text.is_empty()) {
        left = vec![RowLine::plain(&tr("ui.logbook.nothing_left"))];
    }
    let now = note.now.iter().map(|now| RowLine::plain(now)).collect();
    [
        row(Part::Done, "ui.logbook.part.done", plain(&note.done)),
        row(Part::Left, "ui.logbook.part.left", left),
        row(Part::Decide, "ui.logbook.part.decide", decide),
        row(Part::Answered, "ui.logbook.part.answered", answered),
        // Of an older batch, it is no "now" any more.
        row(Part::Now, "ui.logbook.part.now", now).filter(|_| latest),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// After how many files, the names of the first ones. All of them are behind the count.
fn name_files(facts: &mut Vec<BatchFact>, paths: &[String]) {
    let count = (facts.iter()).position(|f| matches!(f.opens, Some(Opens::BatchFiles(_))));
    let Some(count) = count else { return };
    let named = paths.iter().take(MAX_NAMED).map(|path| {
        let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
        BatchFact::new(name.to_owned(), Some(Opens::File(path.clone())))
    });
    facts.splice(count + 1..count + 1, named);
}

/// The place of the task that holds a file an agent named, and its path there. `None`: out of
/// the task, or in several places without a sign of which one: the first one could be the file of
/// another repository.
pub fn file_in(places: &[TaskPlace], path: &str) -> Option<(String, String)> {
    let within = |place: &TaskPlace| {
        let inside = relative_to(path, &place.path);
        let known = inside != relative_to(path, "");
        known.then(|| (place.id.clone(), inside))
    };
    // A copy may be inside the folder of the project: the closest folder is the one.
    let found = places.iter().filter_map(within);
    if let Some(found) = found.min_by_key(|(_, inside)| inside.len()) {
        return Some(found);
    }
    let path = relative_to(path, "");
    if path.starts_with(['/', '~']) || path.contains(':') {
        return None;
    }
    let changed = |place: &&TaskPlace| {
        let git = place.git.as_ref();
        git.is_some_and(|git| git.files.iter().any(|file| file.path == path))
    };
    let place = match places {
        [alone] => Some(alone),
        _ => {
            let mut changed = places.iter().filter(changed);
            changed.next().filter(|_| changed.next().is_none())
        }
    };
    place.map(|place| (place.id.clone(), path))
}

/// `title`: the title of a document of the task, by its name.
pub(crate) fn batch_facts(
    entry: &BatchEntry,
    title: impl Fn(&str) -> Option<String>,
) -> Vec<BatchFact> {
    let known = &entry.facts;
    let files = known.files.filter(|f| f.count > 0).map(|files| {
        let key = match files.exact {
            true => "ui.logbook.fact.files",
            false => "ui.logbook.fact.files_least",
        };
        let opens = Opens::BatchFiles(entry.batch.clone());
        BatchFact::new(trn(key, files.count), Some(opens))
    });
    let tests = known.tests.as_ref().map(|tests| {
        let text = match tests.changes_since {
            0 => trf("ui.logbook.fact.tests", &[("tests", tests_text(tests))]),
            _ => tests_standing(tests, known.files),
        };
        BatchFact::tests(text, tests.passed)
    });
    let documents = known.documents.iter().map(|document| {
        let title = match document.title.trim() {
            "" => document.name.clone(),
            title => title.to_owned(),
        };
        let version = ("version", document.version.to_string());
        BatchFact::new(
            trf("ui.document.named_version", &[("title", title), version]),
            Some(Opens::Document {
                name: document.name.clone(),
                version: document.version,
            }),
        )
    });
    let numbers: Vec<String> = known.points.iter().map(u32::to_string).collect();
    let points = (!numbers.is_empty()).then(|| {
        let key = match numbers.len() {
            1 => "ui.logbook.fact.point",
            _ => "ui.logbook.fact.points",
        };
        BatchFact::new(
            trf(key, &[("numbers", listed(&numbers))]),
            Some(Opens::Points(known.points.clone())),
        )
    });
    let items = known.items.iter().filter(|items| items.count > 0);
    let items = items.map(|items| {
        let title = title(&items.document);
        let title = title.as_deref().map(str::trim);
        let title = title.filter(|t| !t.is_empty()).unwrap_or(&items.document);
        let count = trn("ui.logbook.fact.items", items.count);
        BatchFact::new(
            trf(
                "ui.logbook.fact.items_of",
                &[("count", count), ("title", title.to_owned())],
            ),
            Some(Opens::Items {
                document: items.document.clone(),
            }),
        )
    });
    files
        .into_iter()
        .chain(tests)
        .chain(documents)
        .chain(points)
        .chain(items)
        .collect()
}

// ------------------------------------------------------------ the batch in progress

/// The first thing that started work since the last batch ended.
fn current_since(page: &Page<'_>) -> Option<Timestamp> {
    current_start(page).map(|(at, _)| at)
}

fn current_start(page: &Page<'_>) -> Option<(Timestamp, Option<String>)> {
    let last = page.logbook.entries.last().map(|e| e.ended_at);
    let mut start: Option<Timestamp> = None;
    let mut asked = None;
    for entry in &page.thread.entries {
        let (at, text) = match &entry.item {
            ThreadItem::RunStarted { .. } => (entry.ts, None),
            ThreadItem::Message {
                from: Actor::Human,
                text,
                ..
            } => (entry.ts, Some(one_line(&human_words(text)))),
            ThreadItem::Question {
                answer: Some(answer),
                ..
            } => (answer.at, None),
            _ => continue,
        };
        if last.is_some_and(|last| at <= last) {
            continue;
        }
        start = Some(start.map_or(at, |known| known.min(at)));
        asked = asked.or(text.filter(|t| !t.is_empty()));
    }
    start.map(|at| (at, asked))
}

fn current(page: &Page<'_>) -> Option<CurrentBatch> {
    if !page.works() {
        return None;
    }
    let number = page.logbook.entries.last().map_or(1, |e| e.number + 1);
    let n = ("n", number.to_string());
    let (since, asked) = match current_start(page) {
        Some((at, asked)) => (Some(at), asked),
        None => (None, None),
    };
    if let Some(cut) = page.cut {
        let when = at_words(cut, page.now());
        return Some(CurrentBatch {
            number,
            text: full_stop(&trf("ui.logbook.current_cut", &[n, ("when", when)])),
            asked,
            turns: false,
        });
    }
    let took = since.and_then(|at| span_words(at, page.now()));
    let start = match took {
        Some(took) => trf("ui.logbook.current_for", &[n, ("took", took)]),
        None => trf("ui.logbook.current", &[n]),
    };
    let agents = page.row.task.glance.agents.iter();
    let working: Vec<_> = agents.filter(|a| is_working(a)).collect();
    let does = match working.as_slice() {
        [alone] => agent_line(alone, page.row, page.scene).text,
        _ if maybe_more_at_work(&page.row.task) => {
            trn("ui.board.say.agents_least", at_work(&page.row.task))
        }
        _ => trn("ui.board.say.agents", at_work(&page.row.task)),
    };
    Some(CurrentBatch {
        number,
        text: format!("{} {}", full_stop(&start), full_stop(&does)),
        asked,
        turns: true,
    })
}
