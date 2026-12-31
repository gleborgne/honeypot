//! The plan of a team.

use honeypot_core::ExecutionId;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Started {
    /// The run that carries out the plan.
    pub execution: ExecutionId,
}
