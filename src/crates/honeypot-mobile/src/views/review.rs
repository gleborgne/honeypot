//! The guided review: what its screens show. Every word, order and right is
//! `honeypot_view::review`; this only reads what it needs and gives it a shape a page can draw.
//! What it changes is in `review_writes`.

use std::collections::BTreeMap;

use axum::http::StatusCode;
use honeypot_client::board::BoardTask;
use honeypot_client::{ClientError, Decision, DecisionBody, DiffData, DiffFile, VerdictView};
use honeypot_core::review_guide::{RequestState, ReviewGuide};
use honeypot_core::{FileClass, OpenChoice, RequestId, ReviewDraft, TaskId};
use honeypot_view::points::{Picture, PointGesture};
use honeypot_view::review::{
    self as model, Answering, CodeBlock, CriterionRow, Reads, RequestRow, Review, Selected, Writing,
};
use honeypot_view::style::BtnKind;
use jiff::Timestamp;

use super::links::document_text;
use super::point_pictures as pictures;
use super::waiting_code::WaitingCode;
use super::{board, points, request, task};
use crate::caller::Pc;
use crate::dto::*;
use crate::paths::without_folders;
use crate::refusal::{Answer, Refusal};

/// All that the words of a review are made from, read once.
pub(super) struct Read {
    pub decision: Decision,
    pub guide: ReviewGuide,
    pub task: BoardTask,
    pub code: WaitingCode,
    pub draft: ReviewDraft,
    verdict: Option<VerdictView>,
    documents: BTreeMap<String, u32>,
}

impl Read {
    /// 404 `no_guide` when this request is not a review that can be read request by request.
    pub fn of(pc: &Pc<'_>, id: &RequestId) -> Answer<Self> {
        let decision = request::find(pc, id)?;
        let DecisionBody::DiffReview { verdict, .. } = &decision.body else {
            return Err(Refusal::not_found());
        };
        // The revision first: a change made in between is refused rather than missed.
        let mut code = WaitingCode::of(pc, &decision)?;
        code.read_diff(pc, &decision.execution)?;
        let guide = pc.review_guide(&decision.execution, Some(id))?;
        let verdict = verdict.clone().or_else(|| {
            let whole = pc.review(&decision.task).ok()?;
            whole
                .verdict
                .filter(|_| whole.execution == decision.execution)
        });
        Ok(Self {
            task: pc.board_task(&decision.task)?,
            draft: pc.review_draft(&decision.task)?,
            guide,
            code,
            verdict,
            documents: model::known_documents(None, pc.documents(&decision.task))?,
            decision,
        })
    }

    pub fn writing(&self) -> Writing {
        Writing::open(&self.guide, self.draft.clone())
    }

    pub fn review<'a>(&'a self, writing: &'a Writing, now: Timestamp) -> Review<'a> {
        Review {
            guide: &self.guide,
            task: &self.task,
            writing,
            code: Some(self.code.code()),
            verdict: self.verdict.as_ref(),
            documents: &self.documents,
            // Going back to a checkpoint stays on the PC.
            rollback: false,
            narrow: true,
            now,
        }
    }

    /// A text of an agent or of the human, without what only means something on the PC.
    fn safe(&self, text: &str) -> String {
        let names: Vec<&str> = (self.task.document_names.iter())
            .map(|document| document.name.as_str())
            .collect();
        without_folders(&document_text(&self.task.id, "", &names, text))
    }
}

/// Whether this review has something to go through: else the phone shows it as one request.
pub(super) fn has_guide(pc: &Pc<'_>, decision: &Decision) -> bool {
    pc.review_guide(&decision.execution, Some(&decision.id))
        .is_ok_and(|guide| {
            !guide.requests.is_empty() || guide.batch.is_some() || !guide.rest.is_empty()
        })
}

pub(crate) fn view(pc: &Pc<'_>, id: &RequestId) -> Answer<GuidedView> {
    let read = Read::of(pc, id)?;
    let row = board::row_of(pc, &read.decision.task)?;
    let card = board::card(pc, &read.decision, row.as_ref())
        .ok_or_else(|| request::unknown_or_answered(pc, id))?;
    let writing = read.writing();
    let review = read.review(&writing, pc.now);
    let column = model::column(&review);
    let choices = request::choices(pc, &read.decision, &read.code);
    let confirm = |kind| {
        let choice = choices.iter().find(|choice| choice.kind == kind);
        choice.and_then(|choice| choice.confirm.clone())
    };
    let blocked = |kind| read.code.forbids(kind);

    let shown = column.requests.iter().flat_map(|list| {
        let folded = list.folded.iter().flat_map(|folded| &folded.rows);
        list.rows.iter().chain(folded)
    });
    let pages = shown
        .map(|row| page(&read, &writing, row.point, pc.now))
        .collect::<Answer<Vec<_>>>()?;
    let parts = (column.rest.iter())
        .flat_map(|rest| &rest.rows)
        .filter_map(|row| {
            let mut writing = writing.clone();
            writing.select(Selected::Code(row.class));
            let code = model::code(&read.review(&writing, pc.now))?;
            Some(GuidedPart {
                class: class(row.class),
                code: code_view(&read, code),
            })
        })
        .collect();

    let held = blocked(AnswerKind::RequestChanges).map(WaitingCode::why);
    let unreadable = (read.code.is_unreadable()).then(|| WaitingCode::why("diff_unavailable"));
    Ok(GuidedView {
        card,
        subtitle: column.subtitle,
        batch: column.batch.map(|batch| GuidedBatch {
            title: batch.title,
            took: batch.took,
            text: batch.text.iter().map(|line| read.safe(line)).collect(),
            author: batch.author,
            rows: (batch.rows.into_iter())
                .map(|row| GuidedRows {
                    label: row.label,
                    lines: (row.lines.into_iter())
                        .map(|line| {
                            let parts = [Some(line.text), line.answer, line.when];
                            let line: Vec<String> = parts.into_iter().flatten().collect();
                            read.safe(&line.join(" "))
                        })
                        .collect(),
                })
                .collect(),
            facts: (batch.facts.into_iter())
                .map(|fact| GuidedFact {
                    text: without_folders(&fact.text),
                    passed: fact.passed,
                })
                .collect(),
            reviewer: batch.reviewer.map(|reviewer| GuidedReviewer {
                text: read.safe(&reviewer.text),
                good: reviewer.good,
            }),
        }),
        requests: column.requests.map(|list| GuidedRequests {
            title: list.title,
            count: list.count,
            rows: list.rows.into_iter().map(row_view).collect(),
            folded: list.folded.map(|folded| GuidedFolded {
                text: folded.text,
                rows: folded.rows.into_iter().map(row_view).collect(),
            }),
        }),
        rest: column.rest.map(|rest| GuidedRest {
            title: rest.title,
            count: rest.count,
            parts: rest.parts,
            rows: (rest.rows.into_iter())
                .map(|row| GuidedRestRow {
                    class: class(row.class),
                    label: row.label,
                    count: row.count,
                    by_hand: row.by_hand,
                })
                .collect(),
            note: rest.note,
        }),
        criteria: column.criteria.map(|list| GuidedCriteria {
            title: list.title,
            count: list.count,
            rows: list.rows.into_iter().map(|c| criterion(&read, c)).collect(),
        }),
        pages,
        parts,
        whole: honeypot_i18n::tr("ui.guided.scope.all"),
        foot: foot(&review),
        corrections: corrections(&read, &writing, pc.now),
        open: open_view(&review),
        draft: GuidedDraft {
            message: read.draft.message.clone(),
            revision: revision(read.draft.revision),
        },
        seen: read.code.revision(),
        documents: read.documents.clone(),
        held,
        unreadable,
        confirm_approve: confirm(AnswerKind::Approve),
        confirm_changes: confirm(AnswerKind::RequestChanges),
    })
}

pub(super) fn revision(revision: u64) -> u32 {
    u32::try_from(revision).unwrap_or(u32::MAX)
}

fn number(point: u64) -> u32 {
    u32::try_from(point).unwrap_or(u32::MAX)
}

fn class(class: FileClass) -> GuidedClass {
    match class {
        FileClass::Core => GuidedClass::Core,
        FileClass::Tests => GuidedClass::Tests,
        FileClass::Generated => GuidedClass::Generated,
    }
}

fn state(state: RequestState) -> GuidedState {
    match state {
        RequestState::ToCheck => GuidedState::ToCheck,
        RequestState::Good => GuidedState::Good,
        RequestState::Redo => GuidedState::Redo,
        RequestState::ToResume => GuidedState::ToResume,
        RequestState::Unchanged => GuidedState::Unchanged,
    }
}

fn row_view(row: RequestRow) -> GuidedRow {
    GuidedRow {
        point: number(row.point),
        number: row.number,
        title: without_folders(&row.title),
        state: state(row.state),
        word: row.word,
        moved: row.moved,
    }
}

fn criterion(read: &Read, row: CriterionRow) -> GuidedCriterion {
    let (points, open) = match row.points {
        Some((text, ids)) => {
            // Only a request of this review has a screen.
            let requests = &read.guide.requests;
            let there = |id: &u64| requests.iter().any(|request| request.point == *id);
            (Some(text), ids.into_iter().find(there).map(number))
        }
        None => (None, None),
    };
    GuidedCriterion {
        text: read.safe(&row.text),
        passed: row.passed,
        said: row.said,
        note: row.note.map(|note| read.safe(&note)),
        points,
        open,
    }
}

/// What the screen of one request of a review offers now: neither its buttons nor their rights are
/// those of the list of the points.
pub(super) fn offered(
    pc: &Pc<'_>,
    id: &RequestId,
    task: &TaskId,
    point: u64,
) -> Answer<Vec<PointGesture>> {
    let read = Read::of(pc, id)?;
    if read.decision.task != *task {
        return Err(Refusal::not_found());
    }
    let mut writing = read.writing();
    writing.select(Selected::Request(point));
    let open = model::open_request(&read.review(&writing, pc.now));
    let gestures = open.into_iter().flat_map(|open| [open.main, open.menu]);
    Ok(gestures.flatten().map(|gesture| gesture.kind).collect())
}

/// The screen of one request.
fn page(read: &Read, writing: &Writing, point: u64, now: Timestamp) -> Answer<GuidedRequest> {
    let mut writing = writing.clone();
    writing.select(Selected::Request(point));
    let review = read.review(&writing, now);
    let gone = || Refusal::new(StatusCode::NOT_FOUND, "not_found");
    let open = model::open_request(&review).ok_or_else(gone)?;
    let progress = model::progress(&review).map(|progress| GuidedProgress {
        text: progress.text,
        at: number(progress.at as u64),
        done: progress.done,
    });
    let next = match model::after_good(&review, point) {
        Some(Selected::Request(next)) => Some(number(next)),
        _ => None,
    };
    let code = model::code(&review).ok_or_else(gone)?;

    let button = |gesture: &model::RequestGesture| {
        let kind = match gesture.kind {
            PointGesture::Good => PointGestureKind::Good,
            PointGesture::Redo => PointGestureKind::Redo,
            PointGesture::Complete => PointGestureKind::Complete,
            PointGesture::Recheck => PointGestureKind::Recheck,
            _ => return None,
        };
        Some(GuidedButton {
            kind,
            label: gesture.label.clone(),
            dark: gesture.look == BtnKind::Primary,
        })
    };
    let buttons: Vec<GuidedButton> = open.main.iter().filter_map(button).collect();
    let menu: Vec<GuidedButton> = open.menu.iter().filter_map(button).collect();
    let noted =
        |b: &GuidedButton| matches!(b.kind, PointGestureKind::Redo | PointGestureKind::Complete);
    let form = (buttons.iter().chain(&menu).any(noted))
        .then(|| form(read, &writing, point, now))
        .flatten();

    // The pictures are shown beside the words.
    let apart = |text: &str| {
        let (words, shown) = pictures::split(&read.task.id, text);
        (read.safe(&words), shown)
    };
    let mut asked_pictures = point_pictures(&read.task.id, &open.pictures);
    let asked = open.asked.map(|said| {
        let (text, _) = apart(&said.text);
        GuidedSaid {
            who: said.who,
            text,
        }
    });
    asked_pictures.dedup_by(|a, b| a.file == b.file);
    let (proof_title, proof) = match open.proof {
        Some((title, proof)) => (Some(title), Some(apart(&proof).0)),
        None => (None, None),
    };
    let said = |said: model::Said| GuidedSaid {
        who: said.who,
        text: apart(&said.text).0,
    };
    Ok(GuidedRequest {
        point: number(open.point),
        name: open.name,
        title: without_folders(&open.title),
        state: state(open.state),
        word: open.word,
        asked_title: open.asked_title,
        sent_back: open.sent_back.map(said),
        asked: asked.filter(|said| !said.text.is_empty()),
        place: open.place.map(|place| GuidedPlace {
            code: points::is_code(&place),
            text: without_folders(&place.text),
            excerpt: place.excerpt.map(|text| without_folders(&text)),
        }),
        pictures: asked_pictures,
        answer_title: open.answer_title,
        answer: open.answer.map(|said| apart(&said.text).0),
        proof_title,
        proof,
        shown: point_pictures(&read.task.id, &open.shown),
        agent: open.agent.map(|agent| GuidedOpinion {
            passed: agent.passed,
            text: agent.text,
            note: agent.note.map(|note| read.safe(&note)),
        }),
        criteria: (open.criteria.into_iter())
            .map(|row| criterion(read, row))
            .collect(),
        opinion: open.opinion.map(said),
        buttons,
        menu,
        form,
        progress,
        code: code_view(read, code),
        next,
    })
}

fn point_pictures(task: &TaskId, all: &[Picture]) -> Vec<PointPictureView> {
    (all.iter())
        .filter(|picture| crate::images::is_picture(&picture.file))
        .map(|picture| PointPictureView {
            url: crate::images::link("task", task.as_str(), &picture.file).url,
            file: picture.file.clone(),
            label: picture.label.clone(),
        })
        .collect()
}

/// The sheet of "do again", with the remark already given.
fn form(read: &Read, writing: &Writing, id: u64, now: Timestamp) -> Option<PointFormView> {
    let point = read.task.points.iter().find(|point| point.is(id))?;
    let mut writing = writing.clone();
    writing.start_note(point);
    let form = model::open_request(&read.review(&writing, now))?.form?;
    let (text, kept) = pictures::split(&read.task.id, &form.text);
    Some(PointFormView {
        title: form.title,
        text,
        placeholder: form.placeholder,
        save: form.save,
        cancel: form.cancel,
        foot: form.foot,
        pictures: kept,
        words: pictures::words(),
    })
}

fn code_view(read: &Read, code: CodeBlock) -> GuidedCode {
    let mut notes = code.notes;
    let mut files = Vec::new();
    for repo in code.repos {
        files.extend(repo.files.into_iter().map(|file| GuidedFile {
            path: match &repo.name {
                Some(name) => format!("{name}/{}", file.path),
                None => file.path,
            },
            lines: file.lines,
            by_hand: file.by_hand,
        }));
        notes.extend(repo.more);
    }
    GuidedCode {
        title: code.label,
        count: code.count,
        summary: code.summary,
        mixed: code.mixed,
        notes: notes.iter().map(|note| read.safe(note)).collect(),
        open: code.open.filter(|_| code.reads != Reads::Nothing),
        files,
    }
}

fn foot(review: &Review<'_>) -> GuidedFoot {
    let foot = model::foot(review);
    let action = |button: model::Button| GuidedAction {
        label: button.label,
        dark: button.look == BtnKind::Primary,
        enabled: button.enabled,
    };
    let words: Vec<String> = foot.notice.into_iter().chain(foot.text).collect();
    GuidedFoot {
        text: (!words.is_empty()).then(|| words.join(" ")),
        approve: action(foot.approve),
        corrections: action(foot.corrections),
    }
}

/// What would leave with no message: the page only adds that a message can always be sent.
fn corrections(read: &Read, writing: &Writing, now: Timestamp) -> GuidedCorrections {
    let mut writing = writing.clone();
    writing.message.clear();
    let panel = model::corrections_panel(&read.review(&writing, now));
    GuidedCorrections {
        title: panel.title,
        placeholder: panel.placeholder,
        write_first: panel.write_first,
        also: panel.also,
        leaving: (panel.leaving.into_iter())
            .map(|line| GuidedLeaving {
                kind: match line.kind {
                    model::LeavingKind::Redo => GuidedLeavingKind::Redo,
                    model::LeavingKind::Comments => GuidedLeavingKind::Comments,
                    model::LeavingKind::Passages => GuidedLeavingKind::Passages,
                    model::LeavingKind::Points => GuidedLeavingKind::Points,
                },
                text: without_folders(&line.text),
                note: line.note.map(|note| {
                    let (words, _) = pictures::split(&read.task.id, &note);
                    read.safe(&words)
                }),
            })
            .collect(),
        edits: panel.edits.map(|edits| GuidedEdits {
            title: edits.title,
            sentences: edits.sentences.iter().map(|s| read.safe(s)).collect(),
        }),
        stays: panel.stays,
        send: panel.send,
        why_without_message: panel.why,
        cancel: panel.cancel,
    }
}

pub(super) fn open_view(review: &Review<'_>) -> Option<GuidedOpen> {
    let panel = model::open_points_panel(review)?;
    Some(GuidedOpen {
        title: panel.title,
        note: panel.note,
        choices: (panel.choices.into_iter())
            .map(|line| GuidedOpenLine {
                choice: match line.choice {
                    OpenChoice::SendBack => GuidedChoice::SendBack,
                    OpenChoice::NewTask => GuidedChoice::NewTask,
                    OpenChoice::Accept => GuidedChoice::Accept,
                    OpenChoice::MarkDone => GuidedChoice::MarkDone,
                },
                label: line.label,
                detail: line.detail,
            })
            .collect(),
        back: panel.back,
    })
}

/// What the service refused, in the words of a review, with the ways out.
pub(super) fn refused(review: &Review<'_>, asked: Answering, error: &ClientError) -> GuidedRefused {
    use model::Way;
    let refusal = model::refusal(review, asked, error);
    GuidedRefused {
        text: without_folders(&refusal.text),
        ways: (refusal.buttons.into_iter())
            .map(|button| GuidedWayButton {
                way: match button.way {
                    Way::Choose => GuidedWay::Choose,
                    Way::TakeOther => GuidedWay::TakeOther,
                    Way::KeepMine => GuidedWay::KeepMine,
                    Way::Look => GuidedWay::Look,
                    Way::SendAnyway => GuidedWay::SendAnyway,
                    Way::WholeCode => GuidedWay::WholeCode,
                    Way::Leave => GuidedWay::Leave,
                    Way::Write => GuidedWay::Write,
                    Way::Retry => GuidedWay::Retry,
                    Way::Close => GuidedWay::Close,
                },
                label: button.label,
            })
            .collect(),
        open: open_view(review),
    }
}

/// The changes of one request (its point) or of one part of the rest (`core`, `tests`,
/// `generated`). All the code is `…/requests/{id}/diff`.
pub(crate) fn diff(pc: &Pc<'_>, id: &RequestId, what: &str) -> Answer<DiffView> {
    let decision = request::find(pc, id)?;
    if !matches!(decision.body, DecisionBody::DiffReview { .. }) {
        return Err(Refusal::not_found());
    }
    let mut code = WaitingCode::of(pc, &decision)?;
    let guide = pc.review_guide(&decision.execution, Some(id))?;
    let selected = match what {
        "core" => Selected::Code(FileClass::Core),
        "tests" => Selected::Code(FileClass::Tests),
        "generated" => Selected::Code(FileClass::Generated),
        point => {
            let point: u64 = point.parse().map_err(|_| Refusal::not_found())?;
            let request = guide.requests.iter().find(|r| r.point == point);
            request.ok_or_else(Refusal::not_found)?;
            Selected::Request(point)
        }
    };
    let task = pc.board_task(&decision.task)?;
    let documents = BTreeMap::new();
    let mut writing = Writing::open(&guide, ReviewDraft::default());
    writing.select(selected);
    let review = Review {
        guide: &guide,
        task: &task,
        writing: &writing,
        code: Some(code.code()),
        verdict: None,
        documents: &documents,
        rollback: false,
        narrow: true,
        now: pc.now,
    };
    let reads = model::code(&review).ok_or_else(Refusal::not_found)?.reads;
    let seen = code.revision();
    let whole = |code: &mut WaitingCode| -> Answer<DiffData> {
        code.read_diff(pc, &decision.execution)?;
        (code.diff.take().flatten()).ok_or_else(|| Refusal::conflict("diff_unavailable"))
    };
    let diff = match reads {
        Reads::Nothing => DiffData::default(),
        Reads::Run => whole(&mut code)?,
        Reads::Files(wanted) => {
            let mut diff = whole(&mut code)?;
            diff.files.retain(|file| is_one_of(file, &wanted));
            diff
        }
        Reads::Requests(repos) => {
            let mut all = DiffData::default();
            for repo in &repos {
                let part = match pc.request_diff(&decision.execution, repo) {
                    Ok(part) => part,
                    Err(error @ ClientError::Api { .. }) => {
                        let said = model::refusal(&review, Answering::Diff, &error).text;
                        let ClientError::Api { code, .. } = &error else {
                            return Err(error.into());
                        };
                        return Err(Refusal::said(StatusCode::CONFLICT, code, said));
                    }
                    Err(error) => return Err(error.into()),
                };
                all.files.extend(part.files.into_iter().map(|mut file| {
                    if repos.len() > 1 {
                        file.path = format!("{}/{}", repo.repo, file.path);
                    }
                    file
                }));
            }
            all
        }
    };
    let mut view = task::cut_diff(diff, task::DIFF_LINES);
    view.seen = seen;
    Ok(view)
}

/// `(repository, path)`; a run with one repository leaves its name out of the diff.
fn is_one_of(file: &DiffFile, wanted: &[(String, String)]) -> bool {
    (wanted.iter())
        .any(|(repo, path)| file.path == *path && (file.repo.is_empty() || file.repo == *repo))
}
