//! The sheet of a project (spec §9): what it is, its conversation, its memory, its pull requests
//! and what is planned.
//!
//! [`ProjectSheetClient`] is a supertrait of [`super::ServiceClient`]; the HTTP and cached
//! implementations live here, the demo one in `mock/project_sheet.rs`. The defaults answer
//! "not found" (test clients). Each tab reads its own part: a tab nobody opened costs nothing.

use honeypot_core::project_conversation::ConversationView;
use honeypot_core::project_memory::ProjectMemory;
use honeypot_core::project_overview::ProjectOverview;
use honeypot_core::pull_request::{ProjectPulls, PullRules};
use honeypot_core::repeat::{ProjectRepeats, RepeatDraft};
use honeypot_core::{ProjectId, TaskId};
use reqwest::Method;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value as Json, json};

use super::cache::{CachedClient, Key, Value};
use super::http::{HttpClient, segment};
use super::{ClientError, ClientResult, ServiceClient, api};

/// A change the user makes from the sheet.
#[derive(Debug, Clone, PartialEq)]
pub enum SheetChange {
    AddFact(String),
    EditFact {
        id: String,
        text: String,
    },
    RemoveFact(String),
    /// `text`: the fact as the user rewrote it.
    KeepProposal {
        id: String,
        text: Option<String>,
    },
    RefuseProposal(String),
    /// Undoes a refusal.
    RestoreProposal(String),
    AddFile {
        name: String,
        bytes: Vec<u8>,
    },
    RemoveFile(String),
    RefreshPulls,
    SetPullRules(PullRules),
    RepairPull {
        url: String,
    },
    AddRepeat(RepeatDraft),
    EditRepeat {
        id: String,
        draft: RepeatDraft,
    },
    RemoveRepeat(String),
    PauseRepeat {
        id: String,
        paused: bool,
    },
    StartRepeat(String),
    /// For every project of the machine.
    ResumeOnReset(bool),
    /// `launch`: what to launch the new task with, at once.
    AcceptCard {
        id: String,
        launch: Option<String>,
    },
    DismissCard(String),
    /// The next message opens another conversation.
    ForgetConversation,
}

/// What a change made.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct SheetChanged {
    /// The task it created, launched or wrote to.
    #[serde(default)]
    pub task: Option<TaskId>,
    /// The task is there, and could not start.
    #[serde(default)]
    pub launch_error: Option<LaunchError>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct LaunchError {
    pub code: String,
    pub message: String,
}

pub trait ProjectSheetClient {
    fn project_overview(&self, project: &ProjectId) -> ClientResult<ProjectOverview> {
        Err(ClientError::NotFound(project.to_string()))
    }
    fn project_memory(&self, project: &ProjectId) -> ClientResult<ProjectMemory> {
        Err(ClientError::NotFound(project.to_string()))
    }
    fn project_pulls(&self, project: &ProjectId) -> ClientResult<ProjectPulls> {
        Err(ClientError::NotFound(project.to_string()))
    }
    fn project_repeats(&self, project: &ProjectId) -> ClientResult<ProjectRepeats> {
        Err(ClientError::NotFound(project.to_string()))
    }
    fn project_conversation(&self, project: &ProjectId) -> ClientResult<ConversationView> {
        Err(ClientError::NotFound(project.to_string()))
    }
    /// Opens the conversation, or gives the one that is there. Nothing runs before a message.
    fn open_conversation(&self, project: &ProjectId) -> ClientResult<ConversationView> {
        Err(ClientError::NotFound(project.to_string()))
    }
    fn change_sheet(&self, project: &ProjectId, _: SheetChange) -> ClientResult<SheetChanged> {
        Err(ClientError::NotFound(project.to_string()))
    }
}

// ---------------------------------------------------------------- HTTP

fn path_of(project: &ProjectId, rest: &str) -> String {
    format!("/projects/{}/{rest}", segment(project.as_str()))
}

fn parse<T: DeserializeOwned>(text: &str) -> ClientResult<T> {
    serde_json::from_str(text).map_err(|e| ClientError::BadResponse(e.to_string()))
}

/// The request of a change: what is asked, where, with what.
fn request_of(project: &ProjectId, change: &SheetChange) -> (Method, String, Option<Json>) {
    let at = |rest: String| path_of(project, &rest);
    let one = |list: &str, id: &str, verb: &str| {
        let verb = if verb.is_empty() {
            String::new()
        } else {
            format!("/{verb}")
        };
        at(format!("{list}/{}{verb}", segment(id)))
    };
    let (post, put, delete) = (Method::POST, Method::PUT, Method::DELETE);
    match change {
        SheetChange::AddFact(text) => {
            let body = json!({ "text": text });
            (post, at("memory/facts".into()), Some(body))
        }
        SheetChange::EditFact { id, text } => {
            let body = json!({ "text": text });
            (put, one("memory/facts", id, ""), Some(body))
        }
        SheetChange::RemoveFact(id) => (delete, one("memory/facts", id, ""), None),
        SheetChange::KeepProposal { id, text } => {
            let body = json!({ "text": text });
            (post, one("memory/proposals", id, "keep"), Some(body))
        }
        SheetChange::RefuseProposal(id) => (post, one("memory/proposals", id, "refuse"), None),
        SheetChange::RestoreProposal(id) => (post, one("memory/proposals", id, "restore"), None),
        SheetChange::AddFile { name, .. } => {
            let path = at(format!("memory/files?name={}", segment(name)));
            (post, path, None)
        }
        SheetChange::RemoveFile(name) => (delete, one("memory/files", name, ""), None),
        SheetChange::RefreshPulls => (post, at("pulls/refresh".into()), None),
        SheetChange::SetPullRules(rules) => (put, at("pulls/rules".into()), Some(json!(rules))),
        SheetChange::RepairPull { url } => {
            let body = json!({ "url": url });
            (post, at("pulls/repair".into()), Some(body))
        }
        SheetChange::AddRepeat(draft) => (post, at("repeats".into()), Some(json!(draft))),
        SheetChange::EditRepeat { id, draft } => (put, one("repeats", id, ""), Some(json!(draft))),
        SheetChange::RemoveRepeat(id) => (delete, one("repeats", id, ""), None),
        SheetChange::PauseRepeat { id, paused } => {
            let verb = if *paused { "pause" } else { "resume" };
            (post, one("repeats", id, verb), None)
        }
        SheetChange::StartRepeat(id) => (post, one("repeats", id, "start"), None),
        SheetChange::ResumeOnReset(on) => {
            let body = json!({ "on": on });
            (put, "/settings/resume-on-reset".into(), Some(body))
        }
        SheetChange::AcceptCard { id, launch } => {
            let body = json!({ "launch": launch });
            (post, one("conversation/cards", id, "accept"), Some(body))
        }
        SheetChange::DismissCard(id) => (post, one("conversation/cards", id, "dismiss"), None),
        SheetChange::ForgetConversation => (delete, at("conversation".into()), None),
    }
}

impl ProjectSheetClient for HttpClient {
    fn project_overview(&self, project: &ProjectId) -> ClientResult<ProjectOverview> {
        self.get(&path_of(project, "overview"))
    }

    fn project_memory(&self, project: &ProjectId) -> ClientResult<ProjectMemory> {
        self.get(&path_of(project, "memory"))
    }

    fn project_pulls(&self, project: &ProjectId) -> ClientResult<ProjectPulls> {
        self.get(&path_of(project, "pulls"))
    }

    fn project_repeats(&self, project: &ProjectId) -> ClientResult<ProjectRepeats> {
        self.get(&path_of(project, "repeats"))
    }

    fn project_conversation(&self, project: &ProjectId) -> ClientResult<ConversationView> {
        self.get(&path_of(project, "conversation"))
    }

    fn open_conversation(&self, project: &ProjectId) -> ClientResult<ConversationView> {
        parse(&self.send(Method::POST, &path_of(project, "conversation"), None)?)
    }

    fn change_sheet(&self, project: &ProjectId, change: SheetChange) -> ClientResult<SheetChanged> {
        let (method, path, body) = request_of(project, &change);
        if let SheetChange::AddFile { bytes, .. } = &change {
            let kind = "application/octet-stream";
            let (status, text) = self.send_bytes(method, &path, kind, bytes)?;
            return match status {
                200..300 => Ok(SheetChanged::default()),
                413 => Err(ClientError::Api {
                    code: "attachment_too_large".into(),
                    message: format!("HTTP {status}"),
                }),
                _ => Err(api::error_from(status, &text)),
            };
        }
        let text = self.send(method, &path, body.as_ref())?;
        match change {
            SheetChange::StartRepeat(_) | SheetChange::AcceptCard { .. } => parse(&text),
            _ => Ok(SheetChanged::default()),
        }
    }
}

// ---------------------------------------------------------------- cache

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) enum SheetKey {
    Overview(ProjectId),
    Memory(ProjectId),
    Pulls(ProjectId),
    Repeats(ProjectId),
    Conversation(ProjectId),
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum SheetValue {
    Overview(Box<ProjectOverview>),
    Memory(Box<ProjectMemory>),
    Pulls(Box<ProjectPulls>),
    Repeats(Box<ProjectRepeats>),
    Conversation(Box<ConversationView>),
}

pub(crate) fn fetch(client: &dyn ServiceClient, key: &SheetKey) -> ClientResult<SheetValue> {
    Ok(match key {
        SheetKey::Overview(p) => SheetValue::Overview(Box::new(client.project_overview(p)?)),
        SheetKey::Memory(p) => SheetValue::Memory(Box::new(client.project_memory(p)?)),
        SheetKey::Pulls(p) => SheetValue::Pulls(Box::new(client.project_pulls(p)?)),
        SheetKey::Repeats(p) => SheetValue::Repeats(Box::new(client.project_repeats(p)?)),
        SheetKey::Conversation(p) => {
            SheetValue::Conversation(Box::new(client.project_conversation(p)?))
        }
    })
}

/// Reads a value of the cache; the last argument is a variant of both enums.
macro_rules! cached {
    ($client:expr, $variant:ident($project:expr)) => {
        $client.read(
            Key::Sheet(SheetKey::$variant($project.clone())),
            |v| match v {
                Value::Sheet(SheetValue::$variant(x)) => Some((**x).clone()),
                _ => None,
            },
        )
    };
}

impl ProjectSheetClient for CachedClient {
    fn project_overview(&self, project: &ProjectId) -> ClientResult<ProjectOverview> {
        cached!(self, Overview(project))
    }

    fn project_memory(&self, project: &ProjectId) -> ClientResult<ProjectMemory> {
        cached!(self, Memory(project))
    }

    fn project_pulls(&self, project: &ProjectId) -> ClientResult<ProjectPulls> {
        cached!(self, Pulls(project))
    }

    fn project_repeats(&self, project: &ProjectId) -> ClientResult<ProjectRepeats> {
        cached!(self, Repeats(project))
    }

    fn project_conversation(&self, project: &ProjectId) -> ClientResult<ConversationView> {
        cached!(self, Conversation(project))
    }

    fn open_conversation(&self, project: &ProjectId) -> ClientResult<ConversationView> {
        self.wrote(self.inner().open_conversation(project))
    }

    fn change_sheet(&self, project: &ProjectId, change: SheetChange) -> ClientResult<SheetChanged> {
        self.wrote(self.inner().change_sheet(project, change))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_goes_to_its_own_route() {
        let project = ProjectId::from("my shop");
        let asked = |change| {
            let (method, path, _) = request_of(&project, &change);
            format!("{method} {path}")
        };
        let keep = SheetChange::KeepProposal {
            id: "p1".into(),
            text: None,
        };
        assert_eq!(
            asked(keep),
            "POST /projects/my%20shop/memory/proposals/p1/keep"
        );
        assert_eq!(
            asked(SheetChange::RemoveFile("a/b.md".into())),
            "DELETE /projects/my%20shop/memory/files/a%2Fb.md"
        );
        assert_eq!(
            asked(SheetChange::ResumeOnReset(true)),
            "PUT /settings/resume-on-reset"
        );
    }
}
