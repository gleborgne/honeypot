//! The last report of a task, as a card: the first thing to read when coming back to it.

use honeypot_client::board::DocumentSummary;
use honeypot_i18n::{tr, trf, trn};
use jiff::Timestamp;

use super::{asked_attention, attention_preview, one_line, stamp, summary_document};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReportCard {
    /// The document to open.
    pub document: String,
    pub title: String,
    /// "11:46", "11:46, version 2".
    pub when: String,
    /// The human has not opened its last version.
    pub unread: bool,
    /// The conclusion its author wrote; the start of the report without one.
    pub text: Option<String>,
    /// What the report asks of the human, or warns them of.
    pub attention: Option<String>,
    /// "3 files changed since": it no longer tells everything.
    pub changed: Option<String>,
}

/// `None` when nothing changed since the report.
pub fn report_changed(files: u32) -> Option<String> {
    (files > 0).then(|| trn("ui.report.changed", files))
}

/// `text`: the report itself, once it is read. `None` while no agent wrote one.
pub fn report_card(
    documents: &[DocumentSummary],
    text: impl FnOnce(&str) -> Option<String>,
    now: Timestamp,
) -> Option<ReportCard> {
    let document = summary_document(documents)?;
    let read = text(&document.name);
    let said = one_line(&document.summary);
    let said = Some(said).filter(|said| !said.is_empty());
    let said = said.or_else(|| read.as_deref().map(attention_preview));
    let attention = read.as_deref().and_then(asked_attention);
    let title = document.title.trim();
    let when = stamp(document.updated_at, now);
    Some(ReportCard {
        document: document.name.clone(),
        title: match title {
            "" => tr("ui.report.title"),
            title => title.to_owned(),
        },
        when: match document.version {
            0 | 1 => when,
            version => trf(
                "ui.report.when",
                &[("when", when), ("version", version.to_string())],
            ),
        },
        // Never opened counts too: this card is there to be read.
        unread: document
            .read_version
            .is_none_or(|read| read < document.version),
        attention: attention.filter(|words| said.as_ref() != Some(words)),
        text: said.filter(|said| !said.is_empty()),
        changed: report_changed(document.changes_since),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::thread::sample::document;

    fn card(change: impl FnOnce(&mut DocumentSummary), text: Option<&str>) -> Option<ReportCard> {
        let mut report = document("bilan-suppression", "Deleting tasks", 1);
        report.latest_report = true;
        change(&mut report);
        let documents = [document("plan", "Plan", 3), report];
        report_card(&documents, |_| text.map(str::to_owned), Timestamp::now())
    }

    #[test]
    fn a_report_is_shown_whatever_its_name() {
        let shown = card(|d| d.summary = "Tasks go away.".into(), None).unwrap();
        assert_eq!(shown.document, "bilan-suppression");
        assert_eq!(shown.title, "Deleting tasks");
        assert_eq!(shown.text.as_deref(), Some("Tasks go away."));
        assert!(shown.unread);
        assert_eq!(card(|d| d.latest_report = false, None), None);
    }

    #[test]
    fn the_last_version_read_is_no_longer_new() {
        let read = |version| card(|d| (d.version, d.read_version) = (2, Some(version)), None);
        assert!(read(1).unwrap().unread);
        assert!(!read(2).unwrap().unread);
    }

    #[test]
    fn a_report_older_than_the_code_says_it() {
        assert_eq!(card(|_| (), None).unwrap().changed, None);
        let changed = card(|d| d.changes_since = 3, None).unwrap().changed;
        assert!(changed.unwrap().contains('3'));
    }

    #[test]
    fn what_the_report_asks_is_said_apart_and_once() {
        let text = "# R\n\nDone.\n\n## To check\n\nThe menu.";
        let shown = card(|d| d.summary = "Done.".into(), Some(text)).unwrap();
        assert_eq!(shown.attention.as_deref(), Some("The menu."));
        // Without a conclusion, that paragraph is the text.
        let shown = card(|_| (), Some(text)).unwrap();
        assert_eq!(shown.text.as_deref(), Some("The menu."));
        assert_eq!(shown.attention, None);
        let shown = card(|_| (), Some("# R\n\nDone.")).unwrap();
        assert_eq!(
            (shown.text.as_deref(), shown.attention),
            (Some("Done."), None)
        );
    }
}
