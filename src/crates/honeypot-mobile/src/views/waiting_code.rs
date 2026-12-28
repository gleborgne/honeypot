//! The code a review, or a question of the recipe, waits on: its revision, what was changed by
//! hand since, and what cannot be answered as long as nobody can see it.

use honeypot_client::{ClientError, Decision, DecisionBody, DiffData, ReviewCode};
use honeypot_core::ExecutionId;
use honeypot_i18n::{tr, trf};
use honeypot_view::hand_edits::{
    EditRow, change_name, concerned, edit_rows, edits_title, what_happens,
};

use crate::caller::Pc;
use crate::dto::{AnswerKind, Confirm, HandEditLine, HandEditsPart};
use crate::refusal::{Answer, is_code};

#[derive(Default)]
pub(super) struct WaitingCode {
    code: ReviewCode,
    /// An agent still works on what there is to review.
    held: bool,
    /// `None`: not read here. `Some(None)`: the PC cannot read it.
    pub diff: Option<Option<DiffData>>,
}

impl WaitingCode {
    /// Nothing for a request that waits on no code: a permission, a question of an agent.
    pub fn of(pc: &Pc<'_>, decision: &Decision) -> Answer<Self> {
        let mut diff = None;
        let read = match &decision.body {
            DecisionBody::PlanReview { .. } | DecisionBody::DiffReview { .. } => {
                match pc.review_code(&decision.execution) {
                    // Neither its folder nor Git holds it any more: the review says so.
                    Err(error) if is_code(&error, "code_lost") => {
                        diff = Some(None);
                        ReviewCode::default()
                    }
                    read => read?,
                }
            }
            // Without its code the question of an agent can still be answered. The engine refuses
            // the answer when the question was one of the recipe.
            DecisionBody::Question { .. } => {
                pc.review_code(&decision.execution).unwrap_or_else(|error| {
                    tracing::warn!(%error, "the code a question waits on is not known");
                    ReviewCode::default()
                })
            }
            _ => ReviewCode::default(),
        };
        let its_own = read.request.as_ref() == Some(&decision.id);
        Ok(Self {
            code: if its_own { read } else { ReviewCode::default() },
            held: decision.agent_at_work,
            diff,
        })
    }

    /// Reads the changes of the run. The revision is known already: what changes in between is
    /// refused rather than missed.
    pub fn read_diff(&mut self, pc: &Pc<'_>, execution: &ExecutionId) -> Answer<()> {
        if self.is_unreadable() {
            return Ok(());
        }
        self.diff = Some(match pc.diff(execution) {
            Ok(diff) => Some(diff),
            Err(
                error @ (ClientError::Unavailable(_)
                | ClientError::Unauthorized
                | ClientError::Loading),
            ) => return Err(error.into()),
            Err(error) => {
                tracing::warn!(%error, %execution, "the changes of a review cannot be read");
                None
            }
        });
        Ok(())
    }

    /// What the service says of the code; empty when this request waits on none.
    pub fn code(&self) -> &ReviewCode {
        &self.code
    }

    pub fn revision(&self) -> Option<String> {
        self.code.revision.clone()
    }

    pub fn is_unreadable(&self) -> bool {
        matches!(self.diff, Some(None))
    }

    /// The code of the refusal, for an answer nobody can give now.
    pub fn forbids(&self, kind: AnswerKind) -> Option<&'static str> {
        let on_code = matches!(
            kind,
            AnswerKind::Approve | AnswerKind::RequestChanges | AnswerKind::Reply
        );
        if self.held && on_code {
            Some("code_changed")
        } else if self.is_unreadable() && kind == AnswerKind::Approve {
            Some("diff_unavailable")
        } else {
            None
        }
    }

    /// The sentence of [`Self::forbids`].
    pub fn why(code: &str) -> String {
        tr(match code {
            "diff_unavailable" => "mobile_gateway.error.diff_unavailable",
            _ => "mobile_gateway.held",
        })
    }

    pub fn hand_edits(&self) -> Option<HandEditsPart> {
        // Those that leave the code if changes are asked for, however old, or those of now.
        let edits = concerned(&self.code, true);
        if edits.is_empty() {
            return None;
        }
        let line = |text: String, detail: String| HandEditLine { text, detail };
        let lines = edit_rows(edits).into_iter().map(|row| match row {
            EditRow::Repo(name) => line(name, String::new()),
            EditRow::Note(text) => line(text, String::new()),
            EditRow::Commit(commit) => line(
                commit.title,
                [commit.id, commit.author]
                    .into_iter()
                    .filter(|part| !part.is_empty())
                    .collect::<Vec<_>>()
                    .join(" · "),
            ),
            EditRow::File {
                path,
                from,
                change,
                added,
                removed,
            } => {
                let mut detail = vec![change_name(change)];
                detail.extend(
                    from.map(|from| trf("ui.review.edits.renamed_from", &[("from", from)])),
                );
                if added + removed > 0 {
                    detail.push(format!("+{added} −{removed}"));
                }
                line(path, detail.join(", "))
            }
        });
        Some(HandEditsPart {
            title: edits_title(edits),
            lines: lines.collect(),
            notes: what_happens(&self.code, false),
            put_aside: self.put_aside(),
        })
    }

    fn put_aside(&self) -> Option<String> {
        let aside = !self.code.leaves_code.is_empty();
        aside.then(|| tr("ui.review.edits.put_aside"))
    }

    /// Asking for changes may take the edits of the human out of the code: said first, before
    /// what the answer sets off.
    pub fn confirm_changes(&self, effects: Option<Confirm>) -> Option<Confirm> {
        let Some(aside) = self.put_aside() else {
            return effects;
        };
        Some(match effects {
            Some(confirm) => Confirm {
                text: format!("{aside} {}", confirm.text),
                ..confirm
            },
            None => Confirm {
                title: edits_title(&self.code.leaves_code),
                text: aside,
                button: tr("mobile_gateway.confirm.changes"),
            },
        })
    }
}
