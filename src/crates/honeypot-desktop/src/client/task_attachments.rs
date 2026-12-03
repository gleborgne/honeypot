//! The images of a task's description (`attachments/` next to the task): list, upload, delete,
//! and the description text itself (a partial `PATCH` of the task).
//!
//! The bytes of one image are read with [`super::ServiceClient::attachment`] and
//! [`super::AttachmentSource::Task`]. [`TaskAttachmentClient`] is a supertrait of
//! [`super::ServiceClient`]; the HTTP and cached implementations live here, the demo one in
//! `mock/task_attachments.rs`.

use honeypot_core::{ProjectId, TaskId};
use reqwest::Method;
use serde::Deserialize;
use serde_json::json;

use super::cache::{CachedClient, Key, Value};
use super::http::{HttpClient, segment};
use super::{ClientError, ClientResult, api};

/// An image of a task.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct TaskAttachment {
    #[serde(default)]
    pub id: String,
    pub file: String,
    pub media_type: String,
    #[serde(default)]
    pub size: u64,
    /// `attachments/<file>`, as the description links to it.
    #[serde(default)]
    pub path: String,
    /// The description links to it.
    #[serde(default)]
    pub referenced: bool,
}

/// The answer of an upload.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct UploadedAttachment {
    #[serde(default)]
    pub id: String,
    pub file: String,
    pub media_type: String,
    #[serde(default)]
    pub size: u64,
    #[serde(default)]
    pub path: String,
}

/// The calls on a task's images. Defaults answer "not found" (clients that do not know them).
pub trait TaskAttachmentClient {
    /// The images of a task, with whether its description links to each one.
    fn task_attachments(
        &self,
        project: &ProjectId,
        task: &TaskId,
    ) -> ClientResult<Vec<TaskAttachment>> {
        let _ = (project, task);
        Err(ClientError::NotFound("attachments".into()))
    }
    /// Stores an image under `name`. The service refuses a name already taken
    /// (`attachment_exists`), an image over 20 MiB, another type than PNG / JPEG / GIF / WebP,
    /// and a closed task (`task_closed`).
    fn upload_task_attachment(
        &self,
        project: &ProjectId,
        task: &TaskId,
        name: &str,
        media_type: &str,
        bytes: Vec<u8>,
    ) -> ClientResult<UploadedAttachment> {
        let _ = (project, task, name, media_type, bytes);
        Err(ClientError::NotFound("attachments".into()))
    }
    /// Deletes an image of the task.
    fn delete_task_attachment(
        &self,
        project: &ProjectId,
        task: &TaskId,
        file: &str,
    ) -> ClientResult<()> {
        let _ = (project, task, file);
        Err(ClientError::NotFound("attachments".into()))
    }
    /// Saves the description alone (title and criteria stay as they are).
    fn set_task_description(
        &self,
        project: &ProjectId,
        task: &TaskId,
        description: &str,
    ) -> ClientResult<()> {
        let _ = (project, task, description);
        Err(ClientError::NotFound("attachments".into()))
    }
}

// ---------------------------------------------------------------- HTTP

#[derive(Deserialize)]
struct ApiAttachments {
    #[serde(default)]
    attachments: Vec<TaskAttachment>,
}

fn attachments_path(project: &ProjectId, task: &TaskId) -> String {
    format!(
        "/projects/{}/tasks/{}/attachments",
        segment(project.as_str()),
        segment(task.as_str())
    )
}

/// The error of a refused upload. `413` and `415` may come without a JSON body (a limit of the
/// HTTP layer): they get a code of their own.
pub fn upload_error(status: u16, body: &str) -> ClientError {
    match api::error_from(status, body) {
        ClientError::BadResponse(_) if status == 413 => ClientError::Api {
            code: "attachment_too_large".into(),
            message: format!("HTTP {status}"),
        },
        ClientError::BadResponse(_) if status == 415 => ClientError::Api {
            code: "unsupported_media_type".into(),
            message: format!("HTTP {status}"),
        },
        other => other,
    }
}

impl TaskAttachmentClient for HttpClient {
    fn task_attachments(
        &self,
        project: &ProjectId,
        task: &TaskId,
    ) -> ClientResult<Vec<TaskAttachment>> {
        let list: ApiAttachments = self.get(&attachments_path(project, task))?;
        Ok(list.attachments)
    }

    fn upload_task_attachment(
        &self,
        project: &ProjectId,
        task: &TaskId,
        name: &str,
        media_type: &str,
        bytes: Vec<u8>,
    ) -> ClientResult<UploadedAttachment> {
        let path = format!("{}?name={}", attachments_path(project, task), segment(name));
        let (status, text) = self.send_bytes(Method::POST, &path, media_type, &bytes)?;
        if !(200..300).contains(&status) {
            return Err(upload_error(status, &text));
        }
        serde_json::from_str(&text).map_err(|e| ClientError::BadResponse(e.to_string()))
    }

    fn delete_task_attachment(
        &self,
        project: &ProjectId,
        task: &TaskId,
        file: &str,
    ) -> ClientResult<()> {
        self.send(
            Method::DELETE,
            &format!("{}/{}", attachments_path(project, task), segment(file)),
            None,
        )?;
        Ok(())
    }

    fn set_task_description(
        &self,
        project: &ProjectId,
        task: &TaskId,
        description: &str,
    ) -> ClientResult<()> {
        self.send(
            Method::PATCH,
            &format!(
                "/projects/{}/tasks/{}",
                segment(project.as_str()),
                segment(task.as_str())
            ),
            Some(&json!({ "description": description })),
        )?;
        Ok(())
    }
}

// ---------------------------------------------------------------- cache

impl TaskAttachmentClient for CachedClient {
    fn task_attachments(
        &self,
        project: &ProjectId,
        task: &TaskId,
    ) -> ClientResult<Vec<TaskAttachment>> {
        self.read(
            Key::TaskAttachments(project.clone(), task.clone()),
            |v| match v {
                Value::TaskAttachments(x) => Some(x.clone()),
                _ => None,
            },
        )
    }

    fn upload_task_attachment(
        &self,
        project: &ProjectId,
        task: &TaskId,
        name: &str,
        media_type: &str,
        bytes: Vec<u8>,
    ) -> ClientResult<UploadedAttachment> {
        self.wrote(
            self.inner()
                .upload_task_attachment(project, task, name, media_type, bytes),
        )
    }

    fn delete_task_attachment(
        &self,
        project: &ProjectId,
        task: &TaskId,
        file: &str,
    ) -> ClientResult<()> {
        self.wrote(self.inner().delete_task_attachment(project, task, file))
    }

    fn set_task_description(
        &self,
        project: &ProjectId,
        task: &TaskId,
        description: &str,
    ) -> ClientResult<()> {
        self.wrote(
            self.inner()
                .set_task_description(project, task, description),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_reads_with_its_defaults() {
        let list: ApiAttachments = serde_json::from_str(
            r#"{"attachments":[{"id":"a1","file":"capture-1.png","media_type":"image/png",
                "size":120,"path":"attachments/capture-1.png","referenced":true},
                {"file":"old.jpg","media_type":"image/jpeg"}]}"#,
        )
        .unwrap();
        assert_eq!(list.attachments.len(), 2);
        assert!(list.attachments[0].referenced);
        assert!(!list.attachments[1].referenced);
    }

    #[test]
    fn a_bare_413_or_415_gets_a_code() {
        assert!(matches!(
            upload_error(413, "Payload Too Large"),
            ClientError::Api { code, .. } if code == "attachment_too_large"
        ));
        assert!(matches!(
            upload_error(415, ""),
            ClientError::Api { code, .. } if code == "unsupported_media_type"
        ));
        assert!(matches!(
            upload_error(409, r#"{"error":{"code":"attachment_exists","message":"x"}}"#),
            ClientError::Api { code, .. } if code == "attachment_exists"
        ));
    }
}
