//! What a step hands back: completion, artifacts, verdicts and proposed tasks.

use schemars::JsonSchema;
use serde::{Deserialize, Deserializer, Serialize};

use super::PublishedDocument;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct CompleteStepRequest {
    /// Short summary of what the step accomplished.
    pub summary: String,
}

/// What an agent hands back to the one that created it: three lines at most in each list, one
/// fact per line.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SubmitResultRequest {
    /// What is done.
    pub done: Vec<String>,
    /// What is left. Empty: nothing.
    #[serde(default)]
    pub left: Vec<String>,
    /// What to watch out for.
    #[serde(default)]
    pub risks: Vec<String>,
}

// ---- artifacts, verdicts, tasks -------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct WriteArtifactRequest {
    /// Artifact name as declared by the step (e.g. `plan`, `report`).
    pub name: String,
    /// Full artifact content (Markdown unless the step says otherwise).
    pub content: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum VerdictKind {
    Approve,
    RequestChanges,
    Reject,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SubmitVerdictRequest {
    /// Your decision.
    pub verdict: VerdictKind,
    /// Justification; for `request_changes`, the concrete changes required.
    pub comments: String,
    /// The success criteria you checked.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub criteria: Vec<Checked>,
    /// The points of the human you checked (`task-points`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub points: Vec<Checked>,
    /// What is wrong, one by one, when you are asked for remarks. 30 at most.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[schemars(with = "Vec<RemarkGiven>")]
    pub remarks: Vec<serde_json::Value>,
}

/// The shape of a remark. The engine reads it, and tells the agent what is wrong with it.
#[derive(JsonSchema)]
#[allow(dead_code)]
struct RemarkGiven {
    severity: RemarkSeverity,
    /// What is wrong, in a few words.
    title: String,
    /// What happens, and when. One to three sentences.
    #[serde(default)]
    text: String,
    /// Where it is in the code.
    #[serde(default)]
    place: Option<RemarkPlace>,
    /// The number of the success criterion it is about.
    #[serde(default)]
    criterion: Option<u32>,
    /// The number of the point of the human it is about.
    #[serde(default)]
    point: Option<u32>,
}

/// `grave`: the request is not met, or something breaks. `medium`: a real defect. `light`: a
/// detail.
#[derive(JsonSchema)]
#[serde(rename_all = "snake_case")]
#[allow(dead_code)]
enum RemarkSeverity {
    Grave,
    Medium,
    Light,
}

#[derive(JsonSchema)]
#[allow(dead_code)]
struct RemarkPlace {
    /// The repository, when there are several.
    #[serde(default)]
    repo: Option<String>,
    /// Relative to the repository.
    path: String,
    /// `31` or `31-40`, in the current version of the file.
    #[serde(default)]
    lines: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Checked {
    /// Its number.
    #[serde(deserialize_with = "number")]
    #[schemars(with = "u32")]
    pub id: u64,
    pub passed: bool,
    /// What shows it, or what is missing.
    #[serde(default)]
    pub note: Option<String>,
    /// For a criterion: the points that serve it.
    #[serde(default, deserialize_with = "numbers")]
    #[schemars(with = "Vec<u32>")]
    pub points: Vec<u64>,
}

/// Agents write `12`, `"12"` or `"task-points#12"`.
#[derive(Deserialize)]
#[serde(untagged)]
enum Written {
    Number(u64),
    Text(String),
}

impl Written {
    fn read(self) -> Result<u64, String> {
        match self {
            Self::Number(n) => Ok(n),
            Self::Text(text) => {
                let last = text.rsplit('#').next().unwrap_or_default().trim();
                last.parse()
                    .map_err(|_| format!("{text:?} is not a number of the list"))
            }
        }
    }
}

fn number<'de, D: Deserializer<'de>>(from: D) -> Result<u64, D::Error> {
    Written::deserialize(from)?
        .read()
        .map_err(serde::de::Error::custom)
}

fn numbers<'de, D: Deserializer<'de>>(from: D) -> Result<Vec<u64>, D::Error> {
    let written = Vec::<Written>::deserialize(from)?;
    let read = written.into_iter().map(Written::read);
    read.collect::<Result<_, _>>()
        .map_err(serde::de::Error::custom)
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ProposeTaskRequest {
    /// Short title of the follow-up task.
    pub title: String,
    /// What should be done and why.
    pub description: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ProposeTaskResponse {
    pub task_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct WriteArtifactResponse {
    pub ok: bool,
    /// The document of the task it became (Markdown and prose).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub document: Option<PublishedDocument>,
    /// Under which name, when it is not the one the agent gave.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Why it did not become one. The artifact itself is written.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warning: Option<String>,
}
