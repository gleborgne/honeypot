//! The work of a task left its branch: merged into the main one, or proposed on the site of
//! the repository.

use serde::{Deserialize, Serialize};

use crate::Actor;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkDelivered {
    /// The name of the repository, as the places of the task show it.
    pub place: String,
    pub branch: String,
    pub how: Delivery,
    /// Who did it in HoneyPot. Absent when HoneyPot only saw that it was done: by an agent, or
    /// by the human with another tool.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<Actor>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Delivery {
    Merged {
        into: String,
        /// The last commit of the branch at that time: merging the same work twice is one event.
        commit: String,
    },
    PullRequest {
        url: String,
    },
}

impl WorkDelivered {
    /// The address of the pull request, when it is one.
    pub fn pull_request(&self) -> Option<&str> {
        match &self.how {
            Delivery::PullRequest { url } => Some(url),
            Delivery::Merged { .. } => None,
        }
    }
}
