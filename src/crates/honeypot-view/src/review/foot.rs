//! The bottom of a review: what is left, over the two buttons, and the other gestures.

use honeypot_i18n::{tr, trn};

use super::Review;
use super::open_points::open_title;
use crate::board::full_stop;
use crate::style::{AppIcon, BtnKind};
use crate::viewmodel::{QuickReview, quick_review};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Foot {
    /// What the reviewing agent asks to fix, or that no agent gave its opinion.
    pub notice: Option<String>,
    /// "3 requests are left to review. Approving accepts them." `None` without any request.
    pub text: Option<String>,
    /// [`super::approve`]. "Approve anyway" over an agent that asks for changes.
    pub approve: Button,
    /// The reviewing agent asks for changes: approving goes against it.
    pub approve_anyway: bool,
    /// Opens [`super::corrections_panel`].
    pub corrections: Button,
    /// "Other gestures", the tooltip of the menu.
    pub other: String,
    pub menu: Vec<MenuLine>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Button {
    /// The short one on a narrow screen.
    pub label: String,
    pub look: BtnKind,
    pub enabled: bool,
    /// Why it is off.
    pub why: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FootGesture {
    /// The description of the pull request (`crate::pull_request`).
    CopyAsText,
    /// Rejects, and goes back to the checkpoint: asks first.
    Rollback,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MenuLine {
    pub kind: FootGesture,
    pub icon: AppIcon,
    pub label: String,
    /// It throws work away: drawn as a danger.
    pub danger: bool,
}

pub fn foot(review: &Review<'_>) -> Foot {
    let tally = review.tally();
    let redo = tally.redo > 0;
    // A decision counts what the service has: it waits for the opinion on its way.
    let ready = !review.writing.is_judging();
    let dark = |yes: bool| match yes {
        true => BtnKind::Primary,
        false => BtnKind::Secondary,
    };
    let stops = review.writing.stops();
    let opinion = opinion(review);
    let blocked = opinion.is_blocked();
    let mut menu = vec![MenuLine {
        kind: FootGesture::CopyAsText,
        icon: AppIcon::CopyAsText,
        label: tr("ui.pr.title"),
        danger: false,
    }];
    menu.extend(review.rollback.then(|| MenuLine {
        kind: FootGesture::Rollback,
        icon: AppIcon::Rollback,
        label: tr("ui.review.rollback"),
        danger: true,
    }));
    Foot {
        notice: notice(review, &opinion),
        text: text(review),
        approve: Button {
            label: tr(match blocked {
                true => "ui.review.approve_anyway",
                false => "ui.guided.approve",
            }),
            look: dark(tally.to_check == 0 && !blocked && (!redo || stops)),
            enabled: ready,
            why: None,
        },
        approve_anyway: blocked,
        corrections: Button {
            label: tr(match review.narrow {
                true => "ui.guided.corrections.short",
                false => "ui.review.request_changes",
            }),
            look: dark((redo || blocked && tally.to_check == 0) && !stops),
            enabled: ready && !stops,
            why: stops.then(|| tr("ui.guided.refused.stops")),
        },
        other: tr("ui.guided.other"),
        menu,
    }
}

/// What the reviewing agents say of an approval: the one of the recipe, then the one the human
/// asked for. One that says no is enough.
fn opinion(review: &Review<'_>) -> QuickReview {
    let verdict = quick_review(review.verdict);
    if verdict.is_blocked() {
        return verdict;
    }
    let request = review.guide.request.as_ref();
    match crate::agent_review::stands_against(review.task, request) {
        Some(sentence) => QuickReview::Blocked { sentence },
        None => verdict,
    }
}

fn notice(review: &Review<'_>, opinion: &QuickReview) -> Option<String> {
    let absent = matches!(opinion, QuickReview::NoVerdict);
    // The review the human asked an agent for is an opinion too.
    let request = review.guide.request.as_ref();
    let given = absent && crate::agent_review::in_guided_review(review.task, request).is_some();
    opinion.notice().filter(|_| !given)
}

fn text(review: &Review<'_>) -> Option<String> {
    let tally = review.tally();
    if review.guide.requests.is_empty() {
        return None;
    }
    let left = |key: &str| (tally.to_check > 0).then(|| trn(key, tally.to_check));
    if review.writing.is_typing() {
        return left("ui.guided.left");
    }
    if tally.redo > 0 {
        let leaves = trn("ui.guided.leaves", tally.redo);
        return Some(match left("ui.guided.stays") {
            Some(stays) => format!("{leaves} {stays}"),
            None => leaves,
        });
    }
    left("ui.guided.left.accepts").or_else(|| {
        let open = review.open_points();
        Some(match open.is_empty() {
            true => tr("ui.guided.all_seen"),
            false => full_stop(&open_title(review, &open)),
        })
    })
}
