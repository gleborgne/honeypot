//! The summary the card of a finished task shows: when to read it, and what to show meanwhile.
//! The card that shows it asks for it, so no other rule can leave it waiting for a text that
//! nobody reads.

use std::sync::Arc;

use honeypot_core::TaskId;

/// `Err`: it could not be read.
pub type Read = Result<Arc<str>, ()>;

/// The summary of one task at a time.
#[derive(Debug, Default)]
pub struct TipSummary {
    /// The document asked for since the card opened.
    asked: Option<(TaskId, String)>,
    /// `None` while it is read.
    text: Option<(TaskId, Option<Read>)>,
}

impl TipSummary {
    /// A card opens: its document is read again, it may have changed.
    pub fn opened(&mut self) {
        self.asked = None;
    }

    /// Whether the card that shows this document has to read it.
    pub fn is_missing(&self, task: &TaskId, document: &str) -> bool {
        !matches!(&self.asked, Some((of, name)) if of == task && name == document)
    }

    /// The document is being read. The text read before shows until the new one comes.
    pub fn ask(&mut self, task: TaskId, document: String) {
        if !matches!(&self.text, Some((of, Some(Ok(_)))) if *of == task) {
            self.text = Some((task.clone(), None));
        }
        self.asked = Some((task, document));
    }

    /// Returns whether the text is kept: another card may be open by now.
    pub fn came(&mut self, task: &TaskId, document: &str, read: Read) -> bool {
        let kept = !self.is_missing(task, document);
        if kept {
            self.text = Some((task.clone(), Some(read)));
        }
        kept
    }

    /// `None` while it is read.
    pub fn text(&self, task: &TaskId) -> Option<&Read> {
        let (of, text) = self.text.as_ref()?;
        text.as_ref().filter(|_| of == task)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_document_is_read_once_each_time_the_card_opens() {
        let task: TaskId = "a".into();
        let mut summary = TipSummary::default();
        assert!(summary.is_missing(&task, "report"));
        summary.ask(task.clone(), "report".into());
        assert!(!summary.is_missing(&task, "report"));
        assert_eq!(summary.text(&task), None);
        assert!(summary.came(&task, "report", Ok("Done".into())));
        assert_eq!(summary.text(&task), Some(&Ok("Done".into())));
        // Open again: read again, the old text shows meanwhile.
        summary.opened();
        assert!(summary.is_missing(&task, "report"));
        summary.ask(task.clone(), "report".into());
        assert_eq!(summary.text(&task), Some(&Ok("Done".into())));
        // A newer report comes while the card is open.
        assert!(summary.is_missing(&task, "report-2"));
    }

    #[test]
    fn a_failure_is_said_and_not_tried_without_end() {
        let task: TaskId = "a".into();
        let mut summary = TipSummary::default();
        summary.ask(task.clone(), "report".into());
        assert!(summary.came(&task, "report", Err(())));
        assert_eq!(summary.text(&task), Some(&Err(())));
        assert!(!summary.is_missing(&task, "report"));
    }

    #[test]
    fn a_late_text_does_not_take_the_place_of_another_task() {
        let (a, b): (TaskId, TaskId) = ("a".into(), "b".into());
        let mut summary = TipSummary::default();
        summary.ask(a.clone(), "report".into());
        summary.opened();
        summary.ask(b.clone(), "report".into());
        assert!(!summary.came(&a, "report", Ok("A".into())));
        assert_eq!((summary.text(&a), summary.text(&b)), (None, None));
        assert!(summary.came(&b, "report", Ok("B".into())));
        assert_eq!(summary.text(&b), Some(&Ok("B".into())));
    }
}
