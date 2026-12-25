//! What the human chooses between two versions of a file, from the comparison.

use honeypot_core::answered::DeviceRef;
use honeypot_core::{Actor, ExecutionId, HumanAnswer, RequestId, VersionChoice};

use crate::error::EngineError;
use crate::execution::Engine;
use crate::execution::ctx::ReviewWords;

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
        let ctx = self.live(execution)?;
        let alone = ctx.journal.with_state(|state| {
            let mut found = state.team.versions.iter();
            let known = found.find(|v| v.versions.request == *request && v.choice.is_none())?;
            state
                .pending
                .contains_key(request)
                .then_some(known.versions.alone)
        });
        let Some(alone) = alone else {
            return Err(EngineError::UnknownRequest(request.clone()));
        };
        let text = match &choice {
            VersionChoice::Say { .. } if alone => {
                return Err(EngineError::Invalid(
                    "no agent works any more: choose one of the two versions".to_owned(),
                ));
            }
            VersionChoice::Say { text } => text.clone(),
            VersionChoice::Left => "left".to_owned(),
            VersionChoice::Right => "right".to_owned(),
            VersionChoice::United { .. } => "united".to_owned(),
        };
        ctx.version_chosen(request, choice)?;
        ctx.answer_human(
            request,
            HumanAnswer::Reply { text },
            Actor::Human,
            None,
            ReviewWords::default(),
            device,
        )
    }
}
