//! Editing the root folder through the API (`api/config.rs`): projects, prompts, agents,
//! orchestrations, learned permissions. A real service on a copy of the example root folder.

use crate::common::*;
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};

async fn call(
    service: &Running,
    method: Method,
    path: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    service.call(method, path, body).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn project_create_read_update_and_delete() {
    let env = Env::new();
    let service = env.start();
    let repo = env.repo.display().to_string().replace('\\', "/");

    // Create: the project is written to the root folder and added.
    let config = json!({
        "name": "Shop Front",
        "repos": [{ "name": "web", "path": repo, "setup": "npm ci", "checks": { "test": "npm test" } }],
        "max_agents": 2,
    });
    let (status, created) = call(
        &service,
        Method::POST,
        "/projects",
        Some(json!({ "config": config })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    assert_eq!(created["id"], "shop-front");
    let file = env.root.join("projects/shop-front/project.yaml");
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(
        text.starts_with("# yaml-language-server: $schema="),
        "{text}"
    );
    assert!(env.root.join("projects/shop-front/AGENTS.md").is_file());
    let projects = service.get("/projects").await;
    let shop = projects
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == "shop-front")
        .unwrap();
    assert_eq!(shop["added"], true);

    // The same name again gets an id of its own; the same id is a conflict.
    let (status, twin) = call(
        &service,
        Method::POST,
        "/projects",
        Some(json!({ "config": config })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{twin}");
    assert_eq!(twin["id"], "shop-front-2");
    let (status, error) = call(
        &service,
        Method::POST,
        "/projects",
        Some(json!({ "id": "shop-front", "config": config })),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(error["error"]["code"], "config_exists");

    // Read, then a comment added by hand is kept by an update of another key.
    let read = service.get("/projects/shop-front/config").await;
    assert_eq!(read["config"]["name"], "Shop Front");
    assert_eq!(read["prompt"]["text"], "");
    let stale = read["hash"].as_str().unwrap().to_owned();
    std::fs::write(
        &file,
        text.replace("max_agents:", "# Hand-written note.\nmax_agents:"),
    )
    .unwrap();
    let mut changed = read["config"].clone();
    changed["name"] = json!("Shop");
    let (status, error) = call(
        &service,
        Method::PUT,
        "/projects/shop-front/config",
        Some(json!({ "hash": stale, "config": changed })),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{error}");
    assert_eq!(error["error"]["code"], "config_conflict");
    let current = error["error"]["current_hash"].as_str().unwrap().to_owned();
    let saved = service_put(
        &service,
        "/projects/shop-front/config",
        json!({ "hash": current, "config": changed }),
    )
    .await;
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.contains("name: Shop\n"), "{text}");
    assert!(text.contains("# Hand-written note."), "{text}");
    assert_eq!(
        saved["hash"],
        service.get("/projects/shop-front/config").await["hash"]
    );

    // Invalid content is refused with diagnostics, nothing written.
    let mut invalid = changed.clone();
    invalid["repos"] = json!([
        { "name": "web", "path": repo },
        { "name": "web", "path": repo },
    ]);
    let (status, error) = call(
        &service,
        Method::PUT,
        "/projects/shop-front/config?lang=fr",
        Some(json!({ "hash": saved["hash"], "config": invalid })),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(error["error"]["code"], "invalid_config");
    let diagnostic = &error["error"]["diagnostics"][0];
    assert_eq!(diagnostic["key"], "config.diag.duplicate_repo");
    assert!(diagnostic["message"].as_str().unwrap().contains("dépôt"));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), text);

    // The YAML text as typed: comments kept, YAML errors located, both bodies refused.
    let typed = format!(
        "# Typed in the app.\nname: Shop typed\nrepos:\n  - name: web\n    path: {}\n",
        serde_json::to_string(&repo).unwrap()
    );
    let (status, error) = call(
        &service,
        Method::PUT,
        "/projects/shop-front/config",
        Some(json!({ "hash": saved["hash"], "text": "name: [oops\n" })),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{error}");
    assert!(error["error"]["diagnostics"][0]["line"].is_u64(), "{error}");
    let (status, _) = call(
        &service,
        Method::PUT,
        "/projects/shop-front/config",
        Some(json!({ "hash": saved["hash"], "text": typed, "config": changed })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let saved = service_put(
        &service,
        "/projects/shop-front/config",
        json!({ "hash": saved["hash"], "text": typed }),
    )
    .await;
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.ends_with(&typed), "{text}");
    assert!(text.starts_with("# yaml-language-server"), "{text}");
    assert_eq!(
        saved["hash"],
        service.get("/projects/shop-front/config").await["hash"]
    );
    assert_eq!(
        service.get("/projects/shop-front/config").await["config"]["name"],
        "Shop typed"
    );

    // The prompt.
    let prompt = service_put(
        &service,
        "/projects/shop-front/prompt",
        json!({ "hash": read["prompt"]["hash"], "text": "Use pnpm.\n" }),
    )
    .await;
    assert!(prompt["hash"].is_string());
    let (status, _) = call(
        &service,
        Method::PUT,
        "/projects/shop-front/prompt",
        Some(json!({ "hash": null, "text": "again" })),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);

    // Repository status: a real git repository.
    let repos = service.get("/projects/shop-front/repos/status").await;
    assert_eq!(repos[0]["git"], true);
    assert_eq!(repos[0]["branch"], "main");
    assert_eq!(repos[0]["dirty"], 0);

    // Delete with its files; the repository stays.
    let (status, _) = call(
        &service,
        Method::DELETE,
        "/projects/shop-front?files=true",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert!(!env.root.join("projects/shop-front").exists());
    assert!(env.repo.join("README.md").is_file());
    let projects = service.get("/projects").await;
    assert!(
        !projects
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["id"] == "shop-front")
    );
}

async fn service_put(service: &Running, path: &str, body: Value) -> Value {
    let (status, value) = service.call(Method::PUT, path, Some(body)).await;
    assert!(status.is_success(), "PUT {path}: {status} {value}");
    value
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn agents_crud_with_used_by() {
    let env = Env::new();
    let service = env.start();

    // `fake-analyst` is used by `fake-flow`.
    let agent = service.get("/catalog/agents/fake-analyst").await;
    assert_eq!(agent["scope"], "root");
    assert_eq!(agent["used_by"][0]["name"], "fake-flow");
    assert_eq!(agent["used_by"][0]["kind"], "orchestration");

    // Create from a template, at the project level.
    let (status, created) = call(
        &service,
        Method::POST,
        "/catalog/agents",
        Some(json!({ "project": PROJECT, "template": "reviewer", "name": "checker" })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    assert!(env.root.join("projects/demo/agents/checker.yaml").is_file());
    let read = service
        .get(&format!("/catalog/agents/checker?project={PROJECT}"))
        .await;
    assert_eq!(read["scope"], "project");
    assert_eq!(read["project"], PROJECT);
    let (status, _) = call(&service, Method::GET, "/catalog/agents/checker", None).await;
    assert_eq!(
        status,
        StatusCode::NOT_FOUND,
        "not visible from the root level"
    );

    // Duplicate, from a structured definition, bad names.
    let (status, _) = call(
        &service,
        Method::POST,
        "/catalog/agents",
        Some(json!({ "from": "fake-analyst", "name": "fake-copy" })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, _) = call(
        &service,
        Method::POST,
        "/catalog/agents",
        Some(json!({ "definition": { "name": "solo", "harness": "fake" } })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, error) = call(
        &service,
        Method::POST,
        "/catalog/agents",
        Some(json!({ "template": "blank", "name": "../evil" })),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(error["error"]["code"], "invalid_name");

    // Update with the hash; a stale hash is a conflict.
    let mut definition = read["definition"].clone();
    definition["model"] = json!("opus");
    let (status, _) = call(
        &service,
        Method::PUT,
        &format!("/catalog/agents/checker?project={PROJECT}"),
        Some(json!({ "hash": "stale", "definition": definition })),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    service_put(
        &service,
        &format!("/catalog/agents/checker?project={PROJECT}"),
        json!({ "hash": read["hash"], "definition": definition }),
    )
    .await;
    let reread = service
        .get(&format!("/catalog/agents/checker?project={PROJECT}"))
        .await;
    assert_eq!(reread["definition"]["model"], "opus");

    // Delete: refused while used, unless forced.
    let (status, error) = call(
        &service,
        Method::DELETE,
        "/catalog/agents/fake-analyst",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(error["error"]["code"], "config_in_use");
    assert_eq!(error["error"]["used_by"][0]["name"], "fake-flow");
    let (status, _) = call(
        &service,
        Method::DELETE,
        &format!("/catalog/agents/checker?project={PROJECT}"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(!env.root.join("projects/demo/agents/checker.yaml").exists());
    let (status, _) = call(
        &service,
        Method::DELETE,
        "/catalog/agents/fake-analyst?force=true",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn orchestrations_text_validation_and_used_by() {
    let env = Env::new();
    let service = env.start();

    let read = service.get("/catalog/orchestrations/fake-flow").await;
    let text = read["text"].as_str().unwrap().to_owned();
    assert!(text.contains("plan-review"));

    // Validate only: a syntax error has a position, an unknown agent names its step's line.
    let checked = service
        .post(
            "/catalog/validate-orchestration",
            json!({ "text": "name: x\nsteps: [\n" }),
        )
        .await;
    assert_eq!(checked["valid"], false);
    assert!(checked["diagnostics"][0]["line"].is_number(), "{checked}");
    let ghost = text.replace("agent: fake-analyst", "agent: ghost");
    let checked = service
        .post(
            "/catalog/validate-orchestration",
            json!({ "name": "fake-flow", "text": ghost }),
        )
        .await;
    assert_eq!(checked["valid"], false);
    let diagnostic = &checked["diagnostics"][0];
    assert_eq!(diagnostic["key"], "config.diag.unknown_agent");
    assert!(diagnostic["line"].is_number(), "{checked}");
    let fine = service
        .post(
            "/catalog/validate-orchestration",
            json!({ "name": "fake-flow", "text": text }),
        )
        .await;
    assert_eq!(fine["valid"], true, "{fine}");

    // An invalid update is refused with the same diagnostics, a valid one keeps comments.
    let (status, error) = call(
        &service,
        Method::PUT,
        "/catalog/orchestrations/fake-flow",
        Some(json!({ "hash": read["hash"], "text": ghost })),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        error["error"]["diagnostics"][0]["key"],
        "config.diag.unknown_agent"
    );
    let commented = format!("# Reviewed weekly.\n{text}");
    service_put(
        &service,
        "/catalog/orchestrations/fake-flow",
        json!({ "hash": read["hash"], "text": commented }),
    )
    .await;
    let on_disk = std::fs::read_to_string(env.root.join("orchestrations/fake-flow.yaml")).unwrap();
    assert!(on_disk.contains("# Reviewed weekly."));

    // Create from a template, then a caller; the callee is then in use.
    let (status, created) = call(
        &service,
        Method::POST,
        "/catalog/orchestrations",
        Some(json!({ "template": "plan-then-build", "name": "quick", "agent": "fake-analyst" })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let (status, created) = call(
        &service,
        Method::POST,
        "/catalog/orchestrations",
        Some(json!({ "text": "name: outer\nsteps:\n  - id: inner\n    type: orchestration\n    use: quick\n" })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let used_by = service.get("/catalog/orchestrations/quick/used-by").await;
    assert_eq!(used_by[0]["name"], "outer");
    let (status, error) = call(
        &service,
        Method::DELETE,
        "/catalog/orchestrations/quick",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(error["error"]["used_by"][0]["name"], "outer");

    // Listed for a project.
    let list = service
        .get(&format!("/catalog/orchestrations?project={PROJECT}"))
        .await;
    assert!(
        list.as_array()
            .unwrap()
            .iter()
            .any(|o| o["name"] == "quick")
    );
}

/// "Always" for the folder of a file: the folder goes into `project.yaml`, a folder that is too
/// wide is refused and leaves the request open.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn always_allow_for_a_folder_is_written() {
    let env = Env::new();
    let folder = std::env::temp_dir().join("hp-always");
    let file = folder.join("deep").join("docs.py");
    let script = format!(
        r#"
turns:
  - events:
      - {{ type: permission_requested, request_id: p1, tool: Edit, input: {{ file_path: {} }} }}
      - {{ type: message, text: "Plan written." }}
"#,
        json!(file)
    );
    let service = Running::start(env.config_with_script(&script));
    let task = service.new_task("Learn a folder").await;
    service.run(&task).await;
    let item = service.wait_for_inbox().await;
    let path = format!("/inbox/{}/answer", item["request"].as_str().unwrap());
    let answer = |folder: &std::path::Path| {
        Some(json!({ "decision": "allow_always_project", "folder": folder }))
    };

    let drive = file.ancestors().last().unwrap();
    let (status, body) = call(&service, Method::POST, &path, answer(drive)).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    let (status, body) = call(&service, Method::POST, &path, answer(&folder)).await;
    assert!(status.is_success(), "{status} {body}");

    let learned = wait_for("the learned folder in project.yaml", || async {
        let learned = service
            .get(&format!("/projects/{PROJECT}/learned-permissions"))
            .await;
        (!learned["project"]["rules"]["edit_files"].is_null()).then_some(learned)
    })
    .await;
    assert_eq!(
        learned["project"]["rules"]["edit_files"],
        json!([folder.join("*")])
    );
}

/// The agent asks to run `npm test`; "always allow for the project" writes the rule into
/// `project.yaml`, and it can be revoked.
const PERMISSION_SCRIPT: &str = r#"
turns:
  - events:
      - { type: permission_requested, request_id: p1, tool: Bash, input: { command: "npm test" } }
      - { type: message, text: "Plan written." }
      - { type: tool_call, id: t1, name: write_artifact, input: { name: plan.md, content: "1. Print hello" } }
"#;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn always_allow_for_the_project_is_written_and_revoked() {
    let env = Env::new();
    let service = Running::start(env.config_with_script(PERMISSION_SCRIPT));
    let task = service.new_task("Learn a permission").await;
    service.run(&task).await;
    let item = service.wait_for_inbox().await;
    assert_eq!(item["kind"], "permission");
    let request = item["request"].as_str().unwrap();
    let (status, body) = call(
        &service,
        Method::POST,
        &format!("/inbox/{request}/answer"),
        Some(json!({ "decision": "allow_always_project" })),
    )
    .await;
    assert!(status.is_success(), "{status} {body}");

    let learned = wait_for("the learned rule in project.yaml", || async {
        let learned = service
            .get(&format!("/projects/{PROJECT}/learned-permissions"))
            .await;
        (!learned["project"]["rules"]["run_commands"].is_null()).then_some(learned)
    })
    .await;
    assert_eq!(learned["project"]["rules"]["run_commands"][0], "npm test");
    let text = std::fs::read_to_string(env.root.join("projects/demo/project.yaml")).unwrap();
    assert!(text.contains("learned_permissions"), "{text}");

    let (status, body) = call(
        &service,
        Method::DELETE,
        &format!("/projects/{PROJECT}/learned-permissions/run_commands?pattern=npm%20test"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let text = std::fs::read_to_string(env.root.join("projects/demo/project.yaml")).unwrap();
    assert!(!text.contains("learned_permissions"), "{text}");
    let (status, body) = call(
        &service,
        Method::DELETE,
        &format!("/projects/{PROJECT}/learned-permissions/run_commands"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    assert_eq!(body["error"]["code"], "unknown_rule");
}
