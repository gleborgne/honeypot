//! What the human confirmed before a launch.

use serde::{Deserialize, Serialize};

/// "End at this review": the human accepted that the run stops there, and which steps it leaves
/// out. The service compares both with the recipe at launch, so a recipe changed since then is
/// never shortened in a way nobody saw.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct LaunchEnd {
    /// Full id of the review the run ends with (`deliver.review` in a nested recipe).
    pub at: String,
    /// Full ids of the steps left out, in order.
    pub omitted: Vec<String>,
}
