//! Closing a task: everything "Approve and close" has to ask is known before its one dialog can be
//! answered, and what became of the task is one sentence, never another dialog.

use std::collections::BTreeMap;

use honeypot_client::board::BoardTask;
use honeypot_client::{
    ClientError, Decided, ReleaseOutcome, ReleasedLine, ReviewCode, ReviewDecision, ReviewWords,
};
use honeypot_core::review_guide::ReviewGuide;
use honeypot_core::{OpenChoice, RepoEdits, ReviewDraft};
use honeypot_i18n::{tr, trf};
use jiff::Timestamp;

use crate::hand_edits::needs_a_look;
use crate::review::{
    After, OpenPointsPanel, Panel, Review, Writing, after_approval, open_points_panel,
};

/// The review that waits, as it was read for the dialog.
#[derive(Debug, Clone)]
pub struct CloseLook {
    code: ReviewCode,
    guide: ReviewGuide,
    writing: Writing,
}

impl CloseLook {
    pub fn new(code: ReviewCode, guide: ReviewGuide) -> Self {
        let mut writing = Writing::open(&guide, ReviewDraft::default());
        writing.panel = Some(Panel::OpenPoints { closes: true });
        Self {
            code,
            guide,
            writing,
        }
    }

    /// What was changed by hand since the agents stopped: approved with the rest.
    pub fn edits(&self) -> &[RepoEdits] {
        &self.code.hand_edits
    }

    fn with<T>(&self, task: &BoardTask, tell: impl FnOnce(&Review<'_>) -> T) -> T {
        tell(&Review {
            guide: &self.guide,
            task,
            writing: &self.writing,
            code: Some(&self.code),
            verdict: None,
            documents: &BTreeMap::new(),
            rollback: false,
            narrow: false,
            now: Timestamp::now(),
        })
    }

    /// The choices that take the place of the button when points are still open.
    pub fn choices(&self, task: &BoardTask) -> Option<OpenPointsPanel> {
        self.with(task, open_points_panel)
    }

    /// The answer, about the code the dialog showed. What is written in the review is not in the
    /// dialog: it does not leave with it.
    pub fn decision(&self, open: Option<OpenChoice>) -> ReviewDecision {
        ReviewDecision {
            words: ReviewWords::seen(self.code.revision.clone()),
            open,
            ..ReviewDecision::default()
        }
    }

    /// The service refused: a choice it can never take is no longer offered.
    pub fn refused(&mut self, error: &ClientError) {
        self.writing.refused(error);
        self.writing.panel = Some(Panel::OpenPoints { closes: true });
    }

    pub fn after(&self, task: &BoardTask, decided: &Decided) -> After {
        self.with(task, |review| after_approval(review, decided))
    }
}

/// Whether an approval was held back because the code or the points are not those of the dialog:
/// they are read again, in the same dialog.
pub fn has_moved(error: &ClientError) -> bool {
    let points = |code: &str| matches!(code, "open_points" | "nothing_open");
    needs_a_look(error) || matches!(error, ClientError::Api { code, .. } if points(code))
}

/// Said in the status bar once the task is closed.
pub fn closed_text(title: &str, lines: &[ReleasedLine]) -> String {
    let mut text = trf("ui.close_task.said", &[("task", title.to_owned())]);
    let work = |line: &&ReleasedLine| {
        line.outcome == ReleaseOutcome::Kept && line.reason.as_deref() != Some("checked_out")
    };
    if lines.iter().any(|line| work(&line)) {
        text = format!("{text} {}", tr("ui.close_task.said_kept"));
    }
    if lines.iter().any(|l| l.outcome == ReleaseOutcome::Failed) {
        text = format!("{text} {}", tr("ui.close_task.said_failed"));
    }
    text
}

/// Whether the report says more than "everything is cleaned up".
pub fn has_details(lines: &[ReleasedLine]) -> bool {
    lines.iter().any(|l| l.outcome != ReleaseOutcome::Freed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::tests::sample::both;
    use honeypot_client::mock::{MockClient, MockGuide};
    use honeypot_client::{BoardClient, GuideClient, ServiceClient};

    fn line(outcome: ReleaseOutcome, reason: Option<&str>) -> ReleasedLine {
        ReleasedLine {
            kind: "branch".into(),
            repo: None,
            target: "hp/x".into(),
            outcome,
            reason: reason.map(Into::into),
            error: None,
        }
    }

    #[test]
    fn one_sentence_says_what_became_of_the_task() {
        let freed = [line(ReleaseOutcome::Freed, None)];
        let [fr, en] = both(|| closed_text("Menu", &freed));
        assert_eq!(fr, "« Menu » est fermée.");
        assert_eq!(en, "“Menu” is closed.");
        assert!(!has_details(&freed));

        let current = [line(ReleaseOutcome::Kept, Some("checked_out"))];
        assert_eq!(both(|| closed_text("Menu", &current)), [fr, en]);

        let left = [
            line(ReleaseOutcome::Kept, Some("unmerged")),
            line(ReleaseOutcome::Failed, None),
        ];
        let [fr, _] = both(|| closed_text("Menu", &left));
        assert_eq!(
            fr,
            "« Menu » est fermée. Le travail non fusionné est gardé. \
             Un reste n'a pas pu être supprimé."
        );
        assert!(has_details(&left));
    }

    #[test]
    fn what_moved_is_shown_again_and_the_rest_is_an_error() {
        let api = |code: &str| ClientError::Api {
            code: code.into(),
            message: String::new(),
        };
        for code in ["hand_edits", "code_changed", "open_points", "nothing_open"] {
            assert!(has_moved(&api(code)), "{code}");
        }
        for code in ["still_finishing", "review_stops", "not_running"] {
            assert!(!has_moved(&api(code)), "{code}");
        }
        assert!(!has_moved(&ClientError::Loading));
    }

    #[test]
    fn the_dialog_offers_the_choices_the_service_would_ask_for() {
        let client = MockClient::new().with_guide(MockGuide::Approve);
        let mut inbox = client.inbox().unwrap().into_iter();
        let asked = inbox.find(|d| d.task.as_str() == "t-menu").unwrap();
        let guide = client.review_guide(&asked.execution, Some(&asked.id));
        let code = ReviewCode {
            revision: Some("now".into()),
            ..ReviewCode::default()
        };
        let mut look = CloseLook::new(code, guide.unwrap());
        let task = client.board_task(&asked.task).unwrap();
        let offered = |look: &CloseLook| -> Vec<OpenChoice> {
            let panel = look.choices(&task).unwrap();
            panel.choices.iter().map(|line| line.choice).collect()
        };
        use OpenChoice::{Accept, MarkDone, NewTask, SendBack};
        assert_eq!(offered(&look), [SendBack, NewTask, MarkDone, Accept]);

        let decision = look.decision(Some(Accept));
        assert_eq!(decision.words.seen.as_deref(), Some("now"));
        assert_eq!((decision.open, decision.draft), (Some(Accept), None));

        look.refused(&ClientError::Api {
            code: "review_stops".into(),
            message: String::new(),
        });
        assert_eq!(offered(&look), [NewTask, MarkDone, Accept]);
    }
}
