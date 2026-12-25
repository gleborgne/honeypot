//! The success criteria of the task, with what a reviewing agent said of each. It is its opinion:
//! no word here lets one think that the human reviewed them.

use honeypot_core::review_guide::ReviewCriterion;
use honeypot_i18n::{tr, trf};

use super::Review;
use crate::points::worded;
use crate::style::AppIcon;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CriteriaList {
    /// "Criteria".
    pub title: String,
    /// "3 of 3 met, according to Reader".
    pub count: String,
    pub rows: Vec<CriterionRow>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CriterionRow {
    pub text: String,
    /// What the agent says. `None`: no agent looked at it.
    pub passed: Option<bool>,
    pub icon: AppIcon,
    /// "Met, according to Reader", "No agent looked at it".
    pub said: String,
    /// Markdown, as the agent wrote it.
    pub note: Option<String>,
    /// "Points 11 and 14", and their ids to open them. On the screen of a request, only the
    /// other points.
    pub points: Option<(String, Vec<u64>)>,
}

pub(super) fn criteria(review: &Review<'_>) -> Option<CriteriaList> {
    let all = &review.guide.criteria;
    if all.is_empty() {
        return None;
    }
    let passed = |c: &&ReviewCriterion| c.verdict.as_ref().is_some_and(|v| v.passed);
    let met = all.iter().filter(passed).count();
    let looked = all.iter().any(|c| c.verdict.is_some());
    let mut args = vec![("n", met.to_string()), ("total", all.len().to_string())];
    let count = match (looked, only_reviewer(review)) {
        (false, _) => tr("ui.guided.criterion.nobody"),
        (true, Some(who)) => {
            args.push(("who", who));
            trf("ui.guided.criteria.met_by", &args)
        }
        (true, None) => trf("ui.guided.criteria.met", &args),
    };
    Some(CriteriaList {
        title: tr("ui.guided.criteria"),
        count,
        rows: all.iter().map(|c| row(review, c)).collect(),
    })
}

/// The agent that judged the criteria, when it is the same for all.
pub(super) fn only_reviewer(review: &Review<'_>) -> Option<String> {
    let verdicts = review.guide.criteria.iter();
    let mut names = verdicts.filter_map(|c| c.verdict.as_ref().map(|v| &v.by));
    let first = names.next()?;
    names.all(|name| name == first).then(|| first.clone())
}

pub(super) fn row(review: &Review<'_>, criterion: &ReviewCriterion) -> CriterionRow {
    let verdict = criterion.verdict.as_ref();
    let (icon, said) = match verdict {
        None => (AppIcon::CircleTodo, tr("ui.guided.criterion.nobody")),
        Some(verdict) => {
            let who = ("who", verdict.by.clone());
            match verdict.passed {
                true => (AppIcon::Check, trf("ui.guided.criterion.met", &[who])),
                false => (AppIcon::Close, trf("ui.guided.criterion.not_met", &[who])),
            }
        }
    };
    let points = &criterion.points;
    CriterionRow {
        text: criterion.text.clone(),
        passed: verdict.map(|v| v.passed),
        icon,
        said,
        note: verdict.and_then(|v| worded(v.note.as_deref()).map(str::to_owned)),
        points: (!points.is_empty()).then(|| {
            let key = match points.len() {
                1 => "ui.logbook.fact.point",
                _ => "ui.logbook.fact.points",
            };
            let numbers = ("numbers", review.listed(points));
            (trf(key, &[numbers]), points.clone())
        }),
    }
}
