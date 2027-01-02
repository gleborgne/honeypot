//! Streamable HTTP transport: a single `/mcp` endpoint speaking the JSON-RPC subset MCP
//! clients need (`initialize`, `ping`, `tools/list`, `tools/call`, notifications).
//!
//! Responses are plain `application/json` (allowed by the Streamable HTTP transport when the
//! server never needs to push server-initiated messages). There is no request timeout: a
//! long tool call is just a pending HTTP response. When the client disconnects, hyper drops
//! the handler future, which drops the backend future (cancellation).

use std::net::SocketAddr;
use std::sync::Arc;

use axum::Router;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio::task::JoinHandle;

use crate::backend::{ToolBackend, ToolError};
use crate::identity::{CallerIdentity, Role, SessionRegistry};
use crate::tools::{self, DispatchError, ToolSpec};

/// Path of the MCP endpoint.
pub const MCP_PATH: &str = "/mcp";
/// Header carrying the raw session token (alternative to `Authorization: Bearer`).
pub const SESSION_HEADER: &str = "x-honeypot-session";
/// Protocol revisions this server can speak, newest first.
pub const SUPPORTED_PROTOCOL_VERSIONS: &[&str] = &["2025-06-18", "2025-03-26", "2024-11-05"];

#[derive(Debug, thiserror::Error)]
pub enum ServerError {
    #[error("cannot bind the MCP server: {0}")]
    Bind(#[from] std::io::Error),
}

#[derive(Clone)]
struct AppState {
    registry: SessionRegistry,
    backend: Arc<dyn ToolBackend>,
    tools: Arc<Vec<ToolSpec>>,
}

/// Builds the axum router (exposed so the host can embed it if it wants).
pub fn router(registry: SessionRegistry, backend: Arc<dyn ToolBackend>) -> Router {
    let state = AppState {
        registry,
        backend,
        tools: Arc::new(tools::catalogue()),
    };
    Router::new()
        .route(
            MCP_PATH,
            post(handle_post)
                .get(method_not_allowed)
                .delete(handle_delete),
        )
        .with_state(state)
}

/// A running server. Dropping it stops the server (in-flight calls are cancelled).
pub struct McpServerHandle {
    addr: SocketAddr,
    task: JoinHandle<()>,
}

impl McpServerHandle {
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// URL to give to agents, e.g. `http://127.0.0.1:49152/mcp`.
    pub fn url(&self) -> String {
        format!("http://{}{}", self.addr, MCP_PATH)
    }

    /// Stops the server and cancels every in-flight call.
    pub fn shutdown(self) {
        self.task.abort();
    }
}

impl Drop for McpServerHandle {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// Entry point: binds and serves.
pub struct McpServer;

impl McpServer {
    /// Binds `bind` (use `127.0.0.1:0` for an ephemeral port) and starts serving.
    /// Binding a non-loopback address is the caller's responsibility to avoid.
    pub async fn start(
        registry: SessionRegistry,
        backend: Arc<dyn ToolBackend>,
        bind: SocketAddr,
    ) -> Result<McpServerHandle, ServerError> {
        let listener = TcpListener::bind(bind).await?;
        Self::serve(registry, backend, listener)
    }

    /// Starts serving on an already bound std listener (synchronous: lets a host bind first
    /// and know the URL before building the backend). Must be called inside a tokio runtime.
    pub fn start_on(
        registry: SessionRegistry,
        backend: Arc<dyn ToolBackend>,
        listener: std::net::TcpListener,
    ) -> Result<McpServerHandle, ServerError> {
        listener.set_nonblocking(true)?;
        Self::serve(registry, backend, TcpListener::from_std(listener)?)
    }

    fn serve(
        registry: SessionRegistry,
        backend: Arc<dyn ToolBackend>,
        listener: TcpListener,
    ) -> Result<McpServerHandle, ServerError> {
        let addr = listener.local_addr()?;
        let app = router(registry, backend);
        let task = tokio::spawn(async move {
            if let Err(e) = axum::serve(listener, app).await {
                tracing::error!(error = %e, "MCP server stopped");
            }
        });
        Ok(McpServerHandle { addr, task })
    }
}

async fn method_not_allowed() -> Response {
    // No server-initiated SSE stream: the spec allows answering GET with 405.
    (StatusCode::METHOD_NOT_ALLOWED, [(header::ALLOW, "POST")]).into_response()
}

async fn handle_delete(State(state): State<AppState>, headers: HeaderMap) -> Response {
    match authenticate(&state, &headers) {
        Some(_) => StatusCode::OK.into_response(),
        None => unauthorized(),
    }
}

fn unauthorized() -> Response {
    (
        StatusCode::UNAUTHORIZED,
        [(header::WWW_AUTHENTICATE, "Bearer")],
        "unauthorized",
    )
        .into_response()
}

fn authenticate(state: &AppState, headers: &HeaderMap) -> Option<CallerIdentity> {
    let from_bearer = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| {
            let (scheme, rest) = v.split_once(' ')?;
            scheme.eq_ignore_ascii_case("bearer").then(|| rest.trim())
        });
    let from_header = headers.get(SESSION_HEADER).and_then(|v| v.to_str().ok());
    let token = from_bearer.or(from_header)?;
    state.registry.resolve(token)
}

/// Rejects browser requests from non-local origins (DNS-rebinding protection, per spec).
fn origin_allowed(headers: &HeaderMap) -> bool {
    let Some(origin) = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()) else {
        return true;
    };
    let host = origin
        .split_once("://")
        .map(|(_, rest)| rest)
        .unwrap_or(origin);
    let host = host.split('/').next().unwrap_or("");
    let host = host.rsplit_once(':').map(|(h, _)| h).unwrap_or(host);
    matches!(host, "127.0.0.1" | "localhost" | "[::1]")
}

fn rpc_error(id: Value, code: i64, message: impl Into<String>) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message.into()}})
}

fn json_response(status: StatusCode, body: Value) -> Response {
    (
        status,
        [(header::CONTENT_TYPE, "application/json")],
        body.to_string(),
    )
        .into_response()
}

async fn handle_post(State(state): State<AppState>, headers: HeaderMap, body: Bytes) -> Response {
    if !origin_allowed(&headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let Some(caller) = authenticate(&state, &headers) else {
        return unauthorized();
    };
    let message: Value = match serde_json::from_slice(&body) {
        Ok(v) => v,
        Err(e) => {
            return json_response(
                StatusCode::BAD_REQUEST,
                rpc_error(Value::Null, -32700, format!("parse error: {e}")),
            );
        }
    };
    if message.is_array() {
        return json_response(
            StatusCode::BAD_REQUEST,
            rpc_error(Value::Null, -32600, "JSON-RPC batches are not supported"),
        );
    }
    let method = message.get("method").and_then(Value::as_str);
    let id = message.get("id").cloned();
    // Notifications and client responses get 202 with no body.
    let (Some(method), Some(id)) = (method, id) else {
        return StatusCode::ACCEPTED.into_response();
    };
    let params = message.get("params").cloned().unwrap_or(Value::Null);
    let reply = match method {
        "initialize" => ok(id, initialize_result(&params)),
        "ping" => ok(id, json!({})),
        "tools/list" => ok(id, list_result(&state, &caller)),
        "tools/call" => call_tool(&state, &caller, id, params).await,
        other => rpc_error(id, -32601, format!("method not found: {other}")),
    };
    json_response(StatusCode::OK, reply)
}

fn ok(id: Value, result: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "result": result})
}

fn initialize_result(params: &Value) -> Value {
    let requested = params.get("protocolVersion").and_then(Value::as_str);
    let version = requested
        .filter(|v| SUPPORTED_PROTOCOL_VERSIONS.contains(v))
        .unwrap_or(SUPPORTED_PROTOCOL_VERSIONS[0]);
    json!({
        "protocolVersion": version,
        "capabilities": {"tools": {"listChanged": false}},
        "serverInfo": {"name": "honeypot", "version": env!("CARGO_PKG_VERSION")},
        "instructions": "HoneyPot orchestration tools. Use them to coordinate with the user, \
                         other agents and the engine. Nobody reads your messages: publish what \
                         matters in the documents of the task. When you have `spawn_agent`, it \
                         is the only way to start another agent."
    })
}

fn list_result(state: &AppState, caller: &CallerIdentity) -> Value {
    json!({ "tools": described(&state.tools, caller.role, &caller.hidden) })
}

/// Size of the tools as they are described to a session, in bytes.
pub fn tools_bytes(role: Role, hidden: &[String]) -> usize {
    let tools = described(&tools::catalogue(), role, hidden);
    Value::from(tools).to_string().len()
}

fn described(tools: &[ToolSpec], role: Role, hidden: &[String]) -> Vec<Value> {
    tools
        .iter()
        .filter(|t| t.visible_to(role) && !hidden.iter().any(|h| h == t.name))
        .map(|t| {
            json!({
                "name": t.name,
                "description": t.description,
                "inputSchema": schema_for(t.name, &json!(t.input_schema), hidden),
            })
        })
        .collect()
}

/// The schema of a tool without the arguments hidden from the session (`tool.argument`), nor
/// the definitions that only they used.
fn schema_for(tool: &str, schema: &Value, hidden: &[String]) -> Value {
    let mut schema = schema.clone();
    let mut changed = false;
    for name in hidden {
        if let Some((of, argument)) = name.split_once('.')
            && of == tool
            && let Some(known) = schema.get_mut("properties").and_then(Value::as_object_mut)
        {
            changed |= known.remove(argument).is_some();
        }
    }
    // A definition may be used by another one that goes: again until nothing goes.
    while changed {
        changed = false;
        let names: Vec<String> = schema
            .get("$defs")
            .and_then(Value::as_object)
            .map(|defs| defs.keys().cloned().collect())
            .unwrap_or_default();
        for name in names {
            if !schema.to_string().contains(&format!("\"#/$defs/{name}\""))
                && let Some(defs) = schema.get_mut("$defs").and_then(Value::as_object_mut)
            {
                defs.remove(&name);
                changed = true;
            }
        }
    }
    schema
}

async fn call_tool(state: &AppState, caller: &CallerIdentity, id: Value, params: Value) -> Value {
    let Some(name) = params.get("name").and_then(Value::as_str) else {
        return rpc_error(id, -32602, "missing tool name");
    };
    let args = params.get("arguments").cloned().unwrap_or(Value::Null);
    match tools::dispatch(state.backend.as_ref(), caller, name, args).await {
        Ok(value) => {
            // Text only, no `structuredContent`: no tool declares an `outputSchema`, and Claude
            // Code maps a result that carries `structuredContent` to a non-text block, which
            // makes the `--permission-prompt-tool` answer invalid ("Expected a single text
            // block param with type=\"text\"").
            let mut content = vec![json!({"type": "text", "text": value.to_string()})];
            // Never next to a permission: see above.
            if name != "request_permission"
                && matches!(caller.role, Role::Agent | Role::Supervisor)
                && let Some(mail) = state.backend.mail_for(caller)
            {
                content.push(json!({"type": "text", "text": mail}));
            }
            ok(id, json!({"content": content, "isError": false}))
        }
        Err(DispatchError::UnknownTool) => rpc_error(id, -32602, format!("unknown tool: {name}")),
        Err(DispatchError::InvalidArguments(e)) => {
            rpc_error(id, -32602, format!("invalid arguments for {name}: {e}"))
        }
        Err(DispatchError::Tool(e)) => {
            tracing::debug!(tool = name, error = %e, "tool call failed");
            ok(id, tool_error_result(&e))
        }
    }
}

fn tool_error_result(e: &ToolError) -> Value {
    json!({"content": [{"type": "text", "text": e.to_string()}], "isError": true})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hidden_argument_leaves_with_what_only_it_used() {
        let schema = json!({
            "properties": {
                "a": {"$ref": "#/$defs/A"},
                "b": {"items": {"$ref": "#/$defs/B"}},
            },
            "$defs": {"A": {"type": "string"}, "B": {"$ref": "#/$defs/C"}, "C": {}},
        });
        let hidden = ["tool.b".to_owned(), "other.a".to_owned()];
        let left = json!({
            "properties": {"a": {"$ref": "#/$defs/A"}},
            "$defs": {"A": {"type": "string"}},
        });
        assert_eq!(schema_for("tool", &schema, &hidden), left);
        assert_eq!(schema_for("tool", &schema, &[]), schema);
    }
}
