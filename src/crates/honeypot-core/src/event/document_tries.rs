//! What a document asks the human to try: what no agent can check, like a gesture on a real phone.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Most tries one version declares.
pub const MAX_TRIES: usize = 6;

/// Something only the human can try.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentTry {
    /// Unique in the document (`t1`).
    pub id: String,
    pub place: TryPlace,
    /// A gesture, and what must be seen.
    pub text: String,
}

/// Where the human has to be to try it.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum TryPlace {
    Phone,
    Computer,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TryVerdict {
    Ok,
    /// Something is wrong: a point of the task says what.
    Ko,
}

/// What the human saw, or nothing any more.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentTryAnswered {
    pub document: String,
    pub id: String,
    /// `None`: the answer is undone, the try is open again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verdict: Option<TryVerdict>,
    /// What is wrong, in the words of the human.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// The point made from it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub point: Option<u64>,
}
