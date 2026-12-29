//! The review of a work by another agent (spec §8 "A review by an agent"): what it would read and
//! cost, its start and its stop, and what becomes of each remark. The review itself is in the task
//! ([`BoardTask::agent_review`](crate::board::BoardTask::agent_review)).

use honeypot_core::agent_review::{AgentReview, ReviewCost, ReviewScope};
use honeypot_core::roles::{RoleFallback, RoleModel};
use honeypot_core::{ExecutionId, HarnessKind, ProjectId, TaskId};
use reqwest::Method;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value as Json, json};

use super::cache::{CachedClient, Key, Value};
use super::http::{HttpClient, segment};
use super::{ClientError, ClientResult, ServiceClient, api};

/// How many files there are to read.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
pub struct FilesToReview {
    pub all: usize,
    /// `None`: what the last batch changed is not known, or nothing.
    #[serde(default)]
    pub last_batch: Option<usize>,
}

/// Who would review, and the price of the last times.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct Reviewer {
    /// `None`: no account can review now.
    #[serde(default)]
    pub reviewer: Option<RoleModel>,
    /// Not on what the human chose for this role, and why.
    #[serde(default)]
    pub fallback: Option<RoleFallback>,
    /// `None`: unknown.
    #[serde(default)]
    pub cost: Option<ReviewCost>,
}

/// A model the agents already set can review with.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ReviewModel {
    #[serde(flatten)]
    pub model: RoleModel,
    #[serde(default)]
    pub recommended: bool,
    #[serde(default)]
    pub cost: Option<ReviewCost>,
}

/// What a review started now would read, with whom, at what price.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct ReviewOffer {
    /// Why none may start now: the code of the refusal, worded by `api.error.<code>`.
    #[serde(default)]
    pub refused: Option<String>,
    /// The run whose work would be read.
    #[serde(default)]
    pub reviewed: Option<ExecutionId>,
    /// Also right while a reviewer reads them.
    #[serde(default)]
    pub files: FilesToReview,
    #[serde(flatten)]
    pub who: Reviewer,
    #[serde(default)]
    pub models: Vec<ReviewModel>,
}

/// The option "a review at the end" of the launch.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct ReviewAtLaunch {
    /// The last answer of the human for this project.
    pub on: bool,
    #[serde(flatten)]
    pub who: Reviewer,
}

/// What a review is asked with.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReviewStart {
    /// Those that read together. Empty: the model of the role.
    pub readers: Vec<RoleModel>,
    pub scope: ReviewScope,
    /// What to look at, in the words of the human.
    pub instructions: Option<String>,
}

/// What the human decides of remarks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum RemarkAction {
    /// Sent to the agent that did the work.
    Fix,
    /// Points of the task, that wait for the human.
    KeepAsPoints,
    Dismiss {
        #[serde(skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
    },
}

/// How the remarks to fix left.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FixSent {
    /// With the refusal of the review that waited for the human.
    Review,
    /// To the agent still there.
    Agent,
    /// With a new run, from the work reviewed.
    Launch,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct RemarksDecided {
    pub review: AgentReview,
    /// The points the remarks became, in the order they were given.
    #[serde(default)]
    pub points: Vec<u64>,
    #[serde(default)]
    pub sent: Option<FixSent>,
    /// The run that corrects.
    #[serde(default)]
    pub execution: Option<ExecutionId>,
}

pub trait AgentReviewClient {
    /// `None` when the service is older than these reviews.
    fn review_offer(&self, task: &TaskId) -> ClientResult<Option<ReviewOffer>> {
        let _ = task;
        Ok(None)
    }
    /// The option of the launch window; `None` when the service is older.
    fn review_at_launch(&self, project: &ProjectId) -> ClientResult<Option<ReviewAtLaunch>> {
        let _ = project;
        Ok(None)
    }
    /// The range of the reviews already done with a model, `None` when fewer than three are known.
    /// Without a model: the one that would review.
    fn review_cost(
        &self,
        task: &TaskId,
        model: Option<&RoleModel>,
    ) -> ClientResult<Option<ReviewCost>> {
        let _ = (task, model);
        Ok(None)
    }
    fn start_agent_review(&self, task: &TaskId, start: &ReviewStart) -> ClientResult<AgentReview> {
        let _ = start;
        Err(ClientError::NotFound(task.to_string()))
    }
    /// `review`: the run of the review that was on the screen. Another one took its place: refused
    /// (`review_changed`).
    fn stop_agent_review(&self, task: &TaskId, review: &ExecutionId) -> ClientResult<AgentReview> {
        let _ = review;
        Err(ClientError::NotFound(task.to_string()))
    }
    /// Refused when a decision was already made on one of `remarks` (`remarks_handled`), and when
    /// `review`, the run of the review that was on the screen, is no longer the one of the task
    /// (`review_changed`): the same numbers would be other remarks.
    fn decide_remarks(
        &self,
        task: &TaskId,
        review: &ExecutionId,
        remarks: &[u32],
        action: &RemarkAction,
    ) -> ClientResult<RemarksDecided> {
        let _ = (review, remarks, action);
        Err(ClientError::NotFound(task.to_string()))
    }
}

// ---------------------------------------------------------------- HTTP

fn read<T: DeserializeOwned>(text: &str) -> ClientResult<T> {
    serde_json::from_str(text).map_err(|e| ClientError::BadResponse(e.to_string()))
}

fn path_of(task: &TaskId) -> String {
    format!("/tasks/{}/agent-review", segment(task.as_str()))
}

/// The harness and the model a cost is asked for.
type Asked = Option<(HarnessKind, Option<String>)>;

fn cost_path(task: &TaskId, asked: &Asked) -> String {
    let mut path = format!("{}/cost", path_of(task));
    if let Some((harness, model)) = asked {
        path.push_str(&format!("?harness={harness}"));
        if let Some(model) = model {
            path.push_str(&format!("&model={}", segment(model)));
        }
    }
    path
}

fn asked(model: Option<&RoleModel>) -> Asked {
    model.map(|m| (m.harness, m.model.clone()))
}

impl HttpClient {
    /// `None`: the service has no such route. The 404 of an unknown task has a body.
    pub(crate) fn get_if_known<T: DeserializeOwned>(&self, path: &str) -> ClientResult<Option<T>> {
        match self.send_raw(Method::GET, path, None)? {
            (200..=299, text) => read(&text).map(Some),
            (404, text) if text.trim().is_empty() => Ok(None),
            (status, text) => Err(api::error_from(status, &text)),
        }
    }
}

impl AgentReviewClient for HttpClient {
    fn review_offer(&self, task: &TaskId) -> ClientResult<Option<ReviewOffer>> {
        self.get_if_known(&path_of(task))
    }

    fn review_at_launch(&self, project: &ProjectId) -> ClientResult<Option<ReviewAtLaunch>> {
        let project = segment(project.as_str());
        self.get_if_known(&format!("/projects/{project}/agent-review"))
    }

    fn review_cost(
        &self,
        task: &TaskId,
        model: Option<&RoleModel>,
    ) -> ClientResult<Option<ReviewCost>> {
        let cost = self.get_if_known::<Option<ReviewCost>>(&cost_path(task, &asked(model)))?;
        Ok(cost.flatten())
    }

    fn start_agent_review(&self, task: &TaskId, start: &ReviewStart) -> ClientResult<AgentReview> {
        let body = json!({
            // What a service that knows one reviewer only reads.
            "model": start.readers.first(),
            "readers": start.readers,
            "scope": start.scope,
            "instructions": start.instructions,
        });
        read(&self.send(Method::POST, &path_of(task), Some(&body))?)
    }

    fn stop_agent_review(&self, task: &TaskId, review: &ExecutionId) -> ClientResult<AgentReview> {
        let path = format!("{}?review={}", path_of(task), segment(review.as_str()));
        read(&self.send(Method::DELETE, &path, None)?)
    }

    fn decide_remarks(
        &self,
        task: &TaskId,
        review: &ExecutionId,
        remarks: &[u32],
        action: &RemarkAction,
    ) -> ClientResult<RemarksDecided> {
        let mut body: Json = json!(action);
        body["review"] = json!(review);
        body["ids"] = json!(remarks);
        let path = format!("{}/remarks", path_of(task));
        read(&self.send(Method::POST, &path, Some(&body))?)
    }
}

// ---------------------------------------------------------------- cache

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) enum ReviewKey {
    Offer(TaskId),
    AtLaunch(ProjectId),
    Cost(TaskId, Asked),
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum ReviewValue {
    Offer(Box<Option<ReviewOffer>>),
    AtLaunch(Box<Option<ReviewAtLaunch>>),
    Cost(Option<ReviewCost>),
}

pub(crate) fn fetch(client: &dyn ServiceClient, key: &ReviewKey) -> ClientResult<ReviewValue> {
    Ok(match key {
        ReviewKey::Offer(task) => ReviewValue::Offer(Box::new(client.review_offer(task)?)),
        ReviewKey::AtLaunch(project) => {
            ReviewValue::AtLaunch(Box::new(client.review_at_launch(project)?))
        }
        ReviewKey::Cost(task, asked) => {
            let model = asked.clone().map(|(harness, model)| RoleModel {
                harness,
                model,
                effort: None,
            });
            ReviewValue::Cost(client.review_cost(task, model.as_ref())?)
        }
    })
}

impl CachedClient {
    fn read_review<T>(
        &self,
        key: ReviewKey,
        pick: impl FnOnce(&ReviewValue) -> Option<T>,
    ) -> ClientResult<T> {
        self.read(Key::AgentReview(key), |value| match value {
            Value::AgentReview(value) => pick(value),
            _ => None,
        })
    }
}

impl AgentReviewClient for CachedClient {
    fn review_offer(&self, task: &TaskId) -> ClientResult<Option<ReviewOffer>> {
        self.read_review(ReviewKey::Offer(task.clone()), |value| match value {
            ReviewValue::Offer(offer) => Some(offer.as_ref().clone()),
            _ => None,
        })
    }

    fn review_at_launch(&self, project: &ProjectId) -> ClientResult<Option<ReviewAtLaunch>> {
        self.read_review(ReviewKey::AtLaunch(project.clone()), |value| match value {
            ReviewValue::AtLaunch(option) => Some(option.as_ref().clone()),
            _ => None,
        })
    }

    fn review_cost(
        &self,
        task: &TaskId,
        model: Option<&RoleModel>,
    ) -> ClientResult<Option<ReviewCost>> {
        let key = ReviewKey::Cost(task.clone(), asked(model));
        self.read_review(key, |value| match value {
            ReviewValue::Cost(cost) => Some(*cost),
            _ => None,
        })
    }

    fn start_agent_review(&self, task: &TaskId, start: &ReviewStart) -> ClientResult<AgentReview> {
        self.wrote(self.inner().start_agent_review(task, start))
    }

    fn stop_agent_review(&self, task: &TaskId, review: &ExecutionId) -> ClientResult<AgentReview> {
        self.wrote(self.inner().stop_agent_review(task, review))
    }

    fn decide_remarks(
        &self,
        task: &TaskId,
        review: &ExecutionId,
        remarks: &[u32],
        action: &RemarkAction,
    ) -> ClientResult<RemarksDecided> {
        let decided = self.inner().decide_remarks(task, review, remarks, action);
        self.wrote(decided)
    }
}

#[cfg(test)]
mod tests;
