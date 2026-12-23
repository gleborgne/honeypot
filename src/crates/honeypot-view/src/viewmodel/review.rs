//! The review: its buttons and message, the proofs, the producers and `summary.md`.

use honeypot_client::*;
use honeypot_i18n::{tr, trf};

pub fn producer_label(producer: &Producer) -> String {
    match producer {
        Producer::You => tr("ui.artifact.by_you"),
        Producer::Agent(name) => name.clone(),
        Producer::Engine => tr("ui.artifact.by_engine"),
    }
}

/// A button of the review's action bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReviewButton {
    Approve,
    /// "Approve anyway": the agent reviewer asked for changes.
    ApproveAnyway,
    RequestChanges,
}

/// The review's two answers, main one first: "Approve" unless the agent reviewer asked for
/// changes, then "Ask for changes" leads and approving becomes secondary.
pub fn review_buttons(changes_requested: bool) -> [(ReviewButton, crate::style::BtnKind); 2] {
    use crate::style::BtnKind;
    if changes_requested {
        [
            (ReviewButton::RequestChanges, BtnKind::Primary),
            (ReviewButton::ApproveAnyway, BtnKind::Secondary),
        ]
    } else {
        [
            (ReviewButton::Approve, BtnKind::Primary),
            (ReviewButton::RequestChanges, BtnKind::Secondary),
        ]
    }
}

/// The message "Ask for changes" starts with: the blocking points of the agent reviewer, one
/// per line.
pub fn changes_message(points: &[String]) -> String {
    points
        .iter()
        .map(|p| p.trim())
        .filter(|p| !p.is_empty())
        .map(|p| format!("- {p}"))
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn proof_text(proof: &Proof) -> String {
    match proof {
        Proof::VerifiedBy(who) => {
            trf("ui.review.proof.verified_by", &[("who", who.clone())]).to_string()
        }
        Proof::AutoTest(name) => {
            trf("ui.review.proof.auto_test", &[("name", name.clone())]).to_string()
        }
        Proof::NotMet(who) => trf("ui.review.proof.not_met", &[("who", who.clone())]).to_string(),
        Proof::ToVerify => tr("ui.review.proof.to_verify"),
    }
}

#[cfg(test)]
mod tests;
