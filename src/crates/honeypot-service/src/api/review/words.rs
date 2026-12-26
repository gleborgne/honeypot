//! What comes with an answer to a review, beside the answer itself.

use std::collections::BTreeMap;

use honeypot_core::{OpenChoice, OpenPoints, ReviewNote, TaskId};
use honeypot_engine::ReviewWords;
use serde::Deserialize;

use crate::api::private_drafts::{check_draft, sent_draft};
use crate::core::Core;
use crate::error::ApiResult;

/// See the module.
#[derive(Deserialize, Default)]
pub struct Words {
    /// `revision` of the review the human had before them.
    #[serde(default)]
    seen: Option<String>,
    /// What they wrote, without the comments the feedback also holds.
    #[serde(default)]
    message: Option<String>,
    #[serde(default)]
    comments: Vec<ReviewNote>,
    /// Name of a document of the task -> the version they had before them.
    #[serde(default)]
    documents: BTreeMap<String, u32>,
    /// What becomes of the points still open, with an approval.
    #[serde(default)]
    pub(super) open: Option<OpenChoice>,
    /// The revision of the review draft this answer comes from: it is emptied once the answer is
    /// in.
    #[serde(default)]
    draft: Option<u64>,
}

impl Words {
    /// An answer without a word, about this code.
    pub(in crate::api) fn about(seen: Option<String>) -> Self {
        Self {
            seen,
            ..Self::default()
        }
    }

    /// For something else than a review.
    pub(in crate::api) fn plain(self) -> ReviewWords {
        self.into_review(Vec::new(), None)
    }

    /// `points`: those they judged in this review.
    pub(in crate::api) fn into_review(
        self,
        points: Vec<u64>,
        open: Option<OpenPoints>,
    ) -> ReviewWords {
        ReviewWords {
            seen: self.seen,
            message: self.message,
            comments: self.comments,
            documents: self.documents,
            points,
            open,
        }
    }

    /// Refuses the answer when another device wrote in the draft since.
    pub(in crate::api) fn draft(&self, core: &Core, task: &TaskId) -> ApiResult<Draft> {
        if let Some(revision) = self.draft {
            check_draft(core, task, revision)?;
        }
        Ok(Draft(self.draft))
    }

    /// The message then the comments, as an agent reads them.
    pub(in crate::api) fn text(&self, core: &Core) -> String {
        let message = self.message.as_deref().map(str::trim);
        let mut parts: Vec<String> = Vec::new();
        parts.extend(message.filter(|m| !m.is_empty()).map(str::to_owned));
        if !self.comments.is_empty() {
            let locale = core.concierge.language();
            let title = "ui.review.comments.in_message";
            parts.push(honeypot_i18n::translate_in(&locale, title, &[]));
        }
        parts.extend(self.comments.iter().map(|comment| {
            let place = match comment.lines {
                None => comment.path.clone(),
                Some(lines) if lines.start == lines.end => {
                    format!("{}:{}", comment.path, lines.start)
                }
                Some(lines) => format!("{}:{}-{}", comment.path, lines.start, lines.end),
            };
            let code = comment.code.lines().map(|line| format!("\n      {line}"));
            let code: String = code.collect();
            let text = comment.text.replace('\n', "\n  ");
            match code.is_empty() {
                true => format!("- `{place}`\n  {text}"),
                false => format!("- `{place}`\n{code}\n\n  {text}"),
            }
        }));
        parts.join("\n\n")
    }
}

/// The draft an answer comes from.
#[must_use]
pub(in crate::api) struct Draft(Option<u64>);

impl Draft {
    /// The answer is in.
    pub(in crate::api) fn sent(self, core: &Core, task: &TaskId) {
        if let Some(revision) = self.0 {
            sent_draft(core, task, revision);
        }
    }
}
