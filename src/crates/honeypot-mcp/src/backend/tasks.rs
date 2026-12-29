//! The tasks themselves, the memory of the project and the settings.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct CreateTaskRequest {
    /// Short title, in the language of the user.
    pub title: String,
    /// What should be done and why. Whoever does it knows nothing of your work: say it all.
    pub description: String,
    /// How to know that it is done, one check per line.
    #[serde(default)]
    pub success_criteria: Vec<String>,
    /// Id of one of the projects of your task. Absent: the same projects as your task.
    #[serde(default)]
    pub project: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct ListTasksRequest {
    /// The closed tasks instead of the open ones.
    #[serde(default)]
    pub closed: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct ReadTaskRequest {
    /// Id of the task, or its exact title. Absent: your own task.
    #[serde(default)]
    pub task: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct AddTaskNoteRequest {
    /// Id of the task, or its exact title.
    pub task: String,
    /// The note. Its readers know nothing of your work: say it all.
    pub text: String,
    /// Subject of the note, a few words. The notes of one topic are kept together.
    #[serde(default)]
    pub topic: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct ReadSettingsRequest {}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct AddPointRequest {
    /// Id of the task, or its exact title.
    pub task: String,
    /// The point: one thing to do or to change, in the language of the user. Whoever handles it
    /// knows nothing of your conversation: say it all.
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ProposeMemoryRequest {
    /// The fact: one idea in one or two sentences, in the language of the user, that will still be
    /// true in a month. No secret.
    pub fact: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct SearchMemoryRequest {
    /// Words the fact must hold. Absent: every fact.
    #[serde(default)]
    pub query: String,
}

/// A call on the tasks: they all answer with a JSON object.
#[derive(Debug, Clone)]
pub enum TaskCall {
    Create(CreateTaskRequest),
    List(ListTasksRequest),
    Read(ReadTaskRequest),
    Note(AddTaskNoteRequest),
    Settings(ReadSettingsRequest),
    ProposeMemory(ProposeMemoryRequest),
    SearchMemory(SearchMemoryRequest),
}
