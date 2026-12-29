//! The short name of an agent, and the one the human gives it instead.

use honeypot_core::{ExecutionEvent, ExecutionId};
use honeypot_store::TaskLayout;

use crate::error::EngineError;
use crate::journal::Journal;
use crate::sync::lock;

use super::Engine;
use super::launch::journal_events;
use super::restart;

/// It is the title of a tab.
const MAX_NAME_CHARS: usize = 40;

/// One short line; `None` when nothing is left of it.
pub fn short_name(raw: &str) -> Option<String> {
    let line = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    let short: String = line.chars().take(MAX_NAME_CHARS).collect();
    let short = short.trim_end();
    (!short.is_empty()).then(|| short.to_owned())
}

impl Engine {
    /// Gives an agent another name, whether it works or not, and answers the name kept. The
    /// caller holds the gate of the task.
    pub fn rename_agent(
        &self,
        execution: &ExecutionId,
        folder: &TaskLayout,
        agent: &str,
        name: &str,
    ) -> Result<String, EngineError> {
        let label = short_name(name)
            .ok_or_else(|| EngineError::InvalidSetting("an agent needs a name".into()))?;
        let _guard = lock(&self.services.reopening);
        let path = folder.run_events(execution);
        if !path.exists() {
            return Err(EngineError::UnknownExecution(execution.clone()));
        }
        let saved = restart::fold(&journal_events(&path)?)
            .into_iter()
            .find(|s| s.id.as_str() == agent)
            .ok_or_else(|| EngineError::UnknownAgent(agent.to_owned()))?;
        if saved.label.as_deref() == Some(label.as_str()) {
            return Ok(label);
        }
        let event = ExecutionEvent::AgentRenamed {
            step: saved.step.clone(),
            agent: agent.to_owned(),
            label: label.clone(),
        };
        let Some(ctx) = self.services.execution(execution) else {
            Journal::open(&path, execution.clone(), self.services.events.clone())?.append(event)?;
            return Ok(label);
        };
        // Under the lock of the agent: it may be naming itself.
        let named = ctx.with_agent(&saved.id, |entry| {
            ctx.append(event.clone())?;
            entry.info.label = Some(label.clone());
            Ok::<_, EngineError>(())
        });
        match named {
            Some(named) => named?,
            None => {
                ctx.append(event)?;
            }
        }
        Ok(label)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_one_short_line() {
        assert_eq!(short_name("  Front\n door ").as_deref(), Some("Front door"));
        assert_eq!(short_name(" \n "), None);
        assert_eq!(short_name(&"é".repeat(60)).unwrap().chars().count(), 40);
    }
}
