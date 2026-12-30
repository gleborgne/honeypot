//! [`BoardClient`](super::BoardClient) over the service's HTTP API.

use std::time::Duration;

use super::*;
use crate::http::{HttpClient, segment};
use crate::{ClientError, ClientResult, OutgoingMessage, api};
use honeypot_core::{AgentRef, ItemStatus, RequestId, TaskId};
use reqwest::Method;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

impl HttpClient {
    pub(crate) fn write_message(&self, task: &TaskId, body: &Value) -> ClientResult<Written> {
        let path = format!("{}/messages", task_path(task));
        parse(&self.send_within(Method::POST, &path, Some(body), WRITE_TIMEOUT)?)
    }
}

fn task_path(task: &TaskId) -> String {
    format!("/tasks/{}", segment(task.as_str()))
}

fn item_path(task: &TaskId, document: &str, item: &str) -> String {
    format!(
        "{}/documents/{}/items/{}",
        task_path(task),
        segment(document),
        segment(item)
    )
}

/// How many thread entries a screen shows; what waits for the human comes whatever its age.
const THREAD_LIMIT: usize = 300;

/// A message may create the folder of its agent again, with the setup of the repository.
const WRITE_TIMEOUT: Duration = Duration::from_secs(11 * 60);

#[derive(Deserialize)]
struct Created {
    id: TaskId,
}

#[derive(Deserialize)]
struct Accepted {
    task: TaskId,
}

fn parse<T: DeserializeOwned>(text: &str) -> ClientResult<T> {
    serde_json::from_str(text).map_err(|e| ClientError::BadResponse(e.to_string()))
}

impl BoardClient for HttpClient {
    fn add_point(
        &self,
        task: &TaskId,
        text: &str,
        review: bool,
        replaces: Option<u64>,
    ) -> ClientResult<()> {
        self.send(
            Method::POST,
            &format!("{}/points", task_path(task)),
            Some(&json!({"text":text,"review":review,"replaces":replaces})),
        )?;
        Ok(())
    }
    fn review_points(
        &self,
        task: &TaskId,
        request: &RequestId,
        points: &[u64],
        comment: &str,
        words: ReviewWords,
    ) -> ClientResult<()> {
        self.send(
            Method::POST,
            &format!("{}/points/review", task_path(task)),
            Some(&words.join(json!({"request":request,"points":points,"comment":comment}))),
        )?;
        Ok(())
    }

    fn board(&self) -> ClientResult<Vec<BoardTask>> {
        self.get("/tasks?include_closed=true")
    }

    fn board_task(&self, task: &TaskId) -> ClientResult<BoardTask> {
        self.get(&task_path(task))
    }

    fn add_task(&self, new: NewTask) -> ClientResult<TaskId> {
        let body = json!({
            "title": new.title,
            "description": new.description,
            "projects": new.links.projects,
            "groups": new.links.groups,
            "external_content": new.ticket_url.is_some(),
            "ticket_url": new.ticket_url,
        });
        let text = self.send(Method::POST, "/tasks", Some(&body))?;
        Ok(parse::<Created>(&text)?.id)
    }

    fn change_task(&self, task: &TaskId, change: TaskChange) -> ClientResult<()> {
        let mut body = serde_json::Map::new();
        if let Some(title) = change.title {
            body.insert("title".into(), json!(title));
        }
        if let Some(description) = change.description {
            body.insert("description".into(), json!(description));
        }
        if let Some(criteria) = change.criteria {
            body.insert("success_criteria".into(), json!(criteria));
        }
        self.send(Method::PATCH, &task_path(task), Some(&body.into()))?;
        Ok(())
    }

    fn accept_proposal(&self, proposal: &RequestId) -> ClientResult<TaskId> {
        let path = format!("/proposals/{}/accept", segment(proposal.as_str()));
        let text = self.send(Method::POST, &path, Some(&json!({})))?;
        Ok(parse::<Accepted>(&text)?.task)
    }

    fn link_task(&self, task: &TaskId, links: Links) -> ClientResult<()> {
        self.send(
            Method::PUT,
            &format!("{}/projects", task_path(task)),
            Some(&json!({ "projects": links.projects, "groups": links.groups })),
        )?;
        Ok(())
    }

    fn schedule_task(
        &self,
        task: &TaskId,
        at: &str,
        options: crate::LaunchOptions,
    ) -> ClientResult<()> {
        self.schedule(task, at, &options)
    }

    fn unschedule_task(&self, task: &TaskId) -> ClientResult<()> {
        self.send(
            Method::DELETE,
            &format!("{}/schedule", task_path(task)),
            None,
        )?;
        Ok(())
    }

    fn add_dependency(&self, task: &TaskId, on: &TaskId) -> ClientResult<()> {
        let path = format!("{}/dependencies/{}", task_path(task), segment(on.as_str()));
        self.send(Method::PUT, &path, None)?;
        Ok(())
    }

    fn remove_dependency(&self, task: &TaskId, on: &TaskId) -> ClientResult<()> {
        let path = format!("{}/dependencies/{}", task_path(task), segment(on.as_str()));
        self.send(Method::DELETE, &path, None)?;
        Ok(())
    }

    fn task_bytes(&self, task: &TaskId) -> ClientResult<u64> {
        self.get(&format!("{}/disk-usage", task_path(task)))
    }

    fn deletion_preview(&self, task: &TaskId) -> ClientResult<DeletionPreview> {
        self.get(&format!("{}/deletion", task_path(task)))
    }

    fn delete_task(&self, task: &TaskId, token: &str) -> ClientResult<DeletionReport> {
        let path = format!("{}?confirm={}", task_path(task), segment(token));
        parse(&self.send(Method::DELETE, &path, None)?)
    }

    fn thread(&self, task: &TaskId) -> ClientResult<TaskThread> {
        self.get(&format!("{}/thread?limit={THREAD_LIMIT}", task_path(task)))
    }

    fn request_step(
        &self,
        task: &TaskId,
        agent: &AgentRef,
        seq: u64,
    ) -> ClientResult<Vec<honeypot_core::projection::requests::Evidence>> {
        self.get(&format!(
            "{}/request-steps/{}/{}/{seq}",
            task_path(task),
            segment(agent.execution.as_str()),
            segment(&agent.agent)
        ))
    }

    fn write_to_task(
        &self,
        task: &TaskId,
        message: OutgoingMessage,
        to: Option<AgentRef>,
    ) -> ClientResult<Written> {
        let mut body = api::message_body(&message);
        if let Some(to) = to {
            body["to"] = json!(to);
        }
        self.write_message(task, &body)
    }

    fn task_agents(&self, task: &TaskId) -> ClientResult<Vec<RunAgents>> {
        self.get(&format!("{}/agents", task_path(task)))
    }

    fn documents(&self, task: &TaskId) -> ClientResult<Vec<DocumentSummary>> {
        self.get(&format!("{}/documents", task_path(task)))
    }

    fn document(&self, task: &TaskId, name: &str) -> ClientResult<DocumentDetail> {
        self.get(&format!("{}/documents/{}", task_path(task), segment(name)))
    }

    fn set_item(
        &self,
        task: &TaskId,
        document: &str,
        item: &str,
        status: ItemStatus,
        note: Option<String>,
    ) -> ClientResult<()> {
        self.send(
            Method::POST,
            &item_path(task, document, item),
            Some(&json!({ "status": status, "note": note })),
        )?;
        Ok(())
    }

    fn notes(&self, task: &TaskId) -> ClientResult<Vec<TaskNote>> {
        self.get(&format!("{}/notes", task_path(task)))
    }
}
