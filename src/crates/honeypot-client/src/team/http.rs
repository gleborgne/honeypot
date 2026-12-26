//! [`TeamClient`] over the local API.

use reqwest::Method;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use super::*;
use crate::http::{HttpClient, segment};
use crate::remote::signed;

fn of_task(task: &TaskId, rest: &str) -> String {
    format!("/tasks/{}/{rest}", segment(task.as_str()))
}

fn read<T: DeserializeOwned>(text: &str) -> ClientResult<T> {
    serde_json::from_str(text).map_err(|e| ClientError::BadResponse(e.to_string()))
}

fn versions_query(which: &WhichVersions) -> String {
    match which {
        WhichVersions::Request(request) => format!("request={}", segment(request.as_str())),
        WhichVersions::Shared {
            execution,
            repo,
            path,
            between,
        } => {
            let mut query = format!(
                "execution={}&repo={}&path={}",
                segment(execution.as_str()),
                segment(repo),
                segment(path)
            );
            if let Some((left, right)) = between {
                query.push_str(&format!("&left={}&right={}", segment(left), segment(right)));
            }
            query
        }
    }
}

/// `request`: the failure the human read, when the service names it.
fn about(execution: &ExecutionId, request: Option<&RequestId>) -> Value {
    let mut body = json!({ "execution": execution });
    if let Some(request) = request {
        body["request"] = json!(request);
    }
    body
}

#[derive(Deserialize)]
struct Started {
    execution: ExecutionId,
}

impl HttpClient {
    /// What a service older than the teams has none of.
    fn team_or_none<T: DeserializeOwned>(&self, path: &str) -> ClientResult<Option<T>> {
        match self.send_raw(Method::GET, path, None)? {
            (200..=299, text) => read(&text),
            (404, text) if text.trim().is_empty() => Ok(None),
            (status, text) => Err(crate::api::error_from(status, &text)),
        }
    }
}

impl TeamClient for HttpClient {
    fn team_proposal(&self, task: &TaskId) -> ClientResult<Option<TeamProposal>> {
        self.team_or_none(&of_task(task, "team-proposal"))
    }

    fn answer_team(&self, task: &TaskId, answer: &TeamAnswer) -> ClientResult<ExecutionId> {
        let body = json!(answer);
        let path = of_task(task, "team-proposal");
        let started: Started = read(&self.send(Method::POST, &path, Some(&body))?)?;
        Ok(started.execution)
    }

    fn team(
        &self,
        task: &TaskId,
        execution: Option<&ExecutionId>,
    ) -> ClientResult<Option<TeamView>> {
        let mut path = of_task(task, "team");
        if let Some(run) = execution {
            path.push_str(&format!("?execution={}", segment(run.as_str())));
        }
        self.team_or_none(&path)
    }

    fn choose_for_agent(
        &self,
        task: &TaskId,
        execution: &ExecutionId,
        agent: &str,
        request: Option<&RequestId>,
        choice: TeamChoice,
    ) -> ClientResult<()> {
        let path = of_task(task, &format!("team/{}", segment(agent)));
        let mut body = about(execution, request);
        body["action"] = json!(choice);
        self.send(Method::POST, &path, Some(&body))?;
        Ok(())
    }

    fn choose_for_agent_from(
        &self,
        device: &DeviceRef,
        task: &TaskId,
        (execution, agent): (&ExecutionId, &str),
        request: &RequestId,
        choice: TeamChoice,
    ) -> ClientResult<()> {
        let path = of_task(task, &format!("team/{}", segment(agent)));
        let mut body = signed(about(execution, Some(request)), device);
        body["action"] = json!(choice);
        self.send(Method::POST, &path, Some(&body))?;
        Ok(())
    }

    fn restart_supervisor(
        &self,
        task: &TaskId,
        execution: &ExecutionId,
        request: Option<&RequestId>,
    ) -> ClientResult<()> {
        let path = of_task(task, "team/supervisor/restart");
        self.send(Method::POST, &path, Some(&about(execution, request)))?;
        Ok(())
    }

    fn versions(&self, task: &TaskId, which: &WhichVersions) -> ClientResult<VersionsView> {
        let path = of_task(task, &format!("team/versions?{}", versions_query(which)));
        read(&self.send(Method::GET, &path, None)?)
    }

    fn settle_versions(
        &self,
        task: &TaskId,
        request: &RequestId,
        action: &VersionAction,
    ) -> ClientResult<Option<MarkedFile>> {
        let mut body: Value = json!(action);
        body["request"] = json!(request);
        read(&self.send(Method::POST, &of_task(task, "team/versions"), Some(&body))?)
    }

    fn settle_versions_from(
        &self,
        device: &DeviceRef,
        task: &TaskId,
        request: &RequestId,
        action: &VersionAction,
    ) -> ClientResult<Option<MarkedFile>> {
        let mut body = signed(json!(action), device);
        body["request"] = json!(request);
        read(&self.send(Method::POST, &of_task(task, "team/versions"), Some(&body))?)
    }
}
