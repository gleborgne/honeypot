//! The artifacts a step expects from its agent.

use honeypot_core::StepId;

use crate::error::EngineError;
use crate::tools::AgentId;

use crate::execution::ctx::{ExecutionCtx, Scope};

/// The artifact an agent wrote instead of `output`, without its extension.
pub(super) fn bare_output<'a>(scope: &Scope, output: &'a str) -> Option<&'a str> {
    let (stem, _ext) = output.rsplit_once('.')?;
    (!stem.is_empty() && !scope.artifacts.exists(output) && scope.artifacts.exists(stem))
        .then_some(stem)
}

/// Agents sometimes drop the extension (`result` for `result.md`). When an expected output
/// is missing but an artifact with its bare stem exists, copy it under the expected name
/// (journaled as a normal write) so the step does not fail on a naming slip.
pub(super) fn adopt_bare_outputs(
    ctx: &ExecutionCtx,
    scope: &Scope,
    step: &StepId,
    agent: &AgentId,
    outputs: &[String],
) -> Result<(), EngineError> {
    for output in outputs {
        let Some(stem) = bare_output(scope, output) else {
            continue;
        };
        let bytes = std::fs::read(scope.artifacts.path(stem)).map_err(|e| {
            EngineError::Invalid(format!(
                "cannot read artifact {stem} to adopt it as {output}: {e}"
            ))
        })?;
        tracing::debug!(
            stem,
            output,
            "adopting an artifact written without its extension"
        );
        ctx.put_artifact(scope, step, output, &bytes)?;
        ctx.publish_artifact(agent, scope, output, &bytes);
    }
    Ok(())
}

pub(super) fn missing_outputs(scope: &Scope, outputs: &[String]) -> Vec<String> {
    outputs
        .iter()
        .filter(|o| !scope.artifacts.exists(o))
        .cloned()
        .collect()
}
