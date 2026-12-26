//! The code when an agent starts a point and when it finishes it: what a review shows as the
//! code of that point (spec §8 "Reviewing the result").

use serde::{Deserialize, Serialize};

use super::RepoMark;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PointEdge {
    /// An agent said it works on the point.
    Start,
    /// It is handled, or not to be done any more.
    End,
}

/// A snapshot of the repositories where the agent of a point works.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PointMark {
    /// The first id of the point.
    pub point: u64,
    /// From 1: each sending of the point is a round.
    pub round: u32,
    pub edge: PointEdge,
    /// The named worktree the agent works in; `None` for the folder of the run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<String>,
    /// Empty: the snapshot could not be taken. The code of that moment is gone.
    pub repos: Vec<RepoMark>,
    /// Where the point starts, when nobody said that they started it: the snapshot before.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub from: Vec<RepoMark>,
    /// The points that advanced in the same folder meanwhile: the code is theirs too.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mixed_with: Vec<u64>,
}
