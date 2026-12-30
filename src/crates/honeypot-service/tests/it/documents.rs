//! Documents of a task (§8): what agents publish, who handles which item, what the human
//! changes, and the notes agents leave for each other.

use std::sync::Arc;

use crate::common::puppet::{Puppet, Puppets};
use crate::common::*;
use crate::points_sending::{send, wait_state};
use honeypot_core::HarnessKind;
use honeypot_engine::HarnessRegistry;
use honeypot_service::HarnessSetup;
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};

const LEAD: &str = "name: lead\nharness: fake\ninstructions: You lead the work.\n";

const TEAM: &str = r#"
name: team
steps:
  - id: build
    type: supervised
    supervisor: lead
    allowed_agents: [fake-analyst]
"#;

const AUDIT: &str = "# Audit\n\n## F1 - Slow query\n\nAn index is missing.\n\n\
                     ## F2 - Big images\n\nCompress them.\n";

pub struct Setup {
    pub service: Running,
    pub puppets: Puppets,
    /// `/tasks/{task}/documents`.
    pub documents: String,
    pub task: String,
    pub run: String,
}

pub async fn start(env: &Env) -> Setup {
    start_with(env, "team").await
}

pub async fn start_with(env: &Env, orchestration: &str) -> Setup {
    launch(env, json!({ "orchestration": orchestration })).await
}

pub async fn launch(env: &Env, body: Value) -> Setup {
    std::fs::write(env.root.join("agents/lead.yaml"), LEAD).unwrap();
    std::fs::write(env.root.join("orchestrations/team.yaml"), TEAM).unwrap();
    let puppets = Puppets::default();
    let mut config = env.config();
    let mut registry = HarnessRegistry::new();
    registry.register(HarnessKind::Fake, Arc::new(puppets.clone()));
    config.harnesses = HarnessSetup::Custom(registry);
    let service = Running::start(config);
    let task = service.new_task("Speed up the site").await;
    let run = service
        .post(
            &format!("/projects/{PROJECT}/tasks/{task}/executions"),
            body,
        )
        .await;
    Setup {
        service,
        puppets,
        documents: format!("/tasks/{task}/documents"),
        task,
        run: run["id"].as_str().unwrap().to_owned(),
    }
}

pub fn audit() -> Value {
    json!({
        "name": "audit",
        "kind": "audit",
        "title": "Audit of the site",
        "summary": "Two problems.",
        "content": AUDIT,
        "items": [
            { "id": "F1", "title": "Slow query", "severity": "high" },
            { "id": "F2", "title": "Big images" }
        ],
    })
}

async fn spawn(lead: &Puppet, items: &[&str]) {
    lead.ok(
        "spawn_agent",
        json!({ "profile": "fake-analyst", "task": "Fix it.", "items": items }),
    )
    .await;
}

pub fn update(item: &str, status: &str, note: &str) -> Value {
    json!({ "item": item, "status": status, "note": note })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn items_go_from_the_audit_to_the_verification() {
    let env = Env::no_repo();
    let s = start(&env).await;
    let lead = s.puppets.wait("lead", 0).await;
    let published = lead.ok("publish_document", audit()).await;
    assert_eq!(published["version"], 1, "{published}");
    let task = s.service.get(&format!("/tasks/{}", s.task)).await;
    let name = &task["document_names"][0];
    assert_eq!(name["name"], "audit");
    assert_eq!(name["title"], "Audit of the site");
    let brief = json!({ "summary": audit()["summary"], "unread": true, "changes_since": 0 });
    assert_eq!(name["report"], brief);
    // Publishing the same thing again changes nothing.
    assert_eq!(lead.ok("publish_document", audit()).await["version"], 1);

    let unknown = json!({ "profile": "fake-analyst", "task": "x", "items": ["audit#F9"] });
    let error = lead.refused("spawn_agent", unknown).await;
    assert!(error.contains("F1, F2"), "{error}");

    spawn(&lead, &["audit#f1"]).await;
    spawn(&lead, &[]).await;
    let dev = s.puppets.wait("fake-analyst", 0).await;
    let other = s.puppets.wait("fake-analyst", 1).await;
    let prompt = dev.prompts()[0].clone();
    assert!(prompt.contains("Slow query"), "{prompt}");
    assert!(prompt.contains("`audit`: Audit of the site"), "{prompt}");
    let read = dev
        .ok("read_document", json!({ "name": "audit", "item": "F1" }))
        .await;
    assert!(read.to_string().contains("An index is missing"), "{read}");
    assert!(!read.to_string().contains("Compress"), "{read}");

    // F1 is in the hands of `dev`.
    let error = other
        .refused("update_item", update("audit#F1", "done", "Mine."))
        .await;
    assert!(error.contains("fake-analyst-2"), "{error}");
    let error = other.refused("publish_document", audit_v2("other")).await;
    assert!(error.contains("lead-1"), "{error}");

    // It leaves without saying anything: it is reminded, once.
    dev.end_turn();
    let reminder = wait_for("the reminder", || async { dev.prompts().get(1).cloned() }).await;
    assert!(reminder.contains("audit#F1"), "{reminder}");
    dev.refused(
        "update_item",
        json!({ "item": "audit#F1", "status": "done" }),
    )
    .await;
    dev.ok("update_item", update("audit#F1", "done", "Index added."))
        .await;
    dev.refused(
        "update_item",
        json!({ "item": "audit#F1", "status": "verified" }),
    )
    .await;
    other
        .ok(
            "update_item",
            json!({ "item": "audit#F1", "status": "verified" }),
        )
        .await;
    dev.end_turn();

    let list = s.service.get(&s.documents).await;
    assert_eq!(list[0]["counts"]["verified"], 1, "{list}");
    assert_eq!(list[0]["author"]["agent"], "lead-1");
    assert_eq!(list[0]["author"]["name"], "lead");
    let document = s.service.get(&format!("{}/audit", s.documents)).await;
    let f1 = &document["items"][0];
    assert_eq!(f1["done_by"]["agent"], "fake-analyst-2", "{f1}");
    assert!(f1["section"].as_str().unwrap().contains("index is missing"));
    let texts: Vec<&str> = f1["log"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|e| e["text"].as_str())
        .collect();
    assert_eq!(texts, ["Index added."]);

    let task = s.service.get(&format!("/tasks/{}", s.task)).await;
    assert_eq!(task["documents"]["count"], 1, "{task}");
    assert_eq!(task["documents"]["items"]["total"], 2);
    // An audit does not say how far the task is: the steps of the recipe do.
    assert_eq!(task["progress"]["total"], 1, "{task}");
    assert_eq!(task["progress"]["current"], "build");
    let plan = json!({
        "name": "plan", "kind": "plan", "title": "Plan", "summary": "In two parts.",
        "content": "# Plan",
        "items": [{ "id": "1", "title": "Queries" }, { "id": "2", "title": "Images" }],
    });
    lead.ok("publish_document", plan).await;
    lead.ok("update_item", update("plan#1", "done", "Merged."))
        .await;
    let task = s.service.get(&format!("/tasks/{}", s.task)).await;
    assert_eq!(task["progress"]["done"], 1, "{task}");
    assert_eq!(task["progress"]["total"], 2);
    s.service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn agents_follow_the_points_of_the_human() {
    let env = Env::no_repo();
    let s = start(&env).await;
    let lead = s.puppets.wait("lead", 0).await;
    // Added while the agent works: not its business until the human sends it.
    let points = format!("/tasks/{}/points", s.task);
    for text in ["The menu is slow", "The logo is blurred"] {
        let body = json!({ "text": text, "review": false, "replaces": null });
        s.service.post(&points, body).await;
    }
    let path = format!("/tasks/{}", s.task);
    let task = s.service.get(&path).await;
    let id = task["points"][0]["id"].as_u64().unwrap();
    assert_eq!(task["points"][0]["item"]["status"], "todo");

    let listed = lead.ok("read_document", json!({})).await.to_string();
    assert!(
        listed.contains("task-points") && listed.contains("2 point(s) have not been sent"),
        "{listed}"
    );
    let second = task["points"][1]["id"].as_u64().unwrap();
    assert_eq!(send(&s, &[id, second]).await.0, StatusCode::OK);
    wait_state(&s, second, "doing").await;
    let listed = lead.ok("read_document", json!({})).await.to_string();
    assert!(listed.contains("task-points"), "{listed}");
    let read = lead.ok("read_document", json!({ "name": "task-points" }));
    let read = read.await.to_string();
    assert!(read.contains("The menu is slow") && read.contains("The logo is blurred"));
    let item = json!({ "name": "task-points", "item": id.to_string() });
    let one = lead.ok("read_document", item).await.to_string();
    assert!(
        one.contains("The menu is slow") && !one.contains("The logo is blurred"),
        "{one}"
    );

    let key = format!("task-points#{id}");
    let doing = json!({ "item": key, "status": "doing" });
    lead.ok("update_item", doing).await;
    let task = s.service.get(&path).await;
    assert_eq!(task["points"][0]["item"]["status"], "doing");
    lead.ok("update_item", update(&key, "done", "Loaded later."))
        .await;
    let task = s.service.get(&path).await;
    assert_eq!(task["points"][0]["item"]["status"], "done");
    assert_eq!(task["points"][1]["item"]["status"], "todo");

    // The human cannot rewrite what is handled already.
    let change = json!({ "text": "Another menu", "review": false, "replaces": id });
    let (status, _) = s.service.call(Method::POST, &points, Some(change)).await;
    assert_eq!(status, StatusCode::CONFLICT);

    let unknown = update("task-points#9999", "done", "x");
    lead.refused("update_item", unknown).await;
    let mut taken = audit();
    taken["name"] = json!("task-points");
    let error = lead.refused("publish_document", taken).await;
    assert!(error.contains("update_item"), "{error}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_planned_file_has_a_path_of_a_sensible_length() {
    let env = Env::no_repo();
    let s = start(&env).await;
    let lead = s.puppets.wait("lead", 0).await;
    let plan = |file: String| {
        json!({
            "name": "plan", "kind": "plan", "title": "Plan", "summary": "One part.",
            "content": "# Plan",
            "items": [{ "id": "1", "title": "Queries", "files": [file] }],
        })
    };
    let error = lead.refused("publish_document", plan("a".repeat(1001)));
    let error = error.await;
    assert!(error.contains("1000 characters"), "{error}");
    lead.ok("publish_document", plan("a".repeat(1000))).await;
    s.service.shutdown();
}

fn audit_v2(what: &str) -> Value {
    let mut new = audit();
    new["content"] = json!(format!("{AUDIT}\nMore: {what}.\n"));
    new
}

/// An old version is read as it was published, with what became of its items next to it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_old_version_keeps_the_items_it_was_published_with() {
    let env = Env::no_repo();
    let s = start(&env).await;
    let lead = s.puppets.wait("lead", 0).await;
    let path = format!("{}/audit", s.documents);
    lead.ok("publish_document", audit()).await;
    lead.ok("update_item", update("audit#F1", "done", "Index added."))
        .await;
    lead.ok("publish_document", audit_v2("second")).await;
    let mut third = audit_v2("third");
    third["title"] = json!("Audit, third pass");
    third["items"] = json!([
        { "id": "F1", "title": "Slow query of the list", "severity": "low" },
        { "id": "F2", "title": "Big images" },
        { "id": "F3", "title": "Late fonts" }
    ]);
    let published = lead.ok("publish_document", third).await;
    assert_eq!(published["version"], 3, "{published}");
    lead.ok(
        "update_item",
        update("audit#F2", "dropped", "Not worth it."),
    )
    .await;

    let rows = |items: &Value| -> Vec<String> {
        let text = |v: &Value| v.as_str().unwrap().to_owned();
        let row = |i: &Value| [&i["id"], &i["title"], &i["status"]].map(text).join("|");
        items.as_array().unwrap().iter().map(row).collect()
    };
    let today = [
        "F1|Slow query of the list|done",
        "F2|Big images|dropped",
        "F3|Late fonts|todo",
    ];
    let first = s.service.get(&format!("{path}?version=1")).await;
    assert_eq!(first["shown_version"], 1, "{first}");
    assert_eq!(first["version"], 3);
    assert_eq!(first["text"], AUDIT);
    assert_eq!(
        rows(&first["items"]),
        ["F1|Slow query|todo", "F2|Big images|todo"]
    );
    assert_eq!(first["title"], "Audit of the site");
    assert_eq!(first["items"][0]["severity"], "high");
    assert_eq!(first["items"][0]["log"], json!([]));
    assert_eq!(first["counts"]["todo"], 2);
    assert_eq!(rows(&first["tracking"]["items"]), today);
    assert_eq!(first["tracking"]["counts"]["dropped"], 1);

    // What was done before a version belongs to it.
    let second = s.service.get(&format!("{path}?version=2")).await;
    assert_eq!(
        rows(&second["items"]),
        ["F1|Slow query|done", "F2|Big images|todo"]
    );

    // The last version, without asking for one: as before.
    let last = s.service.get(&path).await;
    assert_eq!(rows(&last["items"]), today);
    assert_eq!(last["title"], "Audit, third pass");
    assert!(last.get("tracking").is_none(), "{last}");
    s.service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_human_edits_comments_and_decides() {
    let env = Env::no_repo();
    let s = start(&env).await;
    let lead = s.puppets.wait("lead", 0).await;
    lead.ok("publish_document", audit()).await;
    let path = format!("{}/audit", s.documents);

    // With any editor, straight in the folder.
    let file = env.task_folder(&s.task).document("audit");
    std::fs::write(&file, format!("{AUDIT}\nBy hand.\n")).unwrap();
    let document = s.service.get(&path).await;
    assert_eq!(document["version"], 2, "{document}");
    assert_eq!(document["updated_by"]["by"], "human");
    assert_eq!(document["author"]["by"], "agent");
    let first = s.service.get(&format!("{path}?version=1")).await;
    assert_eq!(first["text"], AUDIT);
    let (status, _) = s
        .service
        .call(Method::GET, &format!("{path}?version=9"), None)
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // An agent does not write over it without having read it.
    let error = lead.refused("publish_document", audit_v2("lead")).await;
    assert!(error.contains("based_on"), "{error}");
    let mut new = audit_v2("lead");
    new["based_on"] = json!(2);
    assert_eq!(lead.ok("publish_document", new).await["version"], 3);

    // From the application; a stale copy is refused.
    let put = |based_on: u32| json!({ "content": "# Shorter\n", "based_on": based_on });
    let (status, error) = s.service.call(Method::PUT, &path, Some(put(2))).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(error["error"]["code"], "document_changed");
    assert_eq!(error["error"]["current_version"], 3);
    let (status, document) = s.service.call(Method::PUT, &path, Some(put(3))).await;
    assert_eq!(status, StatusCode::OK, "{document}");
    assert_eq!(document["version"], 4);
    assert_eq!(document["title"], "Audit of the site");
    assert_eq!(document["items"].as_array().unwrap().len(), 2);
    let pinned = json!({ "content": "Remember this.", "title": "Pinned" });
    let (status, _) = s
        .service
        .call(
            Method::PUT,
            &format!("{}/pinned", s.documents),
            Some(pinned),
        )
        .await;
    assert_eq!(status, StatusCode::OK);

    // A comment reaches the agent in charge.
    spawn(&lead, &["audit#F1"]).await;
    let dev = s.puppets.wait("fake-analyst", 0).await;
    let comment = json!({ "text": "Think of the mobile site." });
    let item = format!("{path}/items/F1");
    let sent = s
        .service
        .post(&format!("{item}/comments"), comment.clone())
        .await;
    assert_eq!(sent["delivered_to"]["agent"], "fake-analyst-2", "{sent}");
    wait_for("the comment", || async {
        dev.prompts()
            .iter()
            .any(|p| p.contains("mobile site"))
            .then_some(())
    })
    .await;
    // Nobody is in charge of F2: the author hears about it.
    let sent = s
        .service
        .post(&format!("{path}/items/F2/comments"), comment)
        .await;
    assert_eq!(sent["delivered_to"]["agent"], "lead-1", "{sent}");

    let (status, error) = s
        .service
        .call(Method::POST, &item, Some(json!({ "status": "dropped" })))
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(error["error"]["code"], "note_required");
    let dropped = json!({ "status": "dropped", "note": "Not worth it." });
    let changed = s.service.post(&item, dropped).await;
    assert_eq!(changed["document"]["counts"]["dropped"], 1, "{changed}");

    // Everything is still there after a crash; nobody is there to hear a comment.
    s.service.crash();
    let service = env.start();
    let document = service.get(&path).await;
    assert_eq!(document["version"], 4);
    assert_eq!(document["counts"]["dropped"], 1);
    let sent = service
        .post(&format!("{item}/comments"), json!({ "text": "Noted." }))
        .await;
    assert!(sent["delivered_to"].is_null(), "{sent}");
    service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn artifacts_notes_and_progress_are_visible() {
    let env = Env::no_repo();
    let s = start(&env).await;
    let lead = s.puppets.wait("lead", 0).await;
    lead.ok(
        "write_artifact",
        json!({ "name": "report.md", "content": "# Night report\n\nAll is well.\n" }),
    )
    .await;
    // A run started by an agent keeps its names apart.
    let part = json!({ "key": "docs", "prompt": "Write.", "orchestration": ORCHESTRATION });
    lead.ok("start_run", part).await;
    let dev = s.puppets.wait("fake-analyst", 0).await;
    dev.ok(
        "write_artifact",
        json!({ "name": "report.md", "content": "Mine." }),
    )
    .await;
    let list = s.service.get(&s.documents).await;
    let mut names: Vec<(&str, &str)> = list
        .as_array()
        .unwrap()
        .iter()
        .map(|d| (d["name"].as_str().unwrap(), d["title"].as_str().unwrap()))
        .collect();
    names.sort_unstable();
    assert_eq!(
        names,
        [("docs-report", "report"), ("report", "Night report")]
    );

    dev.ok(
        "write_note",
        json!({ "topic": "Cache", "text": "The key ignores the locale." }),
    )
    .await;
    let notes = lead.ok("read_notes", json!({ "topic": "cache" })).await;
    assert!(notes.to_string().contains("ignores the locale"), "{notes}");
    let notes = s.service.get(&format!("/tasks/{}/notes", s.task)).await;
    assert_eq!(notes[0]["topic"], "cache", "{notes}");
    assert!(
        notes[0]["text"]
            .as_str()
            .unwrap()
            .contains("**fake-analyst-1, ")
    );

    lead.ok(
        "report_progress",
        json!({ "current": 2, "total": 5, "step": "Measuring" }),
    )
    .await;
    let agents = s
        .service
        .get(&format!("/executions/{}/agents", s.run))
        .await;
    assert_eq!(agents["agents"][0]["progress"]["current"], 2, "{agents}");
    assert_eq!(agents["agents"][0]["progress"]["total"], 5);
    s.service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_steps_of_a_lone_agent_are_the_progress_of_the_task() {
    let env = Env::no_repo();
    let s = start_with(&env, "agent:lead").await;
    let lead = s.puppets.wait("lead", 0).await;
    let path = format!("/tasks/{}", s.task);
    let task = s.service.get(&path).await;
    assert!(task["progress"].is_null(), "{task}");

    lead.ok(
        "report_progress",
        json!({ "current": 3, "total": 5, "step": "Compiling", "name": " Review\nscreen " }),
    )
    .await;
    // The first name stays.
    let again = json!({ "current": 3, "total": 5, "step": "Compiling", "name": "Other" });
    lead.ok("report_progress", again).await;
    let agents = s
        .service
        .get(&format!("/executions/{}/agents", s.run))
        .await;
    assert_eq!(agents["agents"][0]["label"], "Review screen", "{agents}");
    assert_eq!(agents["agents"][0]["id"], "lead-1");
    assert!(lead.prompts()[0].contains("`report_progress`"));
    let task = s.service.get(&path).await;
    assert_eq!(task["progress"]["done"], 2, "{task}");
    assert_eq!(task["progress"]["total"], 5);
    assert_eq!(task["progress"]["current"], "Compiling");

    // With a helper, the steps of one agent no longer say where the task is.
    spawn(&lead, &[]).await;
    s.puppets.wait("fake-analyst", 0).await;
    let task = s.service.get(&path).await;
    assert!(task["progress"].is_null(), "{task}");
    s.service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_steps_of_a_task_have_a_name() {
    let env = Env::no_repo();
    let s = start_with(&env, "agent:lead").await;
    let lead = s.puppets.wait("lead", 0).await;
    let path = format!("/tasks/{}", s.task);
    let named = |task: &Value| -> Vec<(String, String)> {
        let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
        let steps = task["progress"]["steps"].as_array().expect("steps");
        steps
            .iter()
            .map(|s| (text(&s["title"]), text(&s["status"])))
            .collect()
    };
    let pair = |title: &str, status: &str| (title.to_owned(), status.to_owned());

    // What the agent announces.
    let plan = json!({ "current": 1, "steps": ["Read", "Write"] });
    lead.ok("report_progress", plan).await;
    lead.ok("report_progress", json!({ "current": 2 })).await;
    let task = s.service.get(&path).await;
    assert_eq!(task["progress"]["current"], "Write", "{task}");
    assert_eq!(
        named(&task),
        [pair("Read", "completed"), pair("Write", "in_progress")]
    );

    // The items of a plan win.
    let points = json!({
        "name": "points", "kind": "plan", "title": "Points", "summary": "Two points.",
        "content": "# Points\n\n## P1\n\n## P2\n",
        "items": [{ "id": "P1", "title": "Menu" }, { "id": "P2", "title": "Colours" }],
    });
    lead.ok("publish_document", points).await;
    let doing = json!({ "item": "points#P2", "status": "doing" });
    lead.ok("update_item", doing).await;
    let task = s.service.get(&path).await;
    assert_eq!(task["progress"]["current"], "Colours", "{task}");
    assert_eq!(
        named(&task),
        [pair("Menu", "pending"), pair("Colours", "in_progress")]
    );
    s.service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_finished_agent_leaves_no_step_behind() {
    let env = Env::no_repo();
    let s = start_with(&env, "agent:lead").await;
    let lead = s.puppets.wait("lead", 0).await;
    lead.ok(
        "report_progress",
        json!({ "current": 3, "total": 5, "step": "Compiling" }),
    )
    .await;
    lead.end_turn();
    s.service.wait_for_inbox().await;
    let task = s.service.get(&format!("/tasks/{}", s.task)).await;
    assert_eq!(task["progress"]["done"], 5, "{task}");
    assert!(task["progress"]["current"].is_null(), "{task}");
    s.service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_agent_at_work_is_followed_without_being_asked() {
    let env = Env::no_repo();
    let s = start_with(&env, "agent:lead").await;
    let lead = s.puppets.wait("lead", 0).await;
    lead.uses("Read", 60);
    let path = format!("/executions/{}/agents", s.run);
    let agents = wait_for("its actions", || async {
        let agents = s.service.get(&path).await;
        let more = agents["agents"][0]["pulse"]["more_actions"].as_u64()?;
        (more > 0).then_some(agents)
    })
    .await;
    assert!(agents["agents"][0]["progress"].is_null(), "{agents}");
    lead.end_turn();
    s.service.wait_for_inbox().await;
    assert_eq!(lead.prompts().len(), 1, "{:?}", lead.prompts());
    s.service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_report_does_not_replace_a_to_do_list_with_work_left() {
    use honeypot_core::PlanStatus::{Completed, InProgress, Pending};
    let env = Env::no_repo();
    let s = start_with(&env, "agent:lead").await;
    let lead = s.puppets.wait("lead", 0).await;
    let path = format!("/executions/{}/agents", s.run);
    let step = |wanted: &'static str| {
        let (service, path) = (&s.service, &path);
        wait_for(wanted, move || async move {
            let agent = service.get(path).await["agents"][0].clone();
            (agent["progress"]["step"] == wanted).then_some(agent)
        })
    };
    lead.plan(&[
        ("Read", Completed),
        ("Write", InProgress),
        ("Test", Pending),
    ]);
    step("Write").await;
    let report = json!({ "current": 1, "total": 9, "step": "Guess", "name": "Menu" });
    let ignored = lead.ok("report_progress", report.clone()).await;
    assert_eq!(ignored["ok"], false, "{ignored}");
    assert_eq!(
        ignored["note"],
        honeypot_i18n::tr("tool.progress.ignored"),
        "{ignored}"
    );
    let agent = step("Write").await;
    assert_eq!(agent["progress"]["total"], 3, "{agent}");
    assert_eq!(agent["label"], "Menu", "its name is new: {agent}");
    // The list moves on by itself, and no longer rules once it is over.
    lead.plan(&[
        ("Read", Completed),
        ("Write", Completed),
        ("Test", InProgress),
    ]);
    step("Test").await;
    lead.plan(&[("Read", Completed), ("Check", Completed)]);
    step("Check").await;
    assert_eq!(
        lead.ok("report_progress", report).await,
        json!({"ok": true})
    );
    step("Guess").await;
    s.service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_silent_agent_is_asked_where_it_is_during_its_work() {
    let env = Env::no_repo();
    let s = start_with(&env, "agent:lead").await;
    let lead = s.puppets.wait("lead", 0).await;
    lead.ok("publish_document", audit()).await;
    lead.ok("update_item", update("audit#F1", "doing", ""))
        .await;
    let path = format!("/executions/{}/agents", s.run);
    let tracking = |actions: u64| {
        let (service, path) = (&s.service, &path);
        wait_for("its actions", move || async move {
            let agent = service.get(path).await["agents"][0].clone();
            let tracking = agent["pulse"]["tracking"].clone();
            (tracking["actions"].as_u64()? >= actions).then_some(tracking)
        })
    };
    let reminded = |count: usize| {
        let lead = &lead;
        wait_for("a reminder", move || async move {
            let prompts = lead.prompts();
            (prompts.len() > count).then_some(prompts)
        })
    };

    lead.works("Read", 0..14);
    tracking(14).await;
    assert_eq!(lead.prompts().len(), 1, "too early: {:?}", lead.prompts());

    // The reminder waits for a HoneyPot tool: none comes, it is sent.
    lead.works("Read", 14..18);
    let prompts = reminded(1).await;
    assert!(prompts[1].contains("audit#F1"), "{}", prompts[1]);
    assert!(prompts[1].contains("15 actions"), "{}", prompts[1]);

    // Without an answer, the next one waits twice as long.
    lead.works("Read", 18..44);
    let count = tracking(44).await;
    assert_eq!(lead.prompts().len(), 2, "{:?}", lead.prompts());
    assert_eq!(count["reminders"], 1, "{count}");

    // It says where it is: counted, and the next reminder comes after 15 actions again.
    lead.works("mcp__honeypot__update_item", 0..1);
    lead.works("Read", 44..62);
    reminded(2).await;
    let count = tracking(62).await;
    assert_eq!(count["signs"], 1, "{count}");
    s.service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn prose_without_extension_becomes_a_document_and_says_so() {
    let env = Env::no_repo();
    let s = start(&env).await;
    let lead = s.puppets.wait("lead", 0).await;
    let write = |name: &str, content: &str| json!({ "name": name, "content": content });
    let text = "# Night report\n\nAll is well.\n";
    let answer = lead.ok("write_artifact", write("summary", text)).await;
    assert_eq!(answer["document"]["name"], "summary", "{answer}");
    let note = answer["note"].as_str().unwrap();
    assert!(note.contains("`summary.md`"), "{note}");
    // The file keeps the name the agent gave, which a recipe may expect.
    let folder = env.task_folder(&s.task);
    let file = folder.run_artifacts(&s.run.as_str().into()).join("summary");
    assert_eq!(std::fs::read_to_string(file).unwrap(), text);
    // The expected name needs no comment.
    let answer = lead.ok("write_artifact", write("summary.md", text)).await;
    assert_eq!(answer["document"]["version"], 1, "{answer}");
    assert!(answer.get("note").is_none(), "{answer}");

    for (name, content) in [
        ("verdict", r#"{"verdict":"approved"}"#),
        ("figures", r#"{ "slow": 3 }"#),
        ("checks.txt", "All the checks pass."),
        ("build-log", "Compiling the site."),
        ("branch", "feature/menu"),
    ] {
        let answer = lead.ok("write_artifact", write(name, content)).await;
        assert!(answer.get("document").is_none(), "{answer}");
        let warning = answer["warning"].as_str().unwrap();
        assert!(warning.contains("not published as a document"), "{warning}");
    }
    let list = s.service.get(&s.documents).await;
    assert_eq!(list.as_array().unwrap().len(), 1, "{list}");
    s.service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_point_is_read_whole_whatever_its_text() {
    let env = Env::no_repo();
    let s = start(&env).await;
    let lead = s.puppets.wait("lead", 0).await;
    let mut texts: Vec<String> = (1..=12).map(|n| format!("Request number {n}.")).collect();
    texts[1] = "Before.\n\n# Critères\n\nAfter the criteria.".into();
    texts[2] = "Read this:\n\n```\nnever closed\n\n# Étape 12\n\nA trap.".into();
    let points = format!("/tasks/{}/points", s.task);
    for text in &texts {
        let body = json!({ "text": text, "review": false, "replaces": null });
        s.service.post(&points, body).await;
    }
    let task = s.service.get(&format!("/tasks/{}", s.task)).await;
    let added = task["points"].as_array().unwrap();
    assert_eq!(added.len(), texts.len());
    // The trap names a real point.
    let last = added[11]["id"].as_u64().unwrap();
    let trap = texts[2].replace("Étape 12", &format!("Étape {last}"));
    let body = json!({ "text": trap, "review": false, "replaces": added[2]["id"] });
    s.service.post(&points, body).await;
    let ids: Vec<u64> = (added.iter()).filter_map(|p| p["id"].as_u64()).collect();
    assert_eq!(send(&s, &ids).await.0, StatusCode::OK);
    wait_state(&s, last, "doing").await;

    let task = s.service.get(&format!("/tasks/{}", s.task)).await;
    for point in task["points"].as_array().unwrap() {
        let id = point["id"].as_u64().unwrap().to_string();
        for part in ["item", "section"] {
            let read = json!({ "name": "task-points", part: id });
            let read = lead.ok("read_document", read).await;
            assert_eq!(read["text"], point["text"], "{part} {id}");
        }
    }
    s.service.shutdown();
}
