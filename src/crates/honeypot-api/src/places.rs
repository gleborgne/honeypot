//! The files of the places of a task.

use serde::{Deserialize, Serialize};

/// A file found by its path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FoundFile {
    /// Id of the place.
    pub place: String,
    pub path: String,
}
