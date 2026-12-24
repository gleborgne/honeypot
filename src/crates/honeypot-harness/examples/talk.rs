//! Talks to a real agent through its connector, and prints every event:
//!
//! ```sh
//! cargo run -p honeypot-harness --example talk -- <harness> <workdir> <session dir> <answer> <line>…
//! ```
//!
//! `answer` is `allow` or `deny`, for every permission. A line is a message, or:
//! `+text` a message sent as soon as the agent starts to answer the previous one, `!stop` an
//! interrupt at that moment, `!model x` / `!effort x` a setting, `!resume` the same conversation in
//! a new process.
//!
//! Environment: `TALK_MODEL`, `TALK_EFFORT`, `TALK_SYSTEM`, `TALK_COMMAND` (harness `acp`),
//! `TALK_ALLOW` and `TALK_DENY` (tools, with commas), `TALK_MCP` (the JSON of `mcpServers`),
//! `TALK_IMAGE` (a PNG, given with the first message).
//!
//! It costs what the model costs.

use std::time::Duration;

use honeypot_harness::acp_agent::AcpAgentHarness;
use honeypot_harness::claude::ClaudeHarness;
use honeypot_harness::opencode::OpencodeHarness;
use honeypot_harness::pi::PiHarness;
use honeypot_harness::{
    Harness, HarnessEvent, HarnessSession, ImageInput, LiveSettings, PermissionDecision,
    SessionSpec, UserMessage,
};

/// Longest silence of the agent.
const SILENCE: Duration = Duration::from_secs(50);

fn var(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.is_empty())
}

fn list(name: &str) -> Option<Vec<String>> {
    var(name).map(|v| v.split(',').map(str::to_owned).collect())
}

/// Prints the events until the turn ends, or until the agent starts to do something.
async fn listen(session: &mut dyn HarnessSession, allow: bool, until_start: bool) {
    loop {
        let event = match tokio::time::timeout(SILENCE, session.next_event()).await {
            Err(_) => return println!("  … silent for {} s", SILENCE.as_secs()),
            Ok(None) => return,
            Ok(Some(event)) => event,
        };
        if !matches!(event, HarnessEvent::MessageDelta { .. }) || until_start {
            let text: String = format!("{event:?}").chars().take(600).collect();
            println!("  {text}");
        }
        if let HarnessEvent::PermissionRequested { request_id, .. } = &event {
            let decision = if allow {
                PermissionDecision::Allow
            } else {
                PermissionDecision::Deny
            };
            if let Err(e) = session.answer_permission(request_id, decision).await {
                println!("  answer: {e}");
            }
        }
        let started = matches!(
            event,
            HarnessEvent::MessageDelta { .. } | HarnessEvent::ToolCall { .. }
        );
        if until_start && started {
            return;
        }
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let mut arg = |what: &str| args.next().ok_or(format!("missing: {what}"));
    let (kind, workdir) = (arg("harness")?, arg("workdir")?);
    let (session_dir, allow) = (arg("session dir")?, arg("answer")? == "allow");
    let lines: Vec<String> = args.collect();
    let harness: Box<dyn Harness> = match kind.as_str() {
        "claude" => Box::new(ClaudeHarness::default()),
        "opencode" => Box::new(OpencodeHarness::new()),
        "pi" => Box::new(PiHarness::new()),
        "acp" => Box::new(AcpAgentHarness::new()),
        other => return Err(format!("unknown harness: {other}").into()),
    };
    let mut spec = SessionSpec {
        workdir: workdir.into(),
        session_dir: Some(session_dir.into()),
        model: var("TALK_MODEL"),
        effort: var("TALK_EFFORT"),
        system_prompt: var("TALK_SYSTEM"),
        command: var("TALK_COMMAND"),
        ..SessionSpec::default()
    };
    spec.tools.allow = list("TALK_ALLOW");
    spec.tools.deny = list("TALK_DENY");
    if let Some(servers) = var("TALK_MCP") {
        let servers: serde_json::Value = serde_json::from_str(&servers)?;
        spec.mcp_config = Some(serde_json::json!({ "mcpServers": servers }));
    }
    let mut image = match var("TALK_IMAGE") {
        Some(path) => Some(ImageInput {
            media_type: "image/png".into(),
            data: std::fs::read(path)?,
        }),
        None => None,
    };

    let mut session = harness.start(spec.clone()).await?;
    println!("session {:?}", session.session_id());
    for (ix, line) in lines.iter().enumerate() {
        println!("> {line}");
        if line == "!stop" {
            session.interrupt().await?;
        } else if line == "!resume" {
            spec.resume = session.session_id().map(str::to_owned);
            session.stop().await?;
            session = harness.start(spec.clone()).await?;
        } else if let Some(model) = line.strip_prefix("!model ") {
            let model = Some(model.to_owned());
            let effort = None;
            session.configure(LiveSettings { model, effort }).await?;
        } else if let Some(effort) = line.strip_prefix("!effort ") {
            let effort = Some(effort.to_owned());
            let model = None;
            session.configure(LiveSettings { model, effort }).await?;
        } else {
            let text = line.strip_prefix('+').unwrap_or(line).to_owned();
            let images = image.take().into_iter().collect();
            session.send(UserMessage { text, images }).await?;
        }
        let joined = lines
            .get(ix + 1)
            .is_some_and(|next| next == "!stop" || next.starts_with('+'));
        listen(session.as_mut(), allow, joined).await;
    }
    session.stop().await?;
    println!("stopped");
    Ok(())
}
