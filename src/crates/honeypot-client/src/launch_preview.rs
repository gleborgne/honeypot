//! What a launch would do, before it is asked for (spec §7 "Before launch"): its steps, what
//! keeps it from finishing, and where it can end instead.

use honeypot_config::launch_plan::LaunchStep;
use honeypot_core::{LaunchEnd, ProjectId};
use honeypot_i18n::translate;
use serde::Deserialize;
use serde_json::json;

use super::cache::{CachedClient, Key, Value};
use super::http::{HttpClient, mode_name};
use super::{ClientError, ClientResult, WorkMode};

/// The choices of a launch.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LaunchQuestion {
    pub harness: Option<honeypot_core::HarnessKind>,
    /// The projects of the task, the main one first.
    pub projects: Vec<ProjectId>,
    pub orchestration: String,
    pub mode: WorkMode,
    /// Empty = all of them.
    pub repos: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
pub struct LaunchPreview {
    /// Every step in order, nested recipes included.
    pub steps: Vec<LaunchStep>,
    pub repos: Vec<LaunchRepo>,
    /// The steps certain to fail, once per repository. Empty = the run can start.
    #[serde(default)]
    pub problems: Vec<LaunchProblem>,
    /// With problems: the last human review where the run can end instead.
    #[serde(default)]
    pub end: Option<LaunchEnd>,
    /// The harness quotas used up now: agents wait for them, the launch is not refused.
    #[serde(default)]
    pub paused: Vec<String>,
    /// The accounts its agents work under: what is left of them is worth a word.
    #[serde(default)]
    pub quotas: Vec<LaunchQuota>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
pub struct LaunchQuota {
    /// `claude`, `claude/work`.
    pub quota: String,
    #[serde(default)]
    pub agents: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct LaunchRepo {
    pub name: String,
    /// The branch checked out now.
    #[serde(default)]
    pub branch: Option<String>,
    /// The commit the run starts from, shortened; a service older than this does not say.
    #[serde(default)]
    pub commit: Option<String>,
}

/// A step certain to fail: which one, where, and what is missing.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
pub struct LaunchProblem {
    pub step: String,
    #[serde(default)]
    pub repo: String,
    /// The reason, by its stable name (`no_remote`, `missing_program`…).
    pub missing: String,
    /// The site or the program the reason is about.
    #[serde(default)]
    pub name: String,
}

impl LaunchProblem {
    /// What is missing and what to do, without the step nor the repository.
    pub fn reason(&self) -> String {
        let key = format!("ui.launch_checks.missing.{}", self.missing);
        let text = translate(&key, &[("name", self.name.clone())]);
        // A reason this app does not know (a newer service).
        if text == key {
            return translate("ui.launch_checks.missing.other", &[]);
        }
        text
    }
}

pub trait LaunchPreviewClient {
    /// Starts nothing and changes nothing.
    fn launch_preview(&self, question: &LaunchQuestion) -> ClientResult<LaunchPreview> {
        let _ = question;
        Err(ClientError::NotFound("launch-preview".into()))
    }
}

impl LaunchPreviewClient for HttpClient {
    fn launch_preview(&self, question: &LaunchQuestion) -> ClientResult<LaunchPreview> {
        let repos = (!question.repos.is_empty()).then_some(&question.repos);
        self.post(
            "/launch-preview",
            &json!({
                "projects": question.projects,
                "orchestration": question.orchestration,
                "harness": question.harness,
                "mode": mode_name(question.mode),
                "repos": repos,
            }),
        )
    }
}

impl LaunchPreviewClient for CachedClient {
    fn launch_preview(&self, question: &LaunchQuestion) -> ClientResult<LaunchPreview> {
        self.read(Key::LaunchPreview(question.clone()), |v| match v {
            Value::LaunchPreview(x) => Some(x.as_ref().clone()),
            _ => None,
        })
    }
}
