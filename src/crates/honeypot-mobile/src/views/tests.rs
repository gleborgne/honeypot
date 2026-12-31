//! What a phone is shown and may answer, over the real routes and the data of the demo.

use std::sync::Arc;

use axum::body::{Body, to_bytes};
use axum::http::{Request, header};
use honeypot_client::board::{BoardClient, NewTask};
use honeypot_client::mock::{MockClient, MockReview};
use honeypot_client::{Links, ReviewClient, ServiceClient};
use honeypot_core::mobile::{MobileChannel, MobileDevice};
use honeypot_core::{ChatId, ExecutionId, ExecutionStatus, ProjectId, TaskId};
use serde_json::{Value, json};
use tokio::sync::watch;
use tower::ServiceExt;

use crate::devices::Devices;
use crate::gateway::Gateway;
use honeypot_gate::DeviceLog;
use honeypot_gate::Door;

mod another_review;
mod counts;
mod glance;
mod logbook;
mod menu;
mod planning;
mod projects;
mod reading;
mod said_alike;
mod tickets;
mod turns;

const HOST: &str = "192.168.1.20:7422";
const REVIEW: &str = "/api/requests/req-diff";
/// A recipe of the demo that pushes at once.
const PUSHING: &str = "adversarial-review";

struct NoLog;

impl DeviceLog for NoLog {
    fn paired(&self, _device: &MobileDevice) {}
    fn revoked(&self, _device: &MobileDevice) {}
}

/// A paired phone in front of a demo.
struct Phone {
    pc: Arc<MockClient>,
    door: axum::Router,
    cookie: String,
    key: String,
    /// Keeps the door open.
    _open: watch::Sender<bool>,
}

impl Phone {
    async fn on(client: MockClient) -> Self {
        let pc = Arc::new(client);
        let gateway = Gateway::new(pc.clone(), Devices::in_memory(), Box::new(NoLog), "test");
        let (open, closing) = watch::channel(false);
        let door = gateway.router(Door::lan(HOST.parse().expect("address")), closing);
        let window = gateway.open_pairing(MobileChannel::Lan, "").expect("open");
        let mut phone = Self {
            pc,
            door,
            cookie: String::new(),
            key: String::new(),
            _open: open,
        };
        let body = json!({ "code": window.code, "name": "Phone" });
        let request = phone.request("POST", "/api/pair", Some(&body));
        let response = phone.door.clone().oneshot(request).await.expect("answer");
        let line = response.headers()[header::SET_COOKIE].to_str();
        phone.cookie = (line.expect("text").split(';').next().expect("pair")).to_owned();
        let body = to_bytes(response.into_body(), usize::MAX).await;
        let body: Value = serde_json::from_slice(&body.expect("body")).expect("json");
        phone.key = body["key"].as_str().expect("key").to_owned();
        phone
    }

    async fn reviewing(case: MockReview) -> Self {
        Self::on(MockClient::new().with_review(case)).await
    }

    fn request(&self, method: &str, path: &str, body: Option<&Value>) -> Request<Body> {
        let request = Request::builder()
            .method(method)
            .uri(path)
            .header(header::HOST, HOST)
            .header(header::ORIGIN, format!("http://{HOST}"))
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::COOKIE, &self.cookie)
            .header("x-hp-key", &self.key);
        let body = body.map_or_else(Body::empty, |body| Body::from(body.to_string()));
        request.body(body).expect("request")
    }

    /// The status and the body.
    async fn send(&self, method: &str, path: &str, body: Option<Value>) -> (u16, Value) {
        let request = self.request(method, path, body.as_ref());
        let response = self.door.clone().oneshot(request).await.expect("answer");
        let status = response.status().as_u16();
        let body = to_bytes(response.into_body(), usize::MAX).await;
        let body = serde_json::from_slice(&body.expect("body")).unwrap_or(Value::Null);
        (status, body)
    }

    async fn read(&self, path: &str) -> Value {
        let (status, body) = self.send("GET", path, None).await;
        assert_eq!(status, 200, "{path}: {body}");
        body
    }

    async fn write(&self, path: &str, body: Value) {
        let (status, body) = self.send("POST", path, Some(body)).await;
        assert!(status < 300, "{path}: {status} {body}");
    }

    /// What the PC answers to something it accepts.
    async fn told(&self, path: &str, body: Value) -> Value {
        let (status, body) = self.send("POST", path, Some(body)).await;
        assert!(status < 300, "{path}: {status} {body}");
        body
    }

    /// The status and the code of a write that must be refused.
    async fn refused(&self, path: &str, body: Value) -> (u16, String) {
        let (status, body) = self.send("POST", path, Some(body)).await;
        let code = body["error"]["code"].as_str().unwrap_or_default();
        (status, code.to_owned())
    }

    async fn answer(&self, request: &str, body: Value) {
        self.write(&format!("{request}/answer"), body).await;
    }

    async fn no(&self, request: &str, body: Value) -> (u16, String) {
        self.refused(&format!("{request}/answer"), body).await
    }

    fn waits(&self, request: &str) -> bool {
        let id = request.rsplit('/').next().expect("id");
        let inbox = self.pc.inbox().expect("inbox");
        inbox.iter().any(|decision| decision.id.as_str() == id)
    }

    fn status(&self, task: &str) -> Option<ExecutionStatus> {
        let run = self.pc.execution(&TaskId::from(task)).expect("task");
        run.map(|run| run.status)
    }
}

fn conflict(code: &str) -> (u16, String) {
    (409, code.to_owned())
}

#[tokio::test]
async fn a_task_of_several_projects_is_started_with_the_runners_of_the_main_one() {
    let phone = Phone::on(MockClient::new()).await;
    let choices = phone.read("/api/new-task").await;
    let offered = choices["projects"].as_array().expect("projects");
    let ids: Vec<&str> = (offered.iter())
        .filter_map(|project| project["id"].as_str())
        .collect();
    let [.., second, main] = ids.as_slice() else {
        panic!("two projects: {ids:?}")
    };
    let links = Links {
        projects: vec![ProjectId::from(*main), ProjectId::from(*second)],
        ..Links::default()
    };
    let task = NewTask {
        title: "Both".into(),
        links,
        ..NewTask::default()
    };
    let task = phone.pc.add_task(task).expect("created");
    let view = phone.read(&format!("/api/tasks/{task}")).await;
    assert_eq!(view["project_id"], *main, "{view}");

    // The linked project is part of what starts: the words of the form are not enough.
    let (path, form) = (format!("/api/tasks/{task}"), offered[ids.len() - 1].clone());
    let of = |runners: &Value| {
        let mut all = runners.as_array().expect("runners").iter();
        let agent = all.find(|runner| {
            runner["id"]
                .as_str()
                .is_some_and(|id| id.starts_with("agent:"))
        });
        agent.expect("an agent").clone()
    };
    let start = |key: &str, shown: Value| {
        json!({
            "key": key, "runner": shown["id"], "revision": shown["revision"], "project": *main,
        })
    };
    let old = start("k1", of(&form["runners"]));
    let refused = phone.refused(&format!("{path}/start"), old).await;
    assert_eq!(refused, conflict("recipe_changed"));
    let shown = of(&phone.read(&format!("{path}/runners")).await);
    // The right runner, on a screen that still named another project, or none.
    for (key, project) in [("k3", json!("another")), ("k4", Value::Null)] {
        let mut moved = start(key, shown.clone());
        moved["project"] = project;
        let refused = phone.refused(&format!("{path}/start"), moved).await;
        assert_eq!(refused, conflict("recipe_changed"));
    }
    assert_eq!(phone.status(task.as_str()), None);
    phone
        .write(&format!("{path}/start"), start("k2", shown))
        .await;
    assert!(phone.status(task.as_str()).is_some());
}

/// The phone opens a conversation with one more agent, whatever already runs.
#[tokio::test]
async fn one_more_agent_answers_the_words_of_the_phone() {
    let phone = Phone::on(MockClient::new()).await;
    let path = "/api/tasks/t-vague";
    let view = phone.read(path).await;
    assert_eq!(view["can_add_agent"], true, "{view}");
    let runners = phone.read(&format!("{path}/runners")).await;
    let runner = |agent: bool| {
        let mut all = runners.as_array().expect("runners").iter();
        let is = |id: &Value| id.as_str().is_some_and(|id| id.starts_with("agent:"));
        all.find(|r| is(&r["id"]) == agent).expect("one").clone()
    };
    let body = |key: &str, runner: Value, text: &str| {
        json!({
            "key": key, "text": text, "runner": runner["id"], "revision": runner["revision"],
            "project": view["project_id"], "confirmed": true,
        })
    };
    let open = format!("{path}/agents");
    for (key, runner, text) in [("k1", runner(false), "Explain"), ("k2", runner(true), "  ")] {
        let (status, _) = phone.refused(&open, body(key, runner, text)).await;
        assert_eq!(status, 400);
    }
    let words = body("k3", runner(true), "Explain the cache");
    let (status, made) = phone.send("POST", &open, Some(words)).await;
    assert_eq!(status, 200, "{made}");
    let place = &made["place"];
    let (run, agent) = (place["execution"].as_str(), place["agent"].as_str());
    let (run, agent) = (run.expect("a run"), agent.expect("an agent"));
    let page = phone.read(&format!("{path}/agents/{run}/{agent}")).await;
    assert!(page.to_string().contains("Explain the cache"), "{page}");
}

#[tokio::test]
async fn a_project_whose_folder_is_gone_leaves_the_others_their_runners() {
    let phone = Phone::on(MockClient::new()).await;
    phone.pc.lose_project(&ProjectId::from("honeypot"));
    let choices = phone.read("/api/new-task").await;
    let projects = choices["projects"].as_array().expect("projects");
    assert!(projects.len() > 1, "{choices}");
    for project in projects {
        let runners = project["runners"].as_array().expect("runners");
        assert_eq!(runners.is_empty(), project["id"] == "honeypot", "{project}");
    }
}

fn choice<'a>(view: &'a Value, kind: &str) -> &'a Value {
    let choices = view["choices"].as_array().expect("choices");
    let found = choices.iter().find(|choice| choice["kind"] == kind);
    found.unwrap_or_else(|| panic!("no {kind} in {choices:?}"))
}

// ------------------------------------------------------------------------------ the review

#[tokio::test]
async fn hand_edits_are_shown_and_their_revision_comes_back_with_the_answer() {
    let phone = Phone::reviewing(MockReview::HandEdits).await;
    let view = phone.read(REVIEW).await;
    let lines = view["hand_edits"]["lines"].as_array().expect("lines");
    assert!(
        lines
            .iter()
            .any(|line| line["text"] == "src/theme/tokens.css")
    );
    assert_eq!(view["review"]["seen"], "edited");

    let yes = |seen: Value| json!({ "kind": "approve", "seen": seen, "confirmed": true });
    for seen in [Value::Null, json!("opened")] {
        assert_eq!(phone.no(REVIEW, yes(seen)).await, conflict("code_changed"));
    }
    assert!(phone.waits(REVIEW));
    phone.answer(REVIEW, yes(json!("edited"))).await;
    assert!(!phone.waits(REVIEW));
}

#[tokio::test]
async fn asking_for_changes_says_first_that_the_hand_edits_are_put_aside() {
    let phone = Phone::reviewing(MockReview::HandEdits).await;
    let view = phone.read(REVIEW).await;
    let aside = view["hand_edits"]["put_aside"].as_str().expect("said");
    let confirm = &choice(&view, "request_changes")["confirm"];
    assert!(confirm["text"].as_str().expect("text").starts_with(aside));

    let mut body = json!({ "kind": "request_changes", "text": "Again", "seen": "edited" });
    let refused = phone.no(REVIEW, body.clone()).await;
    assert_eq!(refused, conflict("confirmation_required"));
    assert!(phone.waits(REVIEW));
    body["confirmed"] = json!(true);
    phone.answer(REVIEW, body).await;

    // In the folder of the human nothing is put aside, so there is nothing to confirm for it.
    let phone = Phone::reviewing(MockReview::SharedEdits).await;
    let view = phone.read(REVIEW).await;
    assert_eq!(view["hand_edits"]["put_aside"], Value::Null);
}

#[tokio::test]
async fn a_review_an_agent_still_works_on_cannot_be_answered() {
    let phone = Phone::reviewing(MockReview::Held).await;
    let view = phone.read(REVIEW).await;
    assert_ne!(view["card"]["held"], Value::Null, "{}", view["card"]);
    for kind in ["approve", "request_changes"] {
        assert_ne!(choice(&view, kind)["blocked"], Value::Null, "{kind}");
        let body = json!({ "kind": kind, "text": "x", "seen": "opened", "confirmed": true });
        assert_eq!(phone.no(REVIEW, body).await, conflict("code_changed"));
    }
    assert!(phone.waits(REVIEW));
}

#[tokio::test]
async fn changes_nobody_can_read_are_not_no_changes() {
    let phone = Phone::reviewing(MockReview::Unreadable).await;
    let view = phone.read(REVIEW).await;
    assert_ne!(view["review"]["unreadable"], Value::Null);
    assert_ne!(choice(&view, "approve")["blocked"], Value::Null);
    assert_eq!(choice(&view, "request_changes")["blocked"], Value::Null);

    let body = json!({ "kind": "approve", "seen": "opened", "confirmed": true });
    let unreadable = conflict("diff_unavailable");
    assert_eq!(phone.no(REVIEW, body).await, unreadable);
    assert!(phone.waits(REVIEW));
    let (status, body) = phone.send("GET", &format!("{REVIEW}/diff"), None).await;
    assert_eq!(
        (status, &body["error"]["code"]),
        (409, &json!("diff_unavailable"))
    );
}

#[tokio::test]
async fn the_changes_of_a_review_carry_the_revision_they_were_read_at() {
    let phone = Phone::reviewing(MockReview::Again).await;
    let view = phone.read(REVIEW).await;
    let diff = phone.read(&format!("{REVIEW}/diff")).await;
    assert_eq!(diff["seen"], "opened");
    let files = diff["files"].as_array().expect("files").len();
    assert_eq!(view["review"]["files"], json!(files));
    // Those of the run that asks.
    let run = ExecutionId::from("exec-t-theme");
    assert_eq!(files, phone.pc.diff(&run).expect("diff").files.len());
    let code = phone.pc.review_code(&run).expect("code");
    assert_eq!(diff["seen"], json!(code.revision));
}

// ----------------------------------------------------------------------------- runs, starts

#[tokio::test]
async fn a_button_acts_on_the_run_that_was_on_the_screen() {
    let phone = Phone::on(MockClient::new()).await;
    let task = "/api/tasks/t-azure";
    let run = phone.read(task).await["execution"].clone();
    assert!(run.is_string());
    let before = phone.status("t-azure");
    let control = format!("{task}/control");
    for other in [Value::Null, json!("exec-of-yesterday")] {
        for action in ["pause", "cancel"] {
            let body = json!({ "action": action, "execution": other, "confirmed": true });
            assert_eq!(
                phone.refused(&control, body).await,
                conflict("state_changed")
            );
        }
    }
    assert_eq!(phone.status("t-azure"), before);
    let body = json!({ "action": "pause", "execution": run });
    phone.write(&control, body).await;
    assert_eq!(phone.status("t-azure"), Some(ExecutionStatus::Paused));
}

#[tokio::test]
async fn a_recipe_that_pushes_at_once_is_confirmed_before_anything_is_created() {
    let phone = Phone::on(MockClient::new()).await;
    let choices = phone.read("/api/new-task").await;
    let projects = choices["projects"].as_array().expect("projects");
    let runner = |id: &str| {
        let project = projects.iter().find(|p| p["id"] == "honeypot");
        let runners = project.expect("project")["runners"].as_array();
        let found = runners.expect("runners").iter().find(|r| r["id"] == id);
        found.unwrap_or_else(|| panic!("no {id}")).clone()
    };
    assert_ne!(runner(PUSHING)["confirm"], Value::Null);
    assert_eq!(runner("feature-standard")["confirm"], Value::Null);

    let tasks = || phone.pc.board().expect("board").len();
    let before = tasks();
    let mut body = json!({
        "key": "k1", "text": "Watch it", "project": "honeypot", "start": PUSHING,
        "revision": runner(PUSHING)["revision"],
    });
    let asked = conflict("confirmation_required");
    assert_eq!(phone.refused("/api/tasks", body.clone()).await, asked);
    assert_eq!(tasks(), before, "nothing is created");
    body["key"] = json!("k2");
    body["confirmed"] = json!(true);
    phone.write("/api/tasks", body).await;
    assert_eq!(tasks(), before + 1);

    let start = json!({
        "key": "k3", "runner": PUSHING, "revision": runner(PUSHING)["revision"],
        "project": "honeypot",
    });
    let refused = phone.refused("/api/tasks/t-trans/start", start).await;
    assert_eq!(refused, asked);
    assert_eq!(phone.status("t-trans"), None);
}

#[tokio::test]
async fn a_yes_is_worth_nothing_for_a_recipe_edited_since() {
    let phone = Phone::on(MockClient::new()).await;
    let choices = phone.read("/api/new-task").await;
    let projects = choices["projects"].as_array().expect("projects");
    let project = projects.iter().find(|p| p["id"] == "honeypot");
    let runners = project.expect("project")["runners"].as_array();
    let runners = runners.expect("runners").clone();
    let agent = runners.iter().find(|r| {
        let id = r["id"].as_str();
        id.is_some_and(|id| id.starts_with("agent:"))
    });
    let agent = agent.expect("an agent")["id"].as_str().expect("id");
    let tasks = || phone.pc.board().expect("board").len();
    let before = tasks();
    let changed = conflict("recipe_changed");
    for (n, id) in [PUSHING, agent].into_iter().enumerate() {
        let shown = runners.iter().find(|r| r["id"] == id).expect("runner");
        // Before the edit, a phone that says nothing of what it saw is not believed.
        for (m, revision) in [Value::Null, json!("another"), shown["revision"].clone()]
            .into_iter()
            .enumerate()
        {
            if m == 2 {
                phone.pc.edit_recipe(id);
            }
            let create = json!({
                "key": format!("c{n}{m}"), "text": "Watch it", "project": "honeypot",
                "start": id, "revision": revision, "confirmed": true,
            });
            assert_eq!(phone.refused("/api/tasks", create).await, changed);
            let start = json!({
                "key": format!("s{n}{m}"), "runner": id, "revision": revision,
                "project": "honeypot", "confirmed": true,
            });
            let refused = phone.refused("/api/tasks/t-trans/start", start).await;
            assert_eq!(refused, changed);
        }
    }
    assert_eq!(tasks(), before, "nothing is created");
    assert_eq!(phone.status("t-trans"), None);
}

// ------------------------------------------------------------------------------- the chats

#[tokio::test]
async fn a_permission_the_chat_took_back_cannot_be_allowed() {
    let phone = Phone::on(MockClient::new()).await;
    let asks = |view: &Value| {
        let blocks = view["thread"]["blocks"].as_array().expect("blocks").clone();
        blocks.iter().any(|block| block["type"] == "ask")
    };
    let chat = "/api/chats/chat-quotas";
    let view = phone.read(chat).await;
    assert!(asks(&view), "{view}");

    // Its journal keeps the request without a decision.
    phone
        .pc
        .stop_chat(&ChatId::from("chat-quotas"))
        .expect("stop");
    let view = phone.read(chat).await;
    assert!(!asks(&view), "{view}");
    let request = format!("{chat}/requests/chat-perm-1");
    let body = json!({ "kind": "allow", "confirmed": true });
    let (status, code) = phone.no(&request, body).await;
    assert_eq!((status, code.as_str()), (404, "unknown_request"));
}

#[tokio::test]
async fn the_board_shows_every_task_of_the_pc() {
    let phone = Phone::on(MockClient::new()).await;
    let ended = (phone.pc.board().expect("board").into_iter())
        .find(|task| task.status.is_some_and(honeypot_client::api::is_final))
        .expect("a task that ended");
    (phone
        .pc
        .close_task(ended.project().expect("project"), &ended.id))
    .expect("close");
    let tasks = phone.pc.board().expect("board");
    assert!(tasks.iter().any(|task| task.closed_at.is_some()));
    let board = phone.read("/api/board").await;
    let groups = board["groups"].as_array().expect("groups");
    let mut shown: Vec<&str> = (groups.iter())
        .flat_map(|group| group["rows"].as_array().expect("rows"))
        .map(|row| row["id"].as_str().expect("id"))
        .collect();
    let mut all: Vec<&str> = tasks.iter().map(|task| task.id.as_str()).collect();
    shown.sort_unstable();
    all.sort_unstable();
    assert_eq!(shown, all);
}

#[tokio::test]
async fn what_git_says_of_a_task_is_read_apart() {
    let phone = Phone::on(MockClient::new()).await;
    let task = phone.read("/api/tasks/t-azure").await;
    assert_eq!(task.get("branches"), None);
    let branches = phone.read("/api/tasks/t-azure/branches").await;
    assert!(branches["text"].is_string());
}
