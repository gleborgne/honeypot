#![allow(clippy::unwrap_used)]
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use async_trait::async_trait;
use honeypot_mcp::*;
use serde_json::{Value, json};

#[derive(Default)]
struct Fake {
    wait_started: AtomicBool,
    wait_dropped: Arc<AtomicBool>,
}

struct DropFlag(Arc<AtomicBool>);
impl Drop for DropFlag {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

#[async_trait]
impl ToolBackend for Fake {
    fn mail_for(&self, caller: &CallerIdentity) -> Option<String> {
        (caller.agent == "reader").then(|| "Messages from other agents".to_owned())
    }

    async fn ask_human(
        &self,
        _: &CallerIdentity,
        req: AskHumanRequest,
    ) -> ToolResult<AskHumanResponse> {
        // Simulates a human taking a while to answer.
        tokio::time::sleep(Duration::from_millis(400)).await;
        Ok(AskHumanResponse {
            answer: format!("answer to: {}", req.question),
        })
    }
    async fn request_permission(
        &self,
        _: &CallerIdentity,
        req: PermissionRequest,
    ) -> ToolResult<PermissionDecision> {
        if req.tool_name == "Bash" {
            Ok(PermissionDecision::Deny {
                message: "no shell".into(),
                interrupt: None,
            })
        } else {
            Ok(PermissionDecision::Allow {
                updated_input: req.input,
            })
        }
    }
    async fn run_check(
        &self,
        _: &CallerIdentity,
        req: RunCheckRequest,
    ) -> ToolResult<RunCheckResponse> {
        if req.check == "missing" {
            return Err(ToolError::NotFound("check `missing`".into()));
        }
        Ok(RunCheckResponse {
            passed: true,
            exit_code: Some(0),
            output: "ok".into(),
        })
    }
    async fn publish_document(
        &self,
        _: &CallerIdentity,
        req: PublishDocumentRequest,
    ) -> ToolResult<PublishedDocument> {
        Ok(PublishedDocument {
            name: req.name,
            version: 1,
        })
    }
    async fn update_items(
        &self,
        _: &CallerIdentity,
        req: UpdateItemsRequest,
    ) -> ToolResult<UpdateItemsResponse> {
        Ok(UpdateItemsResponse {
            updated: req.items.into_iter().map(|i| i.id).collect(),
            refused: Vec::new(),
        })
    }
    async fn read_document(&self, _: &CallerIdentity, _: ReadDocumentRequest) -> ToolResult<Value> {
        Ok(json!({ "documents": [] }))
    }
    async fn update_item(&self, _: &CallerIdentity, _: UpdateItemRequest) -> ToolResult<Ack> {
        Ok(Ack::ok())
    }
    async fn write_note(&self, _: &CallerIdentity, _: WriteNoteRequest) -> ToolResult<Ack> {
        Ok(Ack::ok())
    }
    async fn read_notes(
        &self,
        c: &CallerIdentity,
        _: ReadNotesRequest,
    ) -> ToolResult<ReadNotesResponse> {
        Ok(ReadNotesResponse {
            content: format!("agent={}", c.agent),
        })
    }
    async fn report_progress(
        &self,
        _: &CallerIdentity,
        _: ReportProgressRequest,
    ) -> ToolResult<Ack> {
        Ok(Ack::ok())
    }
    async fn send_message(
        &self,
        _: &CallerIdentity,
        _: SendMessageRequest,
    ) -> ToolResult<SendMessageResponse> {
        Ok(SendMessageResponse {
            note: None,
            ok: true,
            id: None,
            answer: None,
            unanswered: false,
        })
    }
    async fn read_messages(
        &self,
        _: &CallerIdentity,
        _: ReadMessagesRequest,
    ) -> ToolResult<ReadMessagesResponse> {
        Ok(ReadMessagesResponse { messages: vec![] })
    }
    async fn list_agents(
        &self,
        _: &CallerIdentity,
        _: ListAgentsRequest,
    ) -> ToolResult<ListAgentsResponse> {
        Ok(ListAgentsResponse {
            you: String::new(),
            task: None,
            agents: vec![],
            available_profiles: vec![],
            available_harnesses: vec![],
            models: None,
        })
    }
    async fn claim_file(
        &self,
        _: &CallerIdentity,
        _: ClaimFileRequest,
    ) -> ToolResult<ClaimFileResponse> {
        Ok(ClaimFileResponse {
            granted: true,
            held_by: None,
        })
    }
    async fn release_file(&self, _: &CallerIdentity, _: ReleaseFileRequest) -> ToolResult<Ack> {
        Ok(Ack::ok())
    }
    async fn spawn_agent(
        &self,
        _: &CallerIdentity,
        _: SpawnAgentRequest,
    ) -> ToolResult<SpawnAgentResponse> {
        Ok(SpawnAgentResponse {
            agent_id: "a-1".into(),
            existing: false,
            worktree: None,
            branch: None,
            warning: None,
        })
    }
    async fn create_worktree(
        &self,
        _: &CallerIdentity,
        req: CreateWorktreeRequest,
    ) -> ToolResult<CreateWorktreeResponse> {
        Ok(CreateWorktreeResponse {
            branch: format!("hp/t/{}", req.name),
            name: req.name,
            existing: false,
            repos: Default::default(),
        })
    }
    async fn integrate_worktree(
        &self,
        _: &CallerIdentity,
        _: IntegrateWorktreeRequest,
    ) -> ToolResult<IntegrateWorktreeResponse> {
        Ok(IntegrateWorktreeResponse {
            integrated: true,
            next: None,
            repos: Default::default(),
        })
    }
    async fn wait_agent(
        &self,
        _: &CallerIdentity,
        _: WaitAgentRequest,
    ) -> ToolResult<WaitAgentResponse> {
        let _guard = DropFlag(self.wait_dropped.clone());
        self.wait_started.store(true, Ordering::SeqCst);
        std::future::pending::<()>().await;
        unreachable!()
    }
    async fn read_result(
        &self,
        _: &CallerIdentity,
        _: ReadResultRequest,
    ) -> ToolResult<ReadResultResponse> {
        Ok(ReadResultResponse {
            status: "succeeded".into(),
            result: Some("done".into()),
        })
    }
    async fn stop_agent(
        &self,
        _: &CallerIdentity,
        req: StopAgentRequest,
    ) -> ToolResult<StopAgentResponse> {
        Ok(StopAgentResponse {
            stopped: vec![req.agent_id],
        })
    }
    async fn start_run(
        &self,
        _: &CallerIdentity,
        req: StartRunRequest,
    ) -> ToolResult<StartRunResponse> {
        Ok(StartRunResponse {
            run_id: "r-1".into(),
            orchestration: req.orchestration.unwrap_or_default(),
            branch: "hp/t/r-1".into(),
            existing: false,
        })
    }
    async fn complete_step(&self, _: &CallerIdentity, _: CompleteStepRequest) -> ToolResult<Ack> {
        Ok(Ack::ok())
    }
    async fn submit_result(&self, _: &CallerIdentity, _: SubmitResultRequest) -> ToolResult<Ack> {
        Ok(Ack::ok())
    }
    async fn write_artifact(
        &self,
        _: &CallerIdentity,
        _: WriteArtifactRequest,
    ) -> ToolResult<WriteArtifactResponse> {
        Ok(WriteArtifactResponse {
            ok: true,
            document: None,
            note: None,
            warning: None,
        })
    }
    async fn submit_verdict(&self, _: &CallerIdentity, _: SubmitVerdictRequest) -> ToolResult<Ack> {
        Ok(Ack::ok())
    }
    async fn propose_task(
        &self,
        _: &CallerIdentity,
        _: ProposeTaskRequest,
    ) -> ToolResult<ProposeTaskResponse> {
        Ok(ProposeTaskResponse {
            task_id: "t-1".into(),
        })
    }
    async fn task_call(&self, _: &CallerIdentity, call: TaskCall) -> ToolResult<Value> {
        Ok(json!({ "call": format!("{call:?}") }))
    }
}

fn identity(role: Role) -> CallerIdentity {
    CallerIdentity {
        project: "p".into(),
        execution: "e1".into(),
        task: None,
        step: Some("s".into()),
        agent: "claude-1".into(),
        role,
        hidden: Vec::new(),
    }
}

struct Harness {
    server: McpServerHandle,
    registry: SessionRegistry,
    backend: Arc<Fake>,
    http: reqwest::Client,
}

async fn start() -> Harness {
    let registry = SessionRegistry::new();
    let backend = Arc::new(Fake::default());
    let server = McpServer::start(
        registry.clone(),
        backend.clone(),
        "127.0.0.1:0".parse().unwrap(),
    )
    .await
    .unwrap();
    Harness {
        server,
        registry,
        backend,
        http: reqwest::Client::new(),
    }
}

impl Harness {
    async fn rpc(&self, token: &str, method: &str, params: Value) -> Value {
        let resp = self
            .http
            .post(self.server.url())
            .bearer_auth(token)
            .json(&json!({"jsonrpc":"2.0","id":1,"method":method,"params":params}))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), 200);
        resp.json().await.unwrap()
    }

    async fn call(&self, token: &str, name: &str, args: Value) -> Value {
        self.rpc(
            token,
            "tools/call",
            json!({"name": name, "arguments": args}),
        )
        .await
    }
}

/// The JSON result of a successful `tools/call`, parsed from its single text block.
/// Results carry no `structuredContent` (see `call_tool`).
fn text_json(response: &Value) -> Value {
    assert!(
        response["result"].get("structuredContent").is_none(),
        "no structuredContent expected: {response}"
    );
    let text = response["result"]["content"][0]["text"]
        .as_str()
        .unwrap_or_else(|| panic!("no text block in {response}"));
    serde_json::from_str(text).unwrap_or_else(|e| panic!("text is not JSON: {e}"))
}

fn tool_names(list: &Value) -> Vec<String> {
    list["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap().to_string())
        .collect()
}

#[tokio::test]
async fn initialize_and_role_filtering() {
    let h = start().await;
    let agent = h.registry.register(identity(Role::Agent));
    let sup = h.registry.register(identity(Role::Supervisor));

    let init = h
        .rpc(
            agent.expose(),
            "initialize",
            json!({"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"t","version":"0"}}),
        )
        .await;
    assert_eq!(init["result"]["protocolVersion"], "2025-06-18");
    assert!(init["result"]["capabilities"]["tools"].is_object());

    let agent_tools = tool_names(&h.rpc(agent.expose(), "tools/list", json!({})).await);
    let sup_tools = tool_names(&h.rpc(sup.expose(), "tools/list", json!({})).await);
    assert_eq!(sup_tools.len(), 34);
    assert_eq!(agent_tools.len(), 32);
    // Every agent may create agents.
    for t in [
        "spawn_agent",
        "create_worktree",
        "integrate_worktree",
        "wait_agent",
        "read_result",
        "stop_agent",
    ] {
        assert!(sup_tools.iter().any(|n| n == t));
        assert!(agent_tools.iter().any(|n| n == t));
    }
    for t in ["complete_step", "start_run"] {
        assert!(sup_tools.iter().any(|n| n == t));
        assert!(!agent_tools.iter().any(|n| n == t));
    }

    // Schemas are objects and descriptions are present.
    let list = h.rpc(sup.expose(), "tools/list", json!({})).await;
    for t in list["result"]["tools"].as_array().unwrap() {
        assert_eq!(t["inputSchema"]["type"], "object", "{}", t["name"]);
        assert!(!t["description"].as_str().unwrap().is_empty());
    }

    // Hidden tool is not callable by a non-supervisor.
    let denied = h
        .call(agent.expose(), "complete_step", json!({"summary":"x"}))
        .await;
    assert_eq!(denied["error"]["code"], -32602);
    let allowed = h
        .call(
            sup.expose(),
            "spawn_agent",
            json!({"profile":"x","task":"y"}),
        )
        .await;
    assert_eq!(text_json(&allowed)["agent_id"], "a-1");
}

/// Leaving a tool out of the list saves reading. It is not a right.
#[tokio::test]
async fn a_tool_left_out_of_the_list_still_answers() {
    let h = start().await;
    let mut caller = identity(Role::Agent);
    caller.hidden = vec!["read_notes".to_owned()];
    let t = h.registry.register(caller);
    let tools = tool_names(&h.rpc(t.expose(), "tools/list", json!({})).await);
    assert_eq!(tools.len(), 31);
    assert!(!tools.contains(&"read_notes".to_owned()));
    let r = h.call(t.expose(), "read_notes", json!({})).await;
    assert_eq!(r["result"]["isError"], false);

    let chat = h.registry.register(identity(Role::Chat));
    let tools = tool_names(&h.rpc(chat.expose(), "tools/list", json!({})).await);
    let of_a_chat = [
        "request_permission",
        "create_task",
        "list_tasks",
        "read_task",
        "add_point",
        "propose_memory",
        "search_memory",
    ];
    assert_eq!(tools, of_a_chat);
}

#[tokio::test]
async fn rejects_missing_unknown_and_revoked_tokens() {
    let h = start().await;
    let t = h.registry.register(identity(Role::Agent));
    let body = json!({"jsonrpc":"2.0","id":1,"method":"ping"});

    let r = h
        .http
        .post(h.server.url())
        .json(&body)
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 401);
    let r = h
        .http
        .post(h.server.url())
        .bearer_auth("hp_wrong")
        .json(&body)
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 401);

    // The dedicated header works too.
    let r = h
        .http
        .post(h.server.url())
        .header("X-HoneyPot-Session", t.expose())
        .json(&body)
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);

    h.registry.revoke(&t);
    let r = h
        .http
        .post(h.server.url())
        .bearer_auth(t.expose())
        .json(&body)
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 401);
}

#[tokio::test]
async fn notifications_get_202() {
    let h = start().await;
    let t = h.registry.register(identity(Role::Agent));
    let r = h
        .http
        .post(h.server.url())
        .bearer_auth(t.expose())
        .json(&json!({"jsonrpc":"2.0","method":"notifications/initialized"}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 202);
}

#[tokio::test]
async fn the_concierge_sees_only_its_tools_and_nobody_else_sees_them() {
    let h = start().await;
    let concierge = h.registry.register(identity(Role::Concierge));
    let agent = h.registry.register(identity(Role::Agent));
    let sup = h.registry.register(identity(Role::Supervisor));

    let mut tools = tool_names(&h.rpc(concierge.expose(), "tools/list", json!({})).await);
    tools.sort();
    let mut expected: Vec<String> = CONCIERGE_TOOLS.iter().map(|t| (*t).to_owned()).collect();
    expected.push("request_permission".to_owned());
    expected.sort();
    assert_eq!(tools, expected);
    for token in [&agent, &sup] {
        let others = tool_names(&h.rpc(token.expose(), "tools/list", json!({})).await);
        assert!(
            others
                .iter()
                .all(|t| !CONCIERGE_TOOLS.contains(&t.as_str()))
        );
        // Refused at call time too, like an unknown tool.
        let r = h.call(token.expose(), "overview", json!({})).await;
        assert_eq!(r["error"]["code"], -32602);
    }
    // The concierge cannot call the other roles' tools.
    for (name, args) in [
        ("ask_human", json!({"question": "q"})),
        ("read_notes", json!({})),
        ("spawn_agent", json!({"profile": "x", "task": "y"})),
    ] {
        let r = h.call(concierge.expose(), name, args).await;
        assert_eq!(r["error"]["code"], -32602, "{name}");
    }
    // Its own tools reach the backend (this fake one has none: a tool error).
    let r = h.call(concierge.expose(), "overview", json!({})).await;
    assert_eq!(r["result"]["isError"], true);
    // Arguments are checked before the backend.
    let r = h
        .call(concierge.expose(), "post_note", json!({"kind": "digest"}))
        .await;
    assert_eq!(r["error"]["code"], -32602);
}

#[tokio::test]
async fn the_concierge_of_a_task_has_its_own_tools() {
    let h = start().await;
    let concierge = h.registry.register(identity(Role::TaskConcierge));
    let mut tools = tool_names(&h.rpc(concierge.expose(), "tools/list", json!({})).await);
    tools.sort();
    let mut expected: Vec<String> = TASK_CONCIERGE_TOOLS
        .iter()
        .map(|t| (*t).to_owned())
        .collect();
    expected.push("request_permission".to_owned());
    expected.sort();
    assert_eq!(tools, expected);

    for role in [Role::Agent, Role::Supervisor, Role::Chat, Role::Concierge] {
        let token = h.registry.register(identity(role));
        let tools = tool_names(&h.rpc(token.expose(), "tools/list", json!({})).await);
        assert!(
            tools
                .iter()
                .all(|t| !TASK_CONCIERGE_ONLY.contains(&t.as_str())),
            "{role:?}: {tools:?}"
        );
        let r = h.call(token.expose(), "reply", json!({"text": "x"})).await;
        assert_eq!(r["error"]["code"], -32602, "{role:?}");
    }
    // A tool it shares with the agents goes to its own host, after the same check.
    let r = h
        .call(
            concierge.expose(),
            "read_document",
            json!({"name": "audit"}),
        )
        .await;
    assert_eq!(r["result"]["isError"], true);
    let r = h
        .call(
            concierge.expose(),
            "message_agent",
            json!({"agent": "r1/dev-1"}),
        )
        .await;
    assert_eq!(r["error"]["code"], -32602);
}

#[tokio::test]
async fn tools_receive_caller_identity_and_errors_are_tool_errors() {
    let h = start().await;
    let t = h.registry.register(identity(Role::Agent));

    let r = h.call(t.expose(), "read_notes", json!({})).await;
    assert_eq!(text_json(&r)["content"], "agent=claude-1");
    assert_eq!(r["result"]["isError"], false);

    let r = h
        .call(t.expose(), "run_check", json!({"check":"missing"}))
        .await;
    assert_eq!(r["result"]["isError"], true);
    assert!(
        r["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("not found")
    );

    let r = h.call(t.expose(), "run_check", json!({"nope": 1})).await;
    assert_eq!(r["error"]["code"], -32602);

    let r = h
        .call(
            t.expose(),
            "submit_verdict",
            json!({"verdict":"request_changes","comments":"fix"}),
        )
        .await;
    assert_eq!(text_json(&r)["ok"], true);
}

#[tokio::test]
async fn waiting_mail_is_a_second_block_and_never_next_to_a_permission() {
    let h = start().await;
    let token = |role| {
        let mut reader = identity(role);
        reader.agent = "reader".into();
        h.registry.register(reader)
    };
    let (agent, chat) = (token(Role::Agent), token(Role::Chat));
    let blocks = |r: &Value| r["result"]["content"].as_array().unwrap().len();

    let r = h.call(agent.expose(), "read_notes", json!({})).await;
    assert_eq!(text_json(&r)["content"], "agent=reader");
    assert_eq!(
        r["result"]["content"][1]["text"],
        "Messages from other agents"
    );
    let edit = json!({"tool_name": "Edit", "input": {}});
    let r = h.call(agent.expose(), "request_permission", edit).await;
    assert_eq!(blocks(&r), 1);
    // An error stays alone: the mail comes with the next answer.
    let missing = json!({"check": "missing"});
    let r = h.call(agent.expose(), "run_check", missing).await;
    assert_eq!(blocks(&r), 1);
    // A chat has no run: nothing to do with the tools of one.
    let ask = json!({"question": "which db?"});
    let r = h.call(chat.expose(), "ask_human", ask).await;
    assert!(r["result"].is_null(), "{r}");
    // Only a chat adds a point: an agent does not give itself work in the name of the user.
    let point = json!({"task": "t-1", "text": "Say hello."});
    for role in [Role::Agent, Role::Supervisor, Role::Concierge] {
        let caller = token(role);
        let r = h.call(caller.expose(), "add_point", point.clone()).await;
        assert!(r["result"].is_null(), "{r}");
    }
}

#[tokio::test]
async fn long_running_call_completes() {
    let h = start().await;
    let t = h.registry.register(identity(Role::Agent));
    let started = std::time::Instant::now();
    let r = h
        .call(t.expose(), "ask_human", json!({"question":"which db?"}))
        .await;
    assert!(started.elapsed() >= Duration::from_millis(400));
    assert_eq!(text_json(&r)["answer"], "answer to: which db?");
}

#[tokio::test]
async fn permission_response_matches_claude_shape() {
    let h = start().await;
    let t = h.registry.register(identity(Role::Agent));

    let r = h
        .call(
            t.expose(),
            "request_permission",
            json!({"tool_name":"Edit","input":{"file_path":"a.rs"},"tool_use_id":"tu_1"}),
        )
        .await;
    // Claude Code reads a single text block containing the decision JSON.
    let text = r["result"]["content"][0]["text"].as_str().unwrap();
    let decision: Value = serde_json::from_str(text).unwrap();
    assert_eq!(
        decision,
        json!({"behavior":"allow","updatedInput":{"file_path":"a.rs"}})
    );

    let r = h
        .call(
            t.expose(),
            "request_permission",
            json!({"tool_name":"Bash","input":{}}),
        )
        .await;
    let decision: Value =
        serde_json::from_str(r["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(decision, json!({"behavior":"deny","message":"no shell"}));
}

#[tokio::test]
async fn client_disconnect_cancels_backend_future() {
    let h = start().await;
    let t = h.registry.register(identity(Role::Supervisor));
    let http = h.http.clone();
    let url = h.server.url();
    let token = t.expose().to_string();
    let req = tokio::spawn(async move {
        http.post(url)
            .bearer_auth(token)
            .json(&json!({"jsonrpc":"2.0","id":1,"method":"tools/call",
                "params":{"name":"wait_agent","arguments":{"agent_id":"a-1"}}}))
            .send()
            .await
    });
    for _ in 0..100 {
        if h.backend.wait_started.load(Ordering::SeqCst) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(h.backend.wait_started.load(Ordering::SeqCst));
    assert!(!h.backend.wait_dropped.load(Ordering::SeqCst));
    req.abort();
    let _ = req.await;
    for _ in 0..100 {
        if h.backend.wait_dropped.load(Ordering::SeqCst) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("backend future was not cancelled after client disconnect");
}

#[test]
fn config_snippets() {
    let reg = SessionRegistry::new();
    let t = reg.register(identity(Role::Agent));
    let c = claude_mcp_config("http://127.0.0.1:1/mcp", &t);
    assert_eq!(c["mcpServers"]["honeypot"]["type"], "http");
    assert_eq!(
        c["mcpServers"]["honeypot"]["headers"]["Authorization"],
        format!("Bearer {}", t.expose())
    );
    let a = acp_mcp_server("http://127.0.0.1:1/mcp", &t);
    assert_eq!(a["headers"][0]["name"], "Authorization");
    assert_eq!(a["name"], "honeypot");
    assert!(format!("{t:?}").contains("redacted"));
}
