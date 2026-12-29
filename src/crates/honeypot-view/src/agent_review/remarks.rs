//! The remarks of a review: what each says, what is ticked, and what became of it.

use std::collections::BTreeSet;

use honeypot_client::ClientError;
use honeypot_client::board::BoardTask;
use honeypot_core::agent_review::{
    AgentReview, HandledRemark, Remark, RemarkOutcome, RemarkSeverity,
};
use honeypot_core::{ExecutionId, NoteLines, NoteSide};
use honeypot_i18n::{tr, trf, trn};

use super::reader_name;
use crate::points::{point_name, state_icon, state_word, worded};
use crate::review_comments::line_text;
use crate::review_places::Lost;
use crate::style::AppIcon;
use crate::thread::listed;

/// The remarks the three buttons are about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ticks {
    review: ExecutionId,
    ids: BTreeSet<u32>,
}

impl Ticks {
    /// The grave and the medium ones, unless the human said otherwise for this review. A remark
    /// already decided is never ticked.
    pub fn of(review: &AgentReview, kept: Option<&Self>) -> Self {
        let kept = kept.filter(|ticks| ticks.review == review.execution);
        let ticked = |remark: &&Remark| match kept {
            Some(ticks) => ticks.ids.contains(&remark.id),
            None => remark.severity.is_chosen_at_first(),
        };
        Self {
            review: review.execution.clone(),
            ids: review.open_remarks().filter(ticked).map(|r| r.id).collect(),
        }
    }

    /// What is ticked on `shown`, the review that was on the screen when the human pressed. `None`:
    /// another one took its place, and its remarks have the same numbers. Nothing leaves, and the
    /// screen says [`replaced`].
    pub fn on_screen(task: &BoardTask, shown: &ExecutionId, kept: Option<&Self>) -> Option<Self> {
        let review = task.agent_review.as_deref()?;
        (review.execution == *shown).then(|| Self::of(review, kept))
    }

    pub fn toggle(&mut self, remark: u32) {
        if !self.ids.remove(&remark) {
            self.ids.insert(remark);
        }
    }

    pub fn has(&self, remark: u32) -> bool {
        self.ids.contains(&remark)
    }

    pub fn ids(&self) -> Vec<u32> {
        self.ids.iter().copied().collect()
    }

    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }
}

/// Another review took the place of the one on the screen: the words of the service for it.
pub fn replaced() -> String {
    let error = ClientError::Api {
        code: "review_changed".into(),
        message: "another review took its place".into(),
    };
    error.to_string()
}

/// What a click on the place of a remark opens, in the changes of the task.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RemarkTarget {
    Code {
        repo: Option<String>,
        path: String,
        /// Of the new version. `None`: the whole file.
        line: Option<u32>,
    },
    /// The success criterion, from 1.
    Criterion(u32),
}

/// The file of the remark is no longer in the changes.
pub fn place_lost(why: Lost, path: &str) -> String {
    let key = match why {
        Lost::Gone => "ui.agent_review.place.gone",
        Lost::Several => "ui.agent_review.place.several",
    };
    trf(key, &[("path", path.to_owned())])
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemarkLink {
    pub icon: AppIcon,
    /// "src/search.ts, line 31", "Criterion 2: The search works by name".
    pub text: String,
    pub hint: String,
    pub opens: RemarkTarget,
}

/// What the human decided of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BecameOf {
    pub icon: AppIcon,
    /// "Point 14, to check", "Dismissed: translated with the texts".
    pub text: String,
    /// The point to open.
    pub point: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemarkRow {
    pub id: u32,
    pub title: String,
    /// "Claude Opus": who made it, when several agents reviewed.
    pub by: Option<String>,
    pub text: Option<String>,
    pub severity: RemarkSeverity,
    /// "serious", "medium", "minor".
    pub severity_word: String,
    pub link: Option<RemarkLink>,
    /// "no place": nothing says what it is about.
    pub unplaced: Option<String>,
    pub ticked: bool,
    /// `None`: still to decide, it has a box to tick.
    pub became: Option<BecameOf>,
    /// What a screen reader says of the box: "Remark 1, serious: The search forgets accents".
    pub label: String,
}

fn severity_word(severity: RemarkSeverity) -> String {
    tr(match severity {
        RemarkSeverity::Grave => "ui.agent_review.severity.grave",
        RemarkSeverity::Medium => "ui.agent_review.severity.medium",
        RemarkSeverity::Light => "ui.agent_review.severity.light",
    })
}

pub(super) fn rows(task: &BoardTask, review: &AgentReview, ticks: &Ticks) -> Vec<RemarkRow> {
    let row = |remark: &Remark| {
        let severity = severity_word(remark.severity);
        let title = remark.title.trim().to_owned();
        let link = link(task, remark);
        let args = [
            ("n", remark.id.to_string()),
            ("severity", severity.clone()),
            ("title", title.clone()),
        ];
        RemarkRow {
            id: remark.id,
            by: (remark.by.as_ref()).and_then(|run| reader_name(review, run)),
            label: trf("ui.agent_review.remark", &args),
            title,
            text: worded(Some(&remark.text)).map(str::to_owned),
            severity: remark.severity,
            severity_word: severity,
            unplaced: link.is_none().then(|| tr("ui.agent_review.unplaced")),
            link,
            ticked: ticks.has(remark.id),
            became: review.outcome_of(remark.id).map(|h| became(task, h)),
        }
    };
    review.remarks.iter().map(row).collect()
}

fn link(task: &BoardTask, remark: &Remark) -> Option<RemarkLink> {
    if let Some(place) = &remark.place {
        let lines = place.lines.map(|lines| NoteLines {
            side: NoteSide::New,
            start: lines.start,
            end: lines.end,
        });
        let mut words = vec![place.path.clone()];
        words.extend(lines.map(line_text));
        // One repository needs no name.
        let repo = place.repo.clone().filter(|_| task.projects.len() > 1);
        words.extend(repo);
        let hint = match lines {
            Some(lines) => trf(
                "ui.points.place.open.code",
                &[
                    ("name", place.path.clone()),
                    ("line", lines.start.to_string()),
                ],
            ),
            None => trf("ui.points.place.open.file", &[("name", place.path.clone())]),
        };
        return Some(RemarkLink {
            icon: AppIcon::CodePlace,
            text: words.join(", "),
            hint,
            opens: RemarkTarget::Code {
                repo: place.repo.clone(),
                path: place.path.clone(),
                line: place.lines.map(|lines| lines.start),
            },
        });
    }
    let criterion = remark.criterion.filter(|n| *n > 0)?;
    Some(RemarkLink {
        icon: AppIcon::Verified,
        text: criterion_text(task, criterion),
        hint: tr("ui.agent_review.open_criterion"),
        opens: RemarkTarget::Criterion(criterion),
    })
}

/// "Criterion 2: The search works by name". `criterion`: from 1.
pub(super) fn criterion_text(task: &BoardTask, criterion: u32) -> String {
    let n = ("n", criterion.to_string());
    let text = (criterion as usize)
        .checked_sub(1)
        .and_then(|at| task.success_criteria.get(at));
    match worded(text.map(String::as_str)) {
        Some(text) => trf("ui.agent_review.criterion", &[n, ("text", text.to_owned())]),
        None => trf("ui.agent_review.criterion_only", &[n]),
    }
}

/// The point says the rest: sent, answered, found good. Nothing of it is copied in the review.
fn became(task: &BoardTask, handled: &HandledRemark) -> BecameOf {
    match &handled.outcome {
        RemarkOutcome::Point { point } => {
            let known = task.points.iter().find(|p| p.is(*point));
            let (icon, text) = match known {
                Some(known) => {
                    let state = state_word(known.state).to_lowercase();
                    let args = [("point", point_name(known.number)), ("state", state)];
                    let text = trf("ui.agent_review.became.point", &args);
                    (state_icon(known.state), text)
                }
                None => (AppIcon::Points, tr("ui.agent_review.became.some_point")),
            };
            BecameOf {
                icon,
                text,
                point: Some(*point),
            }
        }
        RemarkOutcome::Dismissed { reason } => BecameOf {
            icon: AppIcon::Kept,
            text: match worded(reason.as_deref()) {
                Some(why) => trf(
                    "ui.agent_review.became.dismissed_because",
                    &[("why", why.to_owned())],
                ),
                None => tr("ui.agent_review.became.dismissed"),
            },
            point: None,
        },
    }
}

/// The three gestures, under the remarks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemarkActions {
    /// The review they are about, given back with the gesture.
    pub review: ExecutionId,
    /// "Have 2 remarks fixed".
    pub fix: String,
    pub keep: String,
    pub dismiss: String,
    /// Something is ticked. Else none can be pressed, and "Review" is the dark button.
    pub ready: bool,
    /// "These three buttons act on the ticked remarks. Number 3 stays here."
    pub hint: String,
}

/// `None`: every remark was decided.
pub(super) fn actions(review: &AgentReview, ticks: &Ticks) -> Option<RemarkActions> {
    let open: Vec<u32> = review.open_remarks().map(|remark| remark.id).collect();
    if open.is_empty() {
        return None;
    }
    let ready = !ticks.is_empty();
    let rest: Vec<String> = open
        .iter()
        .filter(|id| !ticks.has(**id))
        .map(u32::to_string)
        .collect();
    let stays = match rest.len() {
        0 => None,
        1 => Some("ui.agent_review.stays.one_left"),
        _ => Some("ui.agent_review.stays.some_left"),
    };
    let hint = match (ready, stays) {
        (false, _) => tr("ui.agent_review.tick_one"),
        (true, None) => tr("ui.agent_review.on_ticked"),
        (true, Some(key)) => {
            let stays = trf(key, &[("numbers", listed(&rest))]);
            format!("{} {stays}", tr("ui.agent_review.on_ticked"))
        }
    };
    Some(RemarkActions {
        review: review.execution.clone(),
        fix: match ticks.ids.len() {
            0 => tr("ui.agent_review.fix"),
            n => trn("ui.agent_review.fix_n", n),
        },
        keep: tr("ui.agent_review.keep"),
        dismiss: tr("ui.agent_review.dismiss"),
        ready,
        hint,
    })
}

/// "Dismiss" asks why, and goes on without an answer: see [`crate::points::reason`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DismissRemarks {
    /// "Dismiss 2 remarks".
    pub title: String,
    pub placeholder: String,
    pub save: String,
    pub cancel: String,
}

pub fn dismiss_form(ticks: &Ticks) -> DismissRemarks {
    DismissRemarks {
        title: trn("ui.agent_review.dismiss_n", ticks.ids.len()),
        placeholder: tr("ui.points.drop.why"),
        save: tr("ui.agent_review.dismiss"),
        cancel: tr("ui.agent_review.window.cancel"),
    }
}
