//! The questions of the documents: which ones a version may ask, and how the API shows them.

use std::collections::BTreeSet;

use axum::Json;
use axum::extract::{Path, State};
use honeypot_core::event::{MAX_OPTIONS, MAX_QUESTIONS};
use honeypot_core::{
    Actor, AnswerDelivery, AnswerRecord, DocumentQuestion, DocumentRecord, QuestionOption,
    QuestionRecord,
};
use jiff::Timestamp;
use serde::Serialize;
use sha2::{Digest, Sha256};

use super::{ActorView, Names, clean, refused, with_documents};
use crate::AppState;
use crate::api::task_id;
use crate::error::{ApiError, ApiResult};

const MAX_ID_CHARS: usize = 64;
const MAX_QUESTION_CHARS: usize = 500;
const MAX_LABEL_CHARS: usize = 200;
const MARK_BYTES: usize = 6;

/// A short fingerprint of what the human reads before they answer: the text and the options. An
/// answer may give it back, so that it never goes to a question the author changed meanwhile.
pub(super) fn mark_of(question: &DocumentQuestion) -> String {
    let seen = serde_json::json!([question.text, question.options]);
    let hash = Sha256::digest(seen.to_string());
    hash.iter()
        .take(MARK_BYTES)
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// The questions of `record` nobody answered yet.
pub(super) fn still_open(record: &DocumentRecord) -> Vec<DocumentQuestion> {
    let open = record.open_questions();
    open.map(|q| q.question.clone()).collect()
}

/// The questions an agent asks, as journaled: cleaned, without those already answered.
pub(super) fn checked_questions(
    asked: Vec<DocumentQuestion>,
    current: Option<&DocumentRecord>,
) -> ApiResult<Vec<DocumentQuestion>> {
    let invalid = |message: String| Err(ApiError::invalid("invalid_document", message));
    if asked.len() > MAX_QUESTIONS {
        return invalid(format!(
            "{} questions: {MAX_QUESTIONS} at most, keep those that change what comes next",
            asked.len()
        ));
    }
    let mut ids = BTreeSet::new();
    let mut open = Vec::new();
    for question in asked {
        let question = cleaned(question);
        let id = question.id.as_str();
        if let Err(why) = check(&question) {
            return invalid(format!("the question {id:?}: {why}"));
        }
        if !ids.insert(question.id.clone()) {
            return invalid(format!("two questions have the id {id}"));
        }
        match current
            .and_then(|d| d.question(id))
            .filter(|q| q.is_answered())
        {
            // Published again with its new version: the answer stands.
            Some(answered) if answered.question.text == question.text => {}
            Some(_) => {
                return Err(refused(format!(
                    "the user already answered the question `{id}`: give a new question another id"
                )));
            }
            None => open.push(question),
        }
    }
    Ok(open)
}

fn cleaned(question: DocumentQuestion) -> DocumentQuestion {
    let trimmed = |text: String| text.trim().to_owned();
    DocumentQuestion {
        id: trimmed(question.id),
        text: trimmed(question.text),
        why: trimmed(question.why),
        options: (question.options.into_iter())
            .map(|o| QuestionOption {
                id: trimmed(o.id),
                label: trimmed(o.label),
            })
            .collect(),
        recommended: clean(question.recommended),
    }
}

fn check(question: &DocumentQuestion) -> Result<(), String> {
    check_id(&question.id)?;
    check_words("its text", &question.text, MAX_QUESTION_CHARS)?;
    if !question.why.is_empty() {
        check_words("`why`", &question.why, MAX_QUESTION_CHARS)?;
    }
    if question.options.len() > MAX_OPTIONS {
        return Err(format!("{MAX_OPTIONS} options at most"));
    }
    let mut ids = BTreeSet::new();
    for option in &question.options {
        check_id(&option.id)?;
        check_words("the label of an option", &option.label, MAX_LABEL_CHARS)?;
        if !ids.insert(&option.id) {
            return Err(format!("two options have the id {}", option.id));
        }
    }
    match &question.recommended {
        Some(id) if question.option(id).is_none() => {
            Err(format!("`recommended` names no option: {id}"))
        }
        _ => Ok(()),
    }
}

/// It goes in an address.
fn check_id(id: &str) -> Result<(), String> {
    let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.');
    if id.is_empty() || id.len() > MAX_ID_CHARS || !id.chars().all(plain) || id.starts_with('.') {
        return Err(format!("{id:?} cannot be an id: use something like `q1`"));
    }
    Ok(())
}

fn check_words(what: &str, text: &str, max: usize) -> Result<(), String> {
    match text.chars().count() {
        0 => Err(format!("{what} is empty")),
        n if n > max => Err(format!("{what} is too long: {max} characters at most")),
        _ => Ok(()),
    }
}

// ---------------------------------------------------------------------------
// Showing
// ---------------------------------------------------------------------------

#[derive(Serialize)]
pub struct QuestionView {
    #[serde(flatten)]
    question: DocumentQuestion,
    /// See [`mark_of`].
    mark: String,
    /// The version that asked it first.
    version: u32,
    asked_at: Timestamp,
    answer: Option<AnswerView>,
    /// The human wrote to its agent since, and is no longer asked. The card still takes an answer.
    talk: Option<TalkView>,
}

#[derive(Serialize)]
struct TalkView {
    with: ActorView,
    at: Timestamp,
}

#[derive(Serialize)]
struct AnswerView {
    option: Option<String>,
    text: Option<String>,
    by: ActorView,
    at: Timestamp,
    state: AnswerState,
    /// The agent that has it, or will read it.
    to: Option<ActorView>,
    /// No agent read it: another answer may take its place.
    can_change: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
enum AnswerState {
    /// Nobody could take it yet: it goes to the next agent that works on it.
    Kept,
    Waiting,
    Delivered,
    /// The human took its message back.
    Removed,
}

impl QuestionView {
    fn new(names: &mut Names<'_>, asked: &QuestionRecord) -> Self {
        Self {
            question: asked.question.clone(),
            mark: mark_of(&asked.question),
            version: asked.version,
            asked_at: asked.asked_at,
            answer: asked.answer.as_ref().map(|a| AnswerView::new(names, a)),
            talk: asked.talk.as_ref().map(|talk| TalkView {
                with: names.view(&Actor::Agent(talk.with.clone())),
                at: talk.at,
            }),
        }
    }
}

impl AnswerView {
    fn new(names: &mut Names<'_>, answer: &AnswerRecord) -> Self {
        // On its way to another agent, it is nowhere: nobody has it yet.
        let sent = answer.sent.as_ref().filter(|s| !s.moving);
        Self {
            option: answer.option.clone(),
            text: answer.text.clone(),
            by: names.view(&answer.by),
            at: answer.at,
            state: match sent.map(|s| s.status) {
                None => AnswerState::Kept,
                Some(AnswerDelivery::Waiting) => AnswerState::Waiting,
                Some(AnswerDelivery::Delivered) => AnswerState::Delivered,
                Some(AnswerDelivery::Removed) => AnswerState::Removed,
            },
            to: sent.map(|s| names.view(&Actor::Agent(s.to.clone()))),
            can_change: !answer.is_delivered(),
        }
    }
}

/// The questions asked up to `version`, as they stand today.
pub(super) fn question_views(
    names: &mut Names<'_>,
    record: &DocumentRecord,
    version: u32,
) -> Vec<QuestionView> {
    let asked = record.questions.iter().filter(|q| q.version <= version);
    asked.map(|q| QuestionView::new(names, q)).collect()
}

#[derive(Serialize)]
pub struct TaskQuestion {
    document: String,
    /// Title of the document.
    title: String,
    #[serde(flatten)]
    question: QuestionView,
}

/// `GET /tasks/{t}/questions`: those of every document, the open ones first.
pub async fn list(
    State(state): State<AppState>,
    Path(task): Path<String>,
) -> ApiResult<Json<Vec<TaskQuestion>>> {
    let core = &state.core;
    with_documents(core, &task_id(task), |_, state| {
        let mut names = Names::new(core);
        let mut all = Vec::new();
        for (name, record) in &state.documents {
            for question in question_views(&mut names, record, record.version) {
                all.push(TaskQuestion {
                    document: name.clone(),
                    title: record.title.clone(),
                    question,
                });
            }
        }
        all.sort_by_key(|q| (q.question.answer.is_some(), q.question.asked_at));
        Ok(Json(all))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn question(id: &str) -> DocumentQuestion {
        DocumentQuestion {
            id: id.into(),
            text: "Keep the old cache?".into(),
            why: String::new(),
            options: vec![QuestionOption {
                id: "yes".into(),
                label: " Yes ".into(),
            }],
            recommended: Some("yes".into()),
        }
    }

    #[test]
    fn a_mark_follows_what_the_human_reads() {
        let mark = |change: fn(&mut DocumentQuestion)| {
            let mut changed = question("q1");
            change(&mut changed);
            mark_of(&changed)
        };
        let seen = mark_of(&question("q1"));
        assert_eq!(seen.len(), 2 * MARK_BYTES);
        assert_eq!(mark(|q| q.recommended = None), seen);
        assert_ne!(mark(|q| q.text = "Keep the new cache?".into()), seen);
        assert_ne!(mark(|q| q.options[0].label = "No".into()), seen);
        assert_ne!(mark(|q| q.options.clear()), seen);
    }

    #[test]
    fn questions_are_cleaned_and_bounded() {
        let asked = checked_questions(vec![question(" q1 ")], None).unwrap();
        assert_eq!(asked[0].id, "q1");
        assert_eq!(asked[0].options[0].label, "Yes");

        let refused = |change: fn(&mut DocumentQuestion)| {
            let mut wrong = question("q1");
            change(&mut wrong);
            assert!(checked_questions(vec![wrong], None).is_err());
        };
        refused(|q| q.id = "a/b".into());
        refused(|q| q.text = " ".into());
        refused(|q| q.text = "x".repeat(MAX_QUESTION_CHARS + 1));
        refused(|q| q.recommended = Some("no".into()));
        refused(|q| q.options = vec![q.options[0].clone(); 2]);
        refused(|q| q.options[0].label.clear());
        assert!(checked_questions(vec![question("q1"), question("q1")], None).is_err());
        let many = (0..=MAX_QUESTIONS).map(|n| question(&format!("q{n}")));
        assert!(checked_questions(many.collect(), None).is_err());
    }
}
