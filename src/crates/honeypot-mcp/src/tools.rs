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
const SUPERVISOR_TOOLS: &[&str] = &["complete_step", "start_run"];

/// Tools of a free chat: the tasks of its project. It has no run, so the others have nothing to
/// work on.
const CHAT_TOOLS: &[&str] = &[
    "request_permission",
    "create_task",
    "list_tasks",
    "read_task",
    PROPOSE_MEMORY,
    SEARCH_MEMORY,
    ADD_POINT,
];
/// Only for the chats: an agent of a task does not give work to itself in the name of the user.
const ADD_POINT: &str = "add_point";
const PROPOSE_MEMORY: &str = "propose_memory";
const SEARCH_MEMORY: &str = "search_memory";

/// Role gating: the concierge sees only its own tools (plus the permission prompt, which
/// the engine always denies for it); no other role sees them.
fn visible(name: &str, role: Role) -> bool {
    if role == Role::TaskConcierge {
        return name == "request_permission" || TASK_CONCIERGE_TOOLS.contains(&name);
    }
    if CONCIERGE_TOOLS.contains(&name) {
        return role == Role::Concierge;
    }
    match role {
        _ if TASK_CONCIERGE_ONLY.contains(&name) => false,
        Role::Chat => CHAT_TOOLS.contains(&name),
        _ if name == ADD_POINT => false,
        Role::Concierge | Role::TaskConcierge => name == "request_permission",
        Role::Supervisor => true,
        Role::Agent => !SUPERVISOR_TOOLS.contains(&name),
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
            "Ask the user a question and wait for the answer. Use it only when you are \
             blocked on a decision that cannot be inferred from the code, the task or the \
             documentation. Blocks until the user replies, which may take a long time.",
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
        spec::<PublishDocumentRequest>(
            "publish_document",
            "Publish an audit, a plan or a report in the documents of the task, where the user \
             and every agent read it. Write it to a file first and give its `path`. Declare as \
             `items` the points somebody has to handle: each one is then followed until it is \
             verified. The same name again publishes a new version.",
        ),
        spec::<ReadDocumentRequest>(
            "read_document",
            "List the documents of the task (no `name`), or read one. Prefer one `section` or \
             one `item` to the whole text.",
        ),
        spec::<UpdateItemRequest>(
            "update_item",
            "Say where an item of a document stands: `done` with a short proof as soon as you \
             have handled it, `dropped` with the reason, `verified` after checking the work of \
             another agent, `todo` with the reason to reopen it.",
        ),
        spec::<UpdateItemsRequest>(
            "update_items",
            "`update_item` for several items in one call. The answer says which ones were \
             refused and why; the others are done.",
        ),
        spec::<WriteNoteRequest>(
            "write_note",
            "Leave a short fact for the other agents (a decision, an interface, a trap), signed \
             and added at the end of a topic. For a report, use `publish_document`. With the \
             audience `human`, it also shows in the thread of the task: at most a few times, for \
             what the person would want to know now. Nobody answers it: for a decision, use \
             ask_human.",
        ),
        spec::<ReadNotesRequest>(
            "read_notes",
            "Read the notes left by the agents of this task, or of the whole project (scope \
             `project`).",
        ),
        spec::<ReportProgressRequest>(
            "report_progress",
            "Report your plan or current step. As you advance, give the previous step's `result` \
             (e.g. 246 tests passed). Repeat the last step's number to give its result. An \
             unfinished harness to-do list takes priority.",
        ),
        spec::<SendMessageRequest>(
            "send_message",
            "Send a message to another agent, by its id: `list_agents` gives those of your run, \
             `read_task` those of another task. By default it is news, read when the agent next \
             calls a HoneyPot tool or stops. Set `needs_reply` for a question or a request; its \
             answer reaches you with the result of a HoneyPot tool or between two turns, as long \
             as you still work. Set `wait_seconds` when you need the answer now. An agent you \
             created still answers after its end: ask it to complete or correct its work rather \
             than creating another one. For a decision of the user, use ask_human.",
        ),
        spec::<ReadMessagesRequest>(
            "read_messages",
            "Read messages other agents sent you. Non-blocking; returns an empty list when there \
             is nothing new.",
        ),
        spec::<ListAgentsRequest>(
            "list_agents",
            "List the agents of this execution (role, status, who created whom), the profiles you \
             can create agents from, with their harness and model, and the harnesses you can \
             choose instead. `models_of` adds the models of one harness.",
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
             The only way to have another agent work, of any brand: `harness` and `model` replace \
             those of the profile (e.g. `codex` and a GPT model). Never start one with a command, \
             a skill or another application, even if a skill or a note says so: the user would \
             not see it and you would not get its result. \
             Returns immediately with the agent id. Give a `key` so that calling again never \
             creates a duplicate. Then either go on, or simply end your turn: you are woken up \
             with the results once your agents have finished, or at once when one of them fails \
             (sooner for one with `early_result`). Give `worker` for one piece of work: the \
             agent leaves the list of the user once it succeeds. \
             It works in the same files as you \
             unless you give it a `worktree`: do so when several agents write at the same \
             time, then merge each one with `integrate_worktree`. It never has more permissions than you. Use it \
             for independent work worth a separate context, not for small things you can do \
             yourself, and not to complete the work of an agent you already have: \
             `send_message` with `needs_reply` puts it back to work.",
        ),
        spec::<CreateWorktreeRequest>(
            "create_worktree",
            "Create a named copy of the code (a git worktree on its own branch), starting from \
             your last commit, for agents you will create with `spawn_agent`. For one agent \
             alone, `worktree: new` in `spawn_agent` is enough. Never run `git worktree add` \
             yourself: HoneyPot would not know about it.",
        ),
        spec::<IntegrateWorktreeRequest>(
            "integrate_worktree",
            "Merge the work of a worktree into your own files, once the agents working in it have \
             finished, then remove it. Commit your own changes first. On a conflict nothing \
             changes in that repository, and the answer lists the files to resolve. With \
             `ask_human`, the user chooses between the two versions of each file.",
        ),
        spec::<WaitAgentRequest>(
            "wait_agent",
            "Wait until an agent you created finishes, or the first of several with `any`, and \
             return its final status and report. \
             Blocks, possibly for a long time: when you have nothing else to do, end your turn \
             instead, you are woken up with the results. Returns early, with status `running`, \
             when another of your agents fails or when an agent asks you something.",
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
        spec::<SubmitResultRequest>(
            "submit_result",
            "When another agent created you: hand your work back to it in a few lines, just before \
             you finish. HoneyPot adds the files you changed and the last tests it saw. The agent \
             that created you reads this first, and your last message only if it asks for it.",
        ),
        spec::<WriteArtifactRequest>(
            "write_artifact",
            "Write one of the artifacts the current step must produce (for example a plan or a \
             report). Replaces any previous content of the same artifact. Markdown, and \
             prose without extension, is also published in the documents of the task: do not \
             publish it again. The answer says under which name, or why it is not one.",
        ),
        spec::<SubmitVerdictRequest>(
            "submit_verdict",
            "Submit your review verdict for the current step: approve, request_changes or \
             reject, with comments and what you checked: the user reads it, and decides. Call it \
             exactly once when your review is complete.",
        ),
        spec::<ProposeTaskRequest>(
            "propose_task",
            "Propose a follow-up task you noticed but that is out of scope for the current step. \
             It is added to the backlog for the user to accept; do not work on it yourself. When \
             the user asked for the task, use `create_task`.",
        ),
        spec::<CreateTaskRequest>(
            "create_task",
            "Create a task the user asked for. Nothing starts: the user launches it. For an \
             idea of yours, use `propose_task`.",
        ),
        spec::<ListTasksRequest>(
            "list_tasks",
            "List your task and the tasks that share a project with it: id, title, state.",
        ),
        spec::<ReadTaskRequest>(
            "read_task",
            "Read a task: statement, criteria, state, runs, notes, and the address of its live \
             agents for `send_message`.",
        ),
        spec::<AddPointRequest>(
            ADD_POINT,
            "Chat only. Add a point (one thing to do or to change) to a task, when the \
             user asks for it. Nothing starts: it waits there until the user sends it to an \
             agent. A chat has a project and no task: `list_tasks` gives the tasks of the project, \
             `create_task` adds one there, and `read_task` needs a `task` and also gives its \
             points.",
        ),
        spec::<AddTaskNoteRequest>(
            "add_task_note",
            "Leave a note in a task, for the user and its next agents. The agents already at \
             work are not told: use `send_message`.",
        ),
        spec::<ProposeMemoryRequest>(
            PROPOSE_MEMORY,
            "Propose a lasting fact for every agent to come, not yet in the memory. The user keeps \
             it or not.",
        ),
        spec::<SearchMemoryRequest>(SEARCH_MEMORY, "Read the facts kept about the project."),
        spec::<ReadSettingsRequest>(
            "read_settings",
            "Read the settings of HoneyPot, those of the projects of your task (repositories, \
             checks, permissions), and your own access. Only the user changes them.",
        ),
        spec::<StartRunRequest>(
            "start_run",
            "Supervisor only. Start a whole orchestration (a recipe the user wrote, with its own \
             steps, agents and permissions) on a part of your task, in its own copy of the code \
             starting from your last commit: commit first. Returns immediately. Then either go \
             on, or end your turn: you are woken up with its result, and merge its branch. Use \
             `spawn_agent` when a single agent is enough.",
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
            "Concierge only. Publish the digest for the user (kind `digest`, Markdown, short). \
             Call it once, then stop.",
        ),
        spec::<honeypot_core::edition::Edit>(
            "edit_summary",
            "Task concierge only. Atomically edit the reading order on significant news. Use document@version references, one optional conclusion first. Retry once only on conflict.",
        ),
        spec::<MessageAgentRequest>(
            "message_agent",
            "Concierge only. Write to an agent of the task for the user: pass on what they \
             said, or ask for what they need. Not for an agent that waits for an answer: use \
             `answer_question`.",
        ),
        spec::<AnswerQuestionRequest>(
            "answer_question",
            "Concierge only. Answer the question of an agent when the answer is already \
             written in the description, a document or a message of the user. Copy the \
             passage in `quote`. Never guess, never decide: use `leave_to_human` instead.",
        ),
        spec::<LeaveToHumanRequest>(
            "leave_to_human",
            "Concierge only. Show a question to the user now, because its answer is written \
             nowhere.",
        ),
        spec::<ReplyRequest>(
            "reply",
            "Concierge only. Write to the user in the thread of the task: a few sentences.",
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
    let task_concierge = caller.role == Role::TaskConcierge && name != "request_permission";
    if task_concierge || CONCIERGE_TOOLS.contains(&name) {
        let args = if args.is_null() { json!({}) } else { args };
        let checked = match name {
            "overview" => check::<OverviewRequest>(&args),
            "task_digest" => check::<TaskDigestRequest>(&args),
            "read_artifact" => check::<ReadArtifactRequest>(&args),
            "read_log_excerpt" => check::<ReadLogExcerptRequest>(&args),
            "notebook_read" => check::<NotebookReadRequest>(&args),
            "notebook_write" => check::<NotebookWriteRequest>(&args),
            "read_document" => check::<ReadDocumentRequest>(&args),
            "read_result" => check::<ReadResultRequest>(&args),
            "edit_summary" => check::<honeypot_core::edition::Edit>(&args),
            "message_agent" => check::<MessageAgentRequest>(&args),
            "answer_question" => check::<AnswerQuestionRequest>(&args),
            "leave_to_human" => check::<LeaveToHumanRequest>(&args),
            "reply" => check::<ReplyRequest>(&args),
            _ => check::<PostNoteRequest>(&args),
        };
        checked?;
        return backend
            .concierge_tool(caller, name, args)
            .await
            .map_err(DispatchError::Tool);
    }
    match name {
        "ask_human" => run(args, |r| backend.ask_human(caller, r)).await,
        "request_permission" => run(args, |r| backend.request_permission(caller, r)).await,
        "run_check" => run(args, |r| backend.run_check(caller, r)).await,
        "publish_document" => run(args, |r| backend.publish_document(caller, r)).await,
        "read_document" => run(args, |r| backend.read_document(caller, r)).await,
        "update_item" => run(args, |r| backend.update_item(caller, r)).await,
        "update_items" => run(args, |r| backend.update_items(caller, r)).await,
        "write_note" => run(args, |r| backend.write_note(caller, r)).await,
        "read_notes" => run(args, |r| backend.read_notes(caller, r)).await,
        "report_progress" => run(args, |r| backend.report_progress(caller, r)).await,
        "send_message" => run(args, |r| backend.send_message(caller, r)).await,
        "read_messages" => run(args, |r| backend.read_messages(caller, r)).await,
        "list_agents" => run(args, |r| backend.list_agents(caller, r)).await,
        "claim_file" => run(args, |r| backend.claim_file(caller, r)).await,
        "release_file" => run(args, |r| backend.release_file(caller, r)).await,
        "spawn_agent" => run(args, |r| backend.spawn_agent(caller, r)).await,
        "create_worktree" => run(args, |r| backend.create_worktree(caller, r)).await,
        "integrate_worktree" => run(args, |r| backend.integrate_worktree(caller, r)).await,
        "wait_agent" => run(args, |r| backend.wait_agent(caller, r)).await,
        "read_result" => run(args, |r| backend.read_result(caller, r)).await,
        "stop_agent" => run(args, |r| backend.stop_agent(caller, r)).await,
        "start_run" => run(args, |r| backend.start_run(caller, r)).await,
        "complete_step" => run(args, |r| backend.complete_step(caller, r)).await,
        "submit_result" => run(args, |r| backend.submit_result(caller, r)).await,
        "write_artifact" => run(args, |r| backend.write_artifact(caller, r)).await,
        "submit_verdict" => run(args, |r| backend.submit_verdict(caller, r)).await,
        "propose_task" => run(args, |r| backend.propose_task(caller, r)).await,
        "create_task" => run(args, |r| backend.task_call(caller, TaskCall::Create(r))).await,
        ADD_POINT => run(args, |r| backend.add_point(caller, r)).await,
        "list_tasks" => run(args, |r| backend.task_call(caller, TaskCall::List(r))).await,
        "read_task" => run(args, |r| backend.task_call(caller, TaskCall::Read(r))).await,
        "add_task_note" => run(args, |r| backend.task_call(caller, TaskCall::Note(r))).await,
        PROPOSE_MEMORY => {
            run(args, |r| {
                backend.task_call(caller, TaskCall::ProposeMemory(r))
            })
            .await
        }
        SEARCH_MEMORY => {
            run(args, |r| {
                backend.task_call(caller, TaskCall::SearchMemory(r))
            })
            .await
        }
        "read_settings" => run(args, |r| backend.task_call(caller, TaskCall::Settings(r))).await,
        _ => Err(DispatchError::UnknownTool),
    }
}
