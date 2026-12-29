use serde::Serialize;
use ts_rs::TS;

use honeypot_core::PlanStatus;
use honeypot_view::thread::request_standing::{RequestStage, RequestStanding};

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct RequestStandingView {
    pub title: String,
    pub when: String,
    pub lines: Vec<(String, String)>,
    pub now_detail: Option<String>,
    pub running: bool,
    pub waiting: bool,
    pub stages: Option<String>,
    pub steps: Vec<RequestStageView>,
    pub team: Vec<(String, String)>,
    pub history: Option<String>,
    pub earlier: Vec<(String, String, String)>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct RequestStageView {
    pub title: String,
    pub detail: Option<String>,
    pub duration: Option<String>,
    pub marker: String,
    pub done: bool,
    pub link: Option<RequestStepLink>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct RequestStepLink {
    pub execution: String,
    pub agent: String,
    pub seq: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct RequestStepView {
    pub evidence: Vec<(String, String)>,
}

impl From<RequestStanding> for RequestStandingView {
    fn from(view: RequestStanding) -> Self {
        let hide = |text: String| crate::paths::without_folders(&text);
        Self {
            title: view.title,
            when: view.when,
            lines: view
                .lines
                .into_iter()
                .map(|(label, text)| (label, hide(text)))
                .collect(),
            now_detail: view.now_detail,
            running: view.running,
            waiting: view.waiting,
            stages: view.stages,
            steps: view.steps.into_iter().map(Into::into).collect(),
            team: view
                .team
                .into_iter()
                .map(|(name, line)| (name, hide(line)))
                .collect(),
            history: view.history,
            earlier: view
                .earlier
                .into_iter()
                .map(|(title, detail, result)| (hide(title), detail, hide(result)))
                .collect(),
        }
    }
}

impl From<RequestStage> for RequestStageView {
    fn from(step: RequestStage) -> Self {
        Self {
            title: crate::paths::without_folders(&step.title),
            detail: step
                .detail
                .map(|detail| crate::paths::without_folders(&detail)),
            duration: step.duration,
            marker: step.marker,
            done: step.status == PlanStatus::Completed,
            link: step.link.map(|link| RequestStepLink {
                execution: link.agent.execution.to_string(),
                agent: link.agent.agent,
                seq: link.seq.to_string(),
            }),
        }
    }
}
