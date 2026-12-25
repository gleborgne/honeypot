//! What the human chooses between two versions of a file, from the comparison.

use honeypot_core::answered::DeviceRef;
use honeypot_core::{ExecutionId, HumanAnswer, RequestId, VersionChoice};

use crate::error::EngineError;
use crate::execution::Engine;

impl Engine {
    /// The human settles the two versions `request` is about. A file they united themselves
    /// comes as `VersionChoice::United`, its content being in the repository already.
    pub fn choose_version(
        &self,
        execution: &ExecutionId,
        request: &RequestId,
        choice: VersionChoice,
        device: Option<DeviceRef>,
    ) -> Result<(), EngineError> {
        let text = match &choice {
            VersionChoice::Say { text } => text.clone(),
            VersionChoice::Left => "left".to_owned(),
            VersionChoice::Right => "right".to_owned(),
            VersionChoice::United { .. } => "united".to_owned(),
        };
        let answer = HumanAnswer::Reply { text };
        self.live(execution)?
            .answer_versions(request, answer, choice, device)
    }
}
