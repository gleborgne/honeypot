//! `write_note`: working notes, some of them also shown to the human.

use std::path::PathBuf;

use honeypot_core::{ExecutionEvent, TaskUpdate, TaskUpdateKind};

use crate::execution::ctx::ExecutionCtx;
use crate::notes::{self, NoteScope};

use super::{AgentInfo, ToolError, ToolResponse};

pub(super) fn notes_dir(ctx: &ExecutionCtx, scope: NoteScope) -> PathBuf {
    match scope {
        NoteScope::Task => ctx.folder.notes(),
        NoteScope::Project => ctx.services.layout.project_notes(&ctx.project),
    }
}

pub(super) fn write(
    ctx: &ExecutionCtx,
    me: &AgentInfo,
    topic: &str,
    text: &str,
    scope: NoteScope,
    for_human: Option<TaskUpdateKind>,
) -> Result<ToolResponse, ToolError> {
    // Refused rather than cut: its author can say it in fewer words.
    if for_human.is_some() && text.trim().chars().count() > notes::MAX_UPDATE_CHARS {
        return Err(ToolError::invalid(format!(
            "a note for the human has {} characters at most: say the essential, and put the rest \
             in a document",
            notes::MAX_UPDATE_CHARS
        )));
    }
    let now = jiff::Timestamp::now();
    let topic = notes::write(&notes_dir(ctx, scope), topic, me.id.as_str(), now, text)?;
    if let Some(kind) = for_human {
        ctx.append(ExecutionEvent::TaskUpdate(TaskUpdate {
            step: me.step.clone(),
            agent: me.id.to_string(),
            kind,
            topic,
            text: text.trim().to_owned(),
        }))?;
    }
    Ok(ToolResponse::Ok)
}
