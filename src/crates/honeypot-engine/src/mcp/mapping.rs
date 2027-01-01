//! Conversions between the types of the engine and those of the MCP server.

use honeypot_core::review_guide::PointVerdict;
use honeypot_core::{
    DocumentQuestion, DocumentTry, ExecutionId, HumanAnswer, Progress, QuestionOption,
    TaskUpdateKind,
};
use honeypot_mcp::{
    AskedQuestion, AskedTry, CallerIdentity, Checked, NoteAudience, NoteKind,
    NoteScope as McpNoteScope, PublishedDocument, Role as McpRole, TaskCall,
    ToolError as McpToolError,
};

use crate::documents::Published;
use crate::notes::NoteScope;
use crate::tools::{
    AgentId, AgentStatus, Caller, CriterionVerdict, Role, ToolError, ToolErrorCode, ToolRequest,
    ToolResponse,
};

/// The engine role, as the MCP server sees it (supervisor-only tools).
pub fn mcp_role(role: Role) -> McpRole {
    match role {
        Role::Supervisor => McpRole::Supervisor,
        Role::StepAgent | Role::SubAgent => McpRole::Agent,
    }
}

/// The engine caller behind an MCP identity.
pub fn caller_of(identity: &CallerIdentity) -> Caller {
    Caller {
        execution: ExecutionId::from(identity.execution.clone()),
        agent: AgentId::from(identity.agent.clone()),
    }
}

pub fn to_mcp_error(e: ToolError) -> McpToolError {
    match e.code {
        ToolErrorCode::NotFound => McpToolError::NotFound(e.message),
        ToolErrorCode::Forbidden => McpToolError::Forbidden(e.message),
        ToolErrorCode::InvalidInput => McpToolError::Invalid(e.message),
        ToolErrorCode::Refused => McpToolError::Failed(format!("refused: {}", e.message)),
        ToolErrorCode::Internal => McpToolError::Failed(e.message),
    }
}

pub fn from_mcp_error(e: &McpToolError) -> ToolError {
    match e {
        McpToolError::NotFound(m) => ToolError::new(ToolErrorCode::NotFound, m.clone()),
        McpToolError::Forbidden(m) => ToolError::new(ToolErrorCode::Forbidden, m.clone()),
        McpToolError::Invalid(m) => ToolError::new(ToolErrorCode::InvalidInput, m.clone()),
        McpToolError::Failed(m) => ToolError::new(ToolErrorCode::Internal, m.clone()),
    }
}

/// A human answer as the text an agent reads.
pub fn answer_text(answer: &HumanAnswer) -> String {
    match answer {
        HumanAnswer::Reply { text } => text.clone(),
        HumanAnswer::Approve { comment: None } => "approved".to_owned(),
        HumanAnswer::Approve { comment: Some(c) } => format!("approved: {c}"),
        HumanAnswer::Reject { feedback } => format!("rejected: {feedback}"),
        HumanAnswer::Retry => "retry".to_owned(),
        HumanAnswer::Skip => "skip".to_owned(),
        HumanAnswer::Abort => "abort".to_owned(),
    }
}

pub(super) fn unexpected(response: &ToolResponse) -> McpToolError {
    McpToolError::Failed(format!("unexpected engine response: {response:?}"))
}

pub(super) fn status_name(status: AgentStatus) -> &'static str {
    match status {
        AgentStatus::Queued => "queued",
        AgentStatus::Running => "running",
        AgentStatus::Asleep => "asleep",
        AgentStatus::WaitingMessage => "waiting_message",
        AgentStatus::WaitingSignIn => "waiting_sign_in",
        AgentStatus::Succeeded => "succeeded",
        AgentStatus::Failed => "failed",
    }
}

pub(super) fn role_name(role: Role) -> &'static str {
    match role {
        Role::StepAgent => "step_agent",
        Role::Supervisor => "supervisor",
        Role::SubAgent => "sub_agent",
    }
}

pub(super) fn published(document: Published) -> PublishedDocument {
    PublishedDocument {
        name: document.name,
        version: document.version,
    }
}

pub(super) fn questions(asked: Vec<AskedQuestion>) -> Vec<DocumentQuestion> {
    let one = |question: AskedQuestion| DocumentQuestion {
        id: question.id,
        text: question.text,
        why: question.why,
        options: (question.options.into_iter())
            .map(|o| QuestionOption {
                id: o.id,
                label: o.label,
            })
            .collect(),
        recommended: question.recommended,
    };
    asked.into_iter().map(one).collect()
}

pub(super) fn tries(asked: Vec<AskedTry>) -> Vec<DocumentTry> {
    let one = |asked: AskedTry| DocumentTry {
        id: asked.id,
        place: asked.place,
        text: asked.text,
    };
    asked.into_iter().map(one).collect()
}

pub(super) fn task_request(call: TaskCall) -> ToolRequest {
    match call {
        TaskCall::Create(r) => ToolRequest::CreateTask {
            title: r.title,
            description: r.description,
            success_criteria: r.success_criteria,
            project: r.project,
        },
        TaskCall::List(r) => ToolRequest::ListTasks { closed: r.closed },
        TaskCall::Read(r) => ToolRequest::ReadTask { task: r.task },
        TaskCall::Note(r) => ToolRequest::AddTaskNote {
            task: r.task,
            text: r.text,
            topic: r.topic,
        },
        TaskCall::Settings(_) => ToolRequest::ReadSettings,
        TaskCall::ProposeMemory(r) => ToolRequest::ProposeMemory { fact: r.fact },
        TaskCall::SearchMemory(r) => ToolRequest::SearchMemory { query: r.query },
    }
}

pub(super) fn note_scope(scope: McpNoteScope) -> NoteScope {
    match scope {
        McpNoteScope::Task => NoteScope::Task,
        McpNoteScope::Project => NoteScope::Project,
    }
}

/// What a note tells the human, when it is for them too.
pub(super) fn note_for_human(
    audience: NoteAudience,
    kind: Option<NoteKind>,
) -> Result<Option<TaskUpdateKind>, McpToolError> {
    match (audience, kind) {
        (NoteAudience::Agents, None) => Ok(None),
        (NoteAudience::Agents, Some(_)) => Err(McpToolError::Invalid(
            "`kind` goes with the audience `human`".into(),
        )),
        (NoteAudience::Human, kind) => Ok(Some(match kind.unwrap_or_default() {
            NoteKind::Milestone => TaskUpdateKind::Milestone,
            NoteKind::Warning => TaskUpdateKind::Warning,
            NoteKind::Finding => TaskUpdateKind::Finding,
        })),
    }
}

/// `2/5: fix the cache`.
pub(super) fn progress_line(progress: &Progress) -> String {
    let mut out = progress.current.to_string();
    if let Some(total) = progress.total {
        out.push_str(&format!("/{total}"));
    }
    if let Some(step) = &progress.step {
        out.push_str(&format!(": {step}"));
    }
    out
}

pub(super) fn criterion_checked(check: Checked) -> CriterionVerdict {
    CriterionVerdict {
        // One that is too large names no criterion either.
        id: Some(u32::try_from(check.id).unwrap_or(u32::MAX)),
        criterion: String::new(),
        met: check.passed,
        comment: said(check.note),
        points: check.points,
    }
}

pub(super) fn point_checked(check: Checked) -> PointVerdict {
    PointVerdict {
        id: check.id,
        passed: check.passed,
        note: said(check.note),
    }
}

fn said(note: Option<String>) -> Option<String> {
    let note = note?.trim().to_owned();
    (!note.is_empty()).then_some(note)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_kind_only_goes_with_a_note_for_the_human() {
        let read = |json: &str| {
            let req: honeypot_mcp::WriteNoteRequest = serde_json::from_str(json).unwrap();
            note_for_human(req.audience, req.kind).ok()
        };
        // The notes agents wrote before the audience existed.
        assert_eq!(read(r#"{"topic":"a","text":"b"}"#), Some(None));
        assert_eq!(
            read(r#"{"topic":"a","text":"b","audience":"human"}"#),
            Some(Some(TaskUpdateKind::Finding))
        );
        assert_eq!(
            read(r#"{"topic":"a","text":"b","audience":"human","kind":"warning"}"#),
            Some(Some(TaskUpdateKind::Warning))
        );
        assert_eq!(read(r#"{"topic":"a","text":"b","kind":"warning"}"#), None);
    }
}
