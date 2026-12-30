//! Signing in to Claude again through the API, or elsewhere. `claude` is a small script of the
//! test and its agents are fake: the account of the person is never touched.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use crate::common::*;
use honeypot_core::HarnessKind;
use honeypot_engine::HarnessRegistry;
use honeypot_harness::account::HarnessAccount;
use honeypot_harness::fake::{FakeHarness, FakeScript};
use honeypot_service::{HarnessSetup, ServiceConfig, SignInSetup};
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};

const URL: &str = "https://claude.com/cai/oauth/authorize?state=x";
const SIGN_IN: &str = "/harnesses/claude/sign-in";

const SCRIPT: &str = "
turns:
  - events: [{ type: signed_out, message: Please sign in }]
resumed:
  - events: [{ type: message, text: Done. }]
";

/// `auth status` prints `status.json` of the folder of the account; `auth login` prints an
/// address and wants the code `good`; `auth logout` deletes that file.
fn fake_claude(dir: &Path) -> PathBuf {
    if cfg!(windows) {
        let path = dir.join("claude.cmd");
        let script = format!(
            "@echo off\r\n\
             if \"%2\"==\"status\" goto status\r\n\
             if \"%2\"==\"logout\" goto logout\r\n\
             echo Open this address: {URL}\r\n\
             <nul set /p \"=Paste code here if prompted: \"\r\n\
             set /p CODE=\r\n\
             if not \"%CODE%\"==\"good\" exit 1\r\n\
             copy /y \"%~dp0in.json\" \"%CLAUDE_CONFIG_DIR%\\status.json\" >nul\r\n\
             exit 0\r\n\
             :logout\r\n\
             del \"%CLAUDE_CONFIG_DIR%\\status.json\"\r\n\
             exit 0\r\n\
             :status\r\n\
             type \"%CLAUDE_CONFIG_DIR%\\status.json\"\r\n"
        );
        std::fs::write(&path, script).unwrap();
        path
    } else {
        let path = dir.join("claude");
        let script = format!(
            "#!/bin/sh\n\
             d=$(dirname \"$0\")\n\
             s=\"$CLAUDE_CONFIG_DIR/status.json\"\n\
             if [ \"$2\" = status ]; then cat \"$s\" 2>/dev/null || echo '{{\"loggedIn\": false}}'; exit 0; fi\n\
             if [ \"$2\" = logout ]; then rm \"$s\"; exit 0; fi\n\
             echo 'Open this address: {URL}'\n\
             printf 'Paste code here if prompted: '\n\
             read -r CODE\n\
             [ \"$CODE\" = good ] || exit 1\n\
             cp \"$d/in.json\" \"$s\"\n"
        );
        std::fs::write(&path, script).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        path
    }
}

pub struct Claude {
    pub env: Env,
    /// The folder of the account of the machine.
    pub dir: PathBuf,
    script: &'static str,
    limit: Duration,
    poll: Duration,
    /// Environment of the program.
    vars: Vec<(String, String)>,
}

impl Claude {
    fn new() -> Self {
        Self::with_script(SCRIPT)
    }

    /// The agents play `script`.
    pub fn with_script(script: &'static str) -> Self {
        let env = Env::no_repo();
        let agent = "name: fake-analyst\nharness: claude\n";
        std::fs::write(env.root.join("agents/fake-analyst.yaml"), agent).unwrap();
        let dir = env.tmp.path().join("claude");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("in.json"), r#"{"loggedIn": true}"#).unwrap();
        // Whatever the machine of the test uses.
        let mut vars: Vec<(String, String)> = [
            "ANTHROPIC_API_KEY",
            "ANTHROPIC_AUTH_TOKEN",
            "ANTHROPIC_BASE_URL",
            "CLAUDE_CODE_OAUTH_TOKEN",
            "CLAUDE_CODE_USE_BEDROCK",
            "CLAUDE_CODE_USE_VERTEX",
        ]
        .map(|name| (name.to_owned(), String::new()))
        .into();
        vars.push(("CLAUDE_CONFIG_DIR".to_owned(), dir.display().to_string()));
        let claude = Self {
            env,
            dir,
            script,
            limit: Duration::from_secs(60),
            poll: Duration::from_millis(50),
            vars,
        };
        claude.says(false);
        claude
    }

    pub fn says(&self, signed_in: bool) {
        let status = json!({ "loggedIn": signed_in }).to_string();
        std::fs::write(self.dir.join("status.json"), status).unwrap();
    }

    fn config(&self) -> ServiceConfig {
        let mut registry = HarnessRegistry::new();
        let script = FakeScript::from_yaml(self.script).unwrap();
        registry.register_bridged(HarnessKind::Claude, Arc::new(FakeHarness::new(script)));
        let mut config = self.env.config();
        config.harnesses = HarnessSetup::Custom(registry);
        let account = HarnessAccount::of_machine(HarnessKind::Claude)
            .unwrap()
            .with_binary(fake_claude(&self.dir), self.vars.clone());
        config.sign_in = SignInSetup {
            logins: vec![Arc::new(account)],
            limit: self.limit,
            poll: self.poll,
        };
        config
    }

    pub fn start(&self) -> Running {
        Running::start(self.config())
    }
}

/// A chat whose first message found Claude signed out; its path.
async fn signed_out_chat(service: &Running) -> String {
    let chat = service
        .post(
            &format!("/projects/{PROJECT}/chats"),
            json!({ "harness": "claude" }),
        )
        .await;
    let path = format!("/chats/{}", chat["id"].as_str().unwrap());
    service
        .post(&format!("{path}/messages"), json!({ "text": "Hi" }))
        .await;
    path
}

async fn status_with(service: &Running, what: &str, probe: impl Fn(&Value) -> bool) -> Value {
    wait_for(what, || async {
        let status = service.get(SIGN_IN).await;
        probe(&status).then_some(status)
    })
    .await
}

async fn answered(service: &Running, chat: &str) {
    wait_for("the answer", || async {
        let view = service.get(chat).await;
        let entries = view["entries"].as_array().unwrap().clone();
        entries.iter().any(|e| e["text"] == "Done.").then_some(())
    })
    .await;
}

pub async fn refused(service: &Running, path: &str, body: Value, code: (StatusCode, &str)) {
    let (status, answer) = service.call(Method::POST, path, Some(body)).await;
    assert_eq!((status, answer["error"]["code"].as_str().unwrap()), code);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn every_agent_goes_on_after_the_sign_in() {
    let claude = Claude::new();
    let service = claude.start();
    let task = service.new_task("Sign in").await;
    let execution = service.run(&task).await;
    let chat = signed_out_chat(&service).await;
    let status = status_with(&service, "both wait", |s| s["waiting_agents"] == 2).await;
    assert_eq!(status["signed_in"], false);
    assert_eq!(status["can_sign_in"], true);
    assert_eq!(status["external"], Value::Null);
    assert_eq!(status["flow"]["state"], "idle");
    assert_eq!(service.get(&chat).await["live"]["signed_out"], true);

    let code = format!("{SIGN_IN}/code");
    refused(
        &service,
        &code,
        json!({ "code": "good" }),
        (StatusCode::CONFLICT, "no_sign_in"),
    )
    .await;
    let started = service.post(SIGN_IN, json!({})).await;
    assert_eq!(started["flow"]["state"], "running");
    refused(
        &service,
        SIGN_IN,
        json!({}),
        (StatusCode::CONFLICT, "sign_in_running"),
    )
    .await;
    let status = status_with(&service, "the code is asked", |s| {
        s["flow"]["needs_code"] == true
    })
    .await;
    assert_eq!(status["flow"]["url"], URL);
    refused(
        &service,
        &code,
        json!({ "code": "a\nb" }),
        (StatusCode::UNPROCESSABLE_ENTITY, "invalid_code"),
    )
    .await;
    let (sent, _) = service
        .call(Method::POST, &code, Some(json!({ "code": " good " })))
        .await;
    assert_eq!(sent, StatusCode::NO_CONTENT);
    let status = status_with(&service, "signed in", |s| {
        s["flow"]["state"] == "succeeded" && s["waiting_agents"] == 0
    })
    .await;
    assert_eq!(status["signed_in"], true);
    assert_eq!(status["flow"]["url"], Value::Null);
    answered(&service, &chat).await;
    let agent = format!("/executions/{execution}/sessions/fake-analyst-1/transcript");
    answered(&service, &agent).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sign_in_done_elsewhere_is_noticed() {
    let claude = Claude::new();
    let service = claude.start();
    service.new_task("Any").await;
    let chat = signed_out_chat(&service).await;
    status_with(&service, "it waits", |s| s["waiting_agents"] == 1).await;
    // Signed out for the server only: the CLI may say yes, nothing changed yet.
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert_eq!(service.get(SIGN_IN).await["waiting_agents"], 1);
    claude.says(true);
    std::fs::write(claude.dir.join(".credentials.json"), "{}").unwrap();
    answered(&service, &chat).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_cli_that_says_yes_does_not_wake_the_agents() {
    let claude = Claude::new();
    claude.says(true);
    let service = claude.start();
    service.new_task("Any").await;
    let chat = signed_out_chat(&service).await;
    status_with(&service, "it waits", |s| s["waiting_agents"] == 1).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    let view = service.get(&chat).await;
    let kinds: Vec<&str> = view["entries"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|e| e["kind"].as_str())
        .collect();
    assert_eq!(kinds.iter().filter(|k| **k == "signed_out").count(), 1);
    assert_eq!(view["live"]["signed_out"], true);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sign_in_is_cancelled_or_ends_in_time() {
    let mut claude = Claude::new();
    let service = claude.start();
    let (status, _) = service.call(Method::DELETE, SIGN_IN, None).await;
    assert_eq!(status, StatusCode::NO_CONTENT, "nothing to cancel");
    service.post(SIGN_IN, json!({})).await;
    let (status, _) = service.call(Method::DELETE, SIGN_IN, None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let status = service.get(SIGN_IN).await;
    assert_eq!(status["flow"]["state"], "cancelled");
    assert_eq!(status["signed_in"], false);

    // A wrong code ends it, and another can start.
    service.post(SIGN_IN, json!({})).await;
    status_with(&service, "the code is asked", |s| {
        s["flow"]["needs_code"] == true
    })
    .await;
    service
        .call(
            Method::POST,
            &format!("{SIGN_IN}/code"),
            Some(json!({ "code": "bad" })),
        )
        .await;
    status_with(&service, "it failed", |s| s["flow"]["state"] == "failed").await;
    service.shutdown();

    claude.limit = Duration::from_millis(200);
    let service = claude.start();
    service.post(SIGN_IN, json!({})).await;
    status_with(&service, "too late", |s| s["flow"]["state"] == "timed_out").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_signed_out_chat_goes_on_after_a_restart_and_a_sign_in() {
    let claude = Claude::new();
    let service = claude.start();
    service.new_task("Any").await;
    let chat = signed_out_chat(&service).await;
    status_with(&service, "it waits", |s| s["waiting_agents"] == 1).await;
    service.shutdown();
    claude.says(true);
    // Nobody writes to it: the service starts it again.
    let service = claude.start();
    answered(&service, &chat).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_api_key_or_another_harness_has_no_sign_in() {
    let mut claude = Claude::new();
    claude.vars.retain(|(name, _)| name != "ANTHROPIC_API_KEY");
    claude
        .vars
        .push(("ANTHROPIC_API_KEY".to_owned(), "k".to_owned()));
    let service = claude.start();
    let status = service.get(SIGN_IN).await;
    assert_eq!(status["external"], "api_key");
    assert_eq!(status["can_sign_in"], false);
    assert_eq!(status["signed_in"], Value::Null);
    refused(
        &service,
        SIGN_IN,
        json!({}),
        (StatusCode::CONFLICT, "sign_in_external"),
    )
    .await;
    refused(
        &service,
        "/harnesses/codex/sign-in",
        json!({}),
        (StatusCode::UNPROCESSABLE_ENTITY, "sign_in_unsupported"),
    )
    .await;
}
