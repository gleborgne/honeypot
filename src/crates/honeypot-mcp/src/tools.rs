//! Tool catalogue (names, LLM-facing descriptions, input schemas, role visibility) and dispatch.

use std::future::Future;

use schemars::JsonSchema;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::backend::*;
use crate::identity::{CallerIdentity, Role};

/// Static description of one tool.
#[derive(Debug, Clone)]
pub struct ToolSpec {
    pub name: &'static str,
    pub description: &'static str,
    pub input_schema: Value,
}

impl ToolSpec {
    pub fn visible_to(&self, role: Role) -> bool {
        visible(self.name, role)
    }
}

/// Tools of the supervisor of a supervised step.
const SUPERVISOR_TOOLS: &[&str] = &[
    "complete_step",
    "delegate_task",
    "wait_task",
    "task_status",
    "message_task",
    "answer_question",
    "escalate_question",
];

/// Tools that create and follow agents: every agent of a run has them, chats do not.
const TEAM_TOOLS: &[&str] = &[
    "spawn_agent",
    "create_worktree",
    "wait_agent",
    "read_result",
    "stop_agent",
];

/// Role gating: the concierge sees only its own tools (plus the permission prompt, which
/// the engine always denies for it); no other role sees them.
fn visible(name: &str, role: Role) -> bool {
    if CONCIERGE_TOOLS.contains(&name) {
        return role == Role::Concierge;
    }
    match role {
        Role::Concierge => name == "request_permission",
        Role::Supervisor => true,
        Role::Agent => !SUPERVISOR_TOOLS.contains(&name),
        Role::Chat => !SUPERVISOR_TOOLS.contains(&name) && !TEAM_TOOLS.contains(&name),
    }
}

fn schema_of<T: JsonSchema>() -> Value {
    let mut v = serde_json::to_value(schemars::schema_for!(T)).unwrap_or_else(|_| json!({}));
    if let Some(obj) = v.as_object_mut() {
        obj.remove("$schema");
        obj.remove("title");
        obj.entry("type").or_insert(json!("object"));
        obj.entry("properties").or_insert(json!({}));
    }
    v
}

fn spec<T: JsonSchema>(name: &'static str, description: &'static str) -> ToolSpec {
    ToolSpec {
        name,
        description,
        input_schema: schema_of::<T>(),
    }
}

/// The full catalogue, in a stable order (spec section 10).
pub fn catalogue() -> Vec<ToolSpec> {
    vec![
        spec::<AskHumanRequest>(
            "ask_human",
            "Ask the human operator a question and wait for the answer. Use it only when you are \
             blocked on a decision that cannot be inferred from the code, the task or the \
             documentation. Blocks until the human replies, which may take a long time.",
        ),
        spec::<PermissionRequest>(
            "request_permission",
            "Permission prompt: decide whether the agent may use a tool with a given input. \
             Returns {\"behavior\":\"allow\",\"updatedInput\":...} or \
             {\"behavior\":\"deny\",\"message\":...}. Blocks until a decision is made.",
        ),
        spec::<RunCheckRequest>(
            "run_check",
            "Run a named project check (build, tests, lint...) in your workspace and get its \
             result. Prefer this over running the command yourself: the check is serialized with \
             other agents so results are reliable. Blocks until the check finishes.",
        ),
        spec::<ScratchpadReadRequest>(
            "scratchpad_read",
            "Read the shared scratchpad: the notes of all agents of this execution, or the \
             durable notes of the project (scope `project`).",
        ),
        spec::<ScratchpadWriteRequest>(
            "scratchpad_write",
            "Write to the shared scratchpad so other agents can see it (append by default is \
             recommended). Keep notes short and factual (decisions, findings, interfaces).",
        ),
        spec::<SendMessageRequest>(
            "send_message",
            "Send a message to another agent of this execution. Use list_agents to find ids.",
        ),
        spec::<ReadMessagesRequest>(
            "read_messages",
            "Read messages other agents sent you. Non-blocking; returns an empty list when there \
             is nothing new.",
        ),
        spec::<ListAgentsRequest>(
            "list_agents",
            "List the agents of this execution (role, status, who created whom) and the profiles \
             you can create agents from.",
        ),
        spec::<ClaimFileRequest>(
            "claim_file",
            "Claim exclusive write access to a file before editing it, to avoid conflicting edits \
             with other agents working in parallel. Returns granted=false and the holder when the \
             file is already claimed; work on something else or message the holder.",
        ),
        spec::<ReleaseFileRequest>(
            "release_file",
            "Release a file claim you no longer need so others can edit the file.",
        ),
        spec::<SpawnAgentRequest>(
            "spawn_agent",
            "Create an agent that works for you, with a given profile and a self-contained task. \
             Returns immediately with the agent id. Give a `key` so that calling again never \
             creates a duplicate. Then either go on, or simply end your turn: you are woken up \
             with the results once your agents have finished. It works in the same files as you \
             unless you give it a `worktree`: do so when several agents write at the same \
             time, then merge their branches. It never has more permissions than you. Use it \
             for independent work worth a separate context, not for small things you can do \
             yourself.",
        ),
        spec::<CreateWorktreeRequest>(
            "create_worktree",
            "Create a named copy of the code (a git worktree on its own branch), starting from \
             your last commit, for agents you will create with `spawn_agent`. For one agent \
             alone, `worktree: new` in `spawn_agent` is enough. Never run `git worktree add` \
             yourself: HoneyPot would not know about it.",
        ),
        spec::<WaitAgentRequest>(
            "wait_agent",
            "Wait until an agent you created finishes and return its final status and report. \
             Blocks, possibly for a long time: when you have nothing else to do, end your turn \
             instead, you are woken up with the results.",
        ),
        spec::<ReadResultRequest>(
            "read_result",
            "Status of an agent below you, with its report once it has finished. Non-blocking.",
        ),
        spec::<StopAgentRequest>(
            "stop_agent",
            "Stop an agent below you, together with every agent it created. Use it when its work \
             is no longer needed or goes the wrong way.",
        ),
        spec::<CompleteStepRequest>(
            "complete_step",
            "Supervisor only. Declare the supervised step finished, with a summary. Call it once, \
             after all sub-agents are done and the expected artifacts are written.",
        ),
        spec::<WriteArtifactRequest>(
            "write_artifact",
            "Write one of the artifacts the current step must produce (for example a plan or a \
             report). Replaces any previous content of the same artifact.",
        ),
        spec::<SubmitVerdictRequest>(
            "submit_verdict",
            "Submit your review verdict for the current step: approve, request_changes or \
             reject, with comments. Call it exactly once when your review is complete.",
        ),
        spec::<ProposeTaskRequest>(
            "propose_task",
            "Propose a follow-up task you noticed but that is out of scope for the current step. \
             It is added to the backlog for a human to accept; do not work on it yourself.",
        ),
        spec::<DelegateTaskRequest>(
            "delegate_task",
            "Supervisor only. Create a workstream: a child task in another project (listed in \
             `delegate_to` of your project), followed from your task. Its launch usually waits \
             for the human's approval. Not available when your task is itself a workstream. \
             Returns at once; follow it with task_status or wait_task.",
        ),
        spec::<WaitTaskRequest>(
            "wait_task",
            "Supervisor only. Wait until workstreams of your task end (done, failed, cancelled, \
             refused or closed) and get their summaries: summary.md path, pull requests, output \
             artifacts. Returns early with `final: false` when one of their agents asked you a \
             question (answer_question / escalate_question) or on timeout. Blocks.",
        ),
        spec::<TaskStatusRequest>(
            "task_status",
            "Supervisor only. Where the workstreams of your task stand (state, step k/n, last \
             progress note, pending questions and decisions). Non-blocking.",
        ),
        spec::<MessageTaskRequest>(
            "message_task",
            "Supervisor only. Send a message to the agents of a running workstream (they read it \
             with read_messages). Refused when it does not run: use delegate_task with \
             `relaunch: true`.",
        ),
        spec::<ReportProgressRequest>(
            "report_progress",
            "Workstreams only. Send a short progress note to the parent task (its supervisor and \
             the human see it). Refused when your task is not a workstream.",
        ),
        spec::<AskParentRequest>(
            "ask_parent",
            "Workstreams only. Ask the parent task's supervisor a TECHNICAL question about its \
             work (API shape, contract, branch, files). It goes to the human when the supervisor \
             cannot answer. For product decisions use ask_human. Blocks until answered.",
        ),
        spec::<AnswerQuestionRequest>(
            "answer_question",
            "Supervisor only. Answer a question an agent of one of your workstreams asked you \
             (ask_parent). The first answer wins: refused if the human already answered.",
        ),
        spec::<EscalateQuestionRequest>(
            "escalate_question",
            "Supervisor only. Hand a workstream question to the human when it is a product \
             decision or you do not know.",
        ),
        spec::<OverviewRequest>(
            "overview",
            "Concierge only. The open tasks of every project, most urgent first (pending \
             decisions, stall alerts, failures, progress), the executions that ended since the \
             last digest, and the harness quotas. Start here.",
        ),
        spec::<TaskDigestRequest>(
            "task_digest",
            "Concierge only. More detail on one task: its executions, steps and last events. \
             Use it only when the overview is not enough.",
        ),
        spec::<ReadArtifactRequest>(
            "read_artifact",
            "Concierge only. Read an artifact of an execution (e.g. summary.md), truncated. \
             Use it only when needed.",
        ),
        spec::<ReadLogExcerptRequest>(
            "read_log_excerpt",
            "Concierge only. The last entries of an execution journal, shortened. Use it only \
             when needed.",
        ),
        spec::<NotebookReadRequest>(
            "notebook_read",
            "Concierge only. Read your notebook: what you wrote at your previous wake-ups.",
        ),
        spec::<NotebookWriteRequest>(
            "notebook_write",
            "Concierge only. Replace your notebook with a short Markdown text (8 KB at most) to \
             remember what matters at the next wake-up.",
        ),
        spec::<PostNoteRequest>(
            "post_note",
            "Concierge only. Publish the digest for the human (kind `digest`, Markdown, short). \
             Call it once, then stop.",
        ),
    ]
}

/// Outcome of dispatching a call.
#[derive(Debug)]
pub enum DispatchError {
    /// No such tool, or hidden from this role (indistinguishable on purpose).
    UnknownTool,
    /// Arguments did not match the schema.
    InvalidArguments(String),
    /// The backend reported an error.
    Tool(ToolError),
}

async fn run<Req, Resp, F, Fut>(args: Value, f: F) -> Result<Value, DispatchError>
where
    Req: DeserializeOwned,
    Resp: Serialize,
    F: FnOnce(Req) -> Fut,
    Fut: Future<Output = ToolResult<Resp>>,
{
    let args = if args.is_null() { json!({}) } else { args };
    let req: Req =
        serde_json::from_value(args).map_err(|e| DispatchError::InvalidArguments(e.to_string()))?;
    let resp = f(req).await.map_err(DispatchError::Tool)?;
    serde_json::to_value(resp).map_err(|e| DispatchError::Tool(ToolError::Failed(e.to_string())))
}

fn check<Req: DeserializeOwned>(args: &Value) -> Result<(), DispatchError> {
    serde_json::from_value::<Req>(args.clone())
        .map(|_| ())
        .map_err(|e| DispatchError::InvalidArguments(e.to_string()))
}

/// Calls `name` on the backend after checking role visibility.
pub async fn dispatch(
    backend: &dyn ToolBackend,
    caller: &CallerIdentity,
    name: &str,
    args: Value,
) -> Result<Value, DispatchError> {
    if !visible(name, caller.role) {
        return Err(DispatchError::UnknownTool);
    }
    if CONCIERGE_TOOLS.contains(&name) {
        let args = if args.is_null() { json!({}) } else { args };
        let checked = match name {
            "overview" => check::<OverviewRequest>(&args),
            "task_digest" => check::<TaskDigestRequest>(&args),
            "read_artifact" => check::<ReadArtifactRequest>(&args),
            "read_log_excerpt" => check::<ReadLogExcerptRequest>(&args),
            "notebook_read" => check::<NotebookReadRequest>(&args),
            "notebook_write" => check::<NotebookWriteRequest>(&args),
            _ => check::<PostNoteRequest>(&args),
        };
        checked?;
        return backend
            .concierge_tool(caller, name, args)
            .await
            .map_err(DispatchError::Tool);
    }
    if WORKSTREAM_TOOLS.contains(&name) {
        let args = if args.is_null() { json!({}) } else { args };
        let checked = match name {
            "delegate_task" => check::<DelegateTaskRequest>(&args),
            "wait_task" => check::<WaitTaskRequest>(&args),
            "task_status" => check::<TaskStatusRequest>(&args),
            "message_task" => check::<MessageTaskRequest>(&args),
            "report_progress" => check::<ReportProgressRequest>(&args),
            "ask_parent" => check::<AskParentRequest>(&args),
            "answer_question" => check::<AnswerQuestionRequest>(&args),
            _ => check::<EscalateQuestionRequest>(&args),
        };
        checked?;
        return backend
            .workstream_tool(caller, name, args)
            .await
            .map_err(DispatchError::Tool);
    }
    match name {
        "ask_human" => run(args, |r| backend.ask_human(caller, r)).await,
        "request_permission" => run(args, |r| backend.request_permission(caller, r)).await,
        "run_check" => run(args, |r| backend.run_check(caller, r)).await,
        "scratchpad_read" => run(args, |r| backend.scratchpad_read(caller, r)).await,
        "scratchpad_write" => run(args, |r| backend.scratchpad_write(caller, r)).await,
        "send_message" => run(args, |r| backend.send_message(caller, r)).await,
        "read_messages" => run(args, |r| backend.read_messages(caller, r)).await,
        "list_agents" => run(args, |r| backend.list_agents(caller, r)).await,
        "claim_file" => run(args, |r| backend.claim_file(caller, r)).await,
        "release_file" => run(args, |r| backend.release_file(caller, r)).await,
        "spawn_agent" => run(args, |r| backend.spawn_agent(caller, r)).await,
        "create_worktree" => run(args, |r| backend.create_worktree(caller, r)).await,
        "wait_agent" => run(args, |r| backend.wait_agent(caller, r)).await,
        "read_result" => run(args, |r| backend.read_result(caller, r)).await,
        "stop_agent" => run(args, |r| backend.stop_agent(caller, r)).await,
        "complete_step" => run(args, |r| backend.complete_step(caller, r)).await,
        "write_artifact" => run(args, |r| backend.write_artifact(caller, r)).await,
        "submit_verdict" => run(args, |r| backend.submit_verdict(caller, r)).await,
        "propose_task" => run(args, |r| backend.propose_task(caller, r)).await,
        _ => Err(DispatchError::UnknownTool),
    }
}
