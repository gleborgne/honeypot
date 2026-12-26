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

/// Agents sometimes drop the extension (`result` for `result.md`). When `name` is missing but an
/// artifact with its bare stem exists, copy it under the expected name (journaled as a normal
/// write), so that nothing fails on a naming slip. Returns what it copied.
pub(crate) fn adopt_bare(
    ctx: &ExecutionCtx,
    scope: &Scope,
    step: &StepId,
    name: &str,
) -> Result<Option<Vec<u8>>, EngineError> {
    let Some(stem) = bare_output(scope, name) else {
        return Ok(None);
    };
    let bytes = std::fs::read(scope.artifacts.path(stem)).map_err(|e| {
        EngineError::Invalid(format!(
            "cannot read artifact {stem} to adopt it as {name}: {e}"
        ))
    })?;
    tracing::debug!(
        stem,
        name,
        "adopting an artifact written without its extension"
    );
    ctx.put_artifact(scope, step, name, &bytes)?;
    Ok(Some(bytes))
}

/// [`adopt_bare`] for each expected output of a step.
pub(super) fn adopt_bare_outputs(
    ctx: &ExecutionCtx,
    scope: &Scope,
    step: &StepId,
    agent: &AgentId,
    outputs: &[String],
) -> Result<(), EngineError> {
    for output in outputs {
        if let Some(bytes) = adopt_bare(ctx, scope, step, output)? {
            ctx.publish_artifact(agent, scope, output, &bytes, step, None);
        }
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
