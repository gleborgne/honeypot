//! The tries of a document as its journal leaves them.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use super::DocumentRecord;
use crate::event::{DocumentTry, DocumentTryAnswered, TryVerdict};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TryRecord {
    #[serde(flatten)]
    pub what: DocumentTry,
    /// When it was asked first, in these words.
    pub asked_at: Timestamp,
    #[serde(default)]
    pub answer: Option<TryAnswer>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TryAnswer {
    pub verdict: TryVerdict,
    #[serde(default)]
    pub note: Option<String>,
    /// The point made from it.
    #[serde(default)]
    pub point: Option<u64>,
    pub at: Timestamp,
}

impl TryRecord {
    pub fn is_open(&self) -> bool {
        self.answer.is_none()
    }
}

impl DocumentRecord {
    pub fn try_named(&self, id: &str) -> Option<&TryRecord> {
        self.tries.iter().find(|t| t.what.id == id)
    }

    pub fn open_tries(&self) -> impl Iterator<Item = &TryRecord> {
        self.tries.iter().filter(|t| t.is_open())
    }

    /// `asked` is the whole list of those still open. One keeps its answer as long as its id and
    /// its words are the same: in other words, it is another thing to try.
    pub(super) fn declare_tries(&mut self, at: Timestamp, asked: &[DocumentTry]) {
        self.tries.retain(|known| {
            let named = |t: &DocumentTry| t.id == known.what.id;
            !known.is_open() || asked.iter().any(named)
        });
        for asked in asked {
            let new = TryRecord {
                what: asked.clone(),
                asked_at: at,
                answer: None,
            };
            match self.tries.iter_mut().find(|t| t.what.id == asked.id) {
                Some(known) if known.what.text == asked.text => known.what.place = asked.place,
                Some(known) => *known = new,
                None => self.tries.push(new),
            }
        }
    }

    pub(crate) fn tried(&mut self, at: Timestamp, answered: &DocumentTryAnswered) {
        if let Some(known) = self.tries.iter_mut().find(|t| t.what.id == answered.id) {
            known.answer = answered.verdict.map(|verdict| TryAnswer {
                verdict,
                note: answered.note.clone(),
                point: answered.point,
                at,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::event::{DocumentTry, DocumentTryAnswered, TaskEvent, TryPlace, TryVerdict};
    use crate::projection::test_util::envelopes;
    use crate::projection::{Projection, TaskState};
    use crate::{Actor, DocumentKind, DocumentRecord};

    fn published(version: u32, tries: &[(&str, &str)]) -> TaskEvent {
        let tries = tries.iter().map(|(id, text)| DocumentTry {
            id: (*id).into(),
            place: TryPlace::Phone,
            text: (*text).into(),
        });
        TaskEvent::DocumentPublished {
            document: "report".into(),
            kind: DocumentKind::Report,
            title: "Report".into(),
            summary: String::new(),
            version,
            by: Actor::Human,
            items: vec![],
            execution: None,
            step: None,
            code: None,
            questions: vec![],
            tries: tries.collect(),
        }
    }

    fn answered(id: &str, verdict: Option<TryVerdict>) -> TaskEvent {
        TaskEvent::DocumentTryAnswered(DocumentTryAnswered {
            document: "report".into(),
            id: id.into(),
            verdict,
            note: None,
            point: None,
        })
    }

    fn after(events: Vec<TaskEvent>) -> DocumentRecord {
        let mut state = TaskState::replay(&envelopes(events));
        state.documents.remove("report").unwrap()
    }

    fn open(record: &DocumentRecord) -> Vec<&str> {
        record.open_tries().map(|t| t.what.id.as_str()).collect()
    }

    #[test]
    fn an_answer_lasts_as_long_as_the_words() {
        let first = || published(1, &[("t1", "Slide"), ("t2", "Press")]);
        let ok = || answered("t1", Some(TryVerdict::Ok));

        let same = after(vec![first(), ok(), published(2, &[("t1", "Slide")])]);
        assert!(open(&same).is_empty(), "t2 was taken back");
        assert!(!same.try_named("t1").unwrap().is_open());

        let other = after(vec![first(), ok(), published(2, &[("t1", "Slide twice")])]);
        assert_eq!(open(&other), ["t1"]);

        let renamed = after(vec![first(), ok(), published(2, &[("t3", "Slide")])]);
        assert_eq!(open(&renamed), ["t3"]);
    }

    #[test]
    fn an_answer_is_undone_and_an_empty_list_takes_back_what_is_open() {
        let first = || published(1, &[("t1", "Slide"), ("t2", "Press")]);
        let ko = || answered("t1", Some(TryVerdict::Ko));
        assert_eq!(open(&after(vec![first(), ko()])), ["t2"]);
        let undone = after(vec![first(), ko(), answered("t1", None)]);
        assert_eq!(open(&undone), ["t1", "t2"]);
        let emptied = after(vec![first(), ko(), published(2, &[])]);
        assert!(open(&emptied).is_empty());
        assert_eq!(emptied.tries.len(), 1, "the answer stays");
    }
}
