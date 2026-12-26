//! The team of a task: the offer, an agent that failed, two versions, and what a phone cannot name.

use honeypot_client::mock::MockTeam;

use super::*;

const TASK: &str = "/api/tasks/t-intervenants";
const TEAM: &str = "/api/tasks/t-intervenants/team";
const SERVICE: &str = "/api/tasks/t-intervenants/team/agents/dev-3";
const VERSIONS: &str = "/api/tasks/t-intervenants/versions/req-versions";

async fn site(case: MockTeam) -> (Site, String) {
    let client = MockClient::new().with_team(case);
    let site = Site::on(Devices::in_memory(), client);
    let pass = site.phone("Phone").await;
    (site, pass)
}

async fn read(site: &Site, path: &str, pass: &str) -> Value {
    let reply = site.read(path, pass).await;
    assert_eq!(reply.status, StatusCode::OK, "{path} {}", reply.json());
    reply.json()
}

/// The card of the task that waits, and where it is answered.
async fn ask(site: &Site, pass: &str) -> Value {
    let task = read(site, TASK, pass).await;
    let asked = task["ask"]["card"].clone();
    match asked.is_object() {
        true => asked,
        // A question comes first on the page.
        false => task["questions"][0].clone(),
    }
}

#[tokio::test]
async fn a_team_is_started_once_for_the_plan_shown() {
    let (site, pass) = site(MockTeam::Proposal).await;
    let card = ask(&site, &pass).await;
    assert_eq!(card["team"], "offer", "{card}");
    assert_eq!(card["sentence"], "Start 3 agents?", "{card}");
    let page = read(&site, TEAM, &pass).await;
    let offer = &page["offer"];
    assert_eq!(offer["parts"].as_array().map(Vec::len), Some(3), "{page}");
    assert_eq!(offer["start"], "Start the 3 agents");
    // The plan can still be sent back, and is not approved on its own.
    let plan = page["plan"].as_str().expect("the plan");
    let plan = read(&site, &format!("/api/requests/{plan}"), &pass).await;
    assert_eq!(plan["choices"].as_array().map(Vec::len), Some(1), "{plan}");
    assert_eq!(plan["choices"][0]["kind"], "request_changes");
    assert_eq!(plan["guided"], false, "{plan}");
    let id = plan["card"]["id"].as_str().expect("an id");
    let approve = json!({ "kind": "approve", "seen": plan["seen"], "confirmed": true });
    let approve = site
        .write(&format!("/api/requests/{id}/answer"), &pass, approve)
        .await;
    assert_eq!(approve.refusal(), refused(400, "not_a_choice"));

    let version = offer["version"].as_u64().expect("a version");
    let name = offer["document"].clone();
    let seen = offer["seen"].clone();
    assert!(
        seen.is_string(),
        "the code that waits with the plan: {page}"
    );
    let body = |key: &str, version: u64| {
        json!({
            "key": key, "document": name, "version": version, "seen": seen,
            "start": true, "confirmed": true,
        })
    };
    let other = site.write(TEAM, &pass, body("a", version + 1)).await;
    assert_eq!(other.refusal(), refused(409, "state_changed"));
    // Another plan took its place, at the same version.
    let mut other = body("o", version);
    other["document"] = json!("other-plan");
    let other = site.write(TEAM, &pass, other).await;
    assert_eq!(other.refusal(), refused(409, "state_changed"));
    // The code moved since the phone showed it, or an older page says nothing of it.
    for (key, old) in [("e", json!("before")), ("f", Value::Null)] {
        let mut other = body(key, version);
        other["seen"] = old;
        let other = site.write(TEAM, &pass, other).await;
        assert_eq!(other.refusal(), refused(409, "code_changed"));
    }
    if offer["confirm"].is_object() {
        let mut unasked = body("b", version);
        unasked["confirmed"] = json!(false);
        let reply = site.write(TEAM, &pass, unasked).await;
        assert_eq!(reply.refusal(), refused(409, "confirmation_required"));
    }
    for _ in 0..2 {
        let reply = site.write(TEAM, &pass, body("c", version)).await;
        assert_eq!(reply.status, StatusCode::OK, "{}", reply.json());
    }
    let late = site.write(TEAM, &pass, body("d", version)).await;
    assert_eq!(late.refusal(), refused(409, "already_answered"));
}

#[tokio::test]
async fn the_agents_are_in_groups() {
    let (site, pass) = site(MockTeam::Working).await;
    let task = read(&site, TASK, &pass).await;
    assert_eq!(task["team"]["title"], "2 agents at work", "{task}");
    let page = read(&site, TEAM, &pass).await;
    let team = &page["team"];
    let groups = team["groups"].as_array().expect("groups").iter();
    let titles: Vec<_> = groups.map(|group| group["title"].as_str()).collect();
    assert_eq!(titles, [Some("At work"), Some("Waiting"), Some("Finished")]);
    let shared = &team["shared"][0];
    assert_eq!(shared["path"], "src/Speakers.tsx");
    // The file is named by its place in the team, and only read.
    let which = shared["compare"]["which"].as_str().expect("a name");
    assert_eq!(which, "shared-0-exec-t-intervenants");
    let path = format!("{TASK}/versions/{which}");
    let versions = read(&site, &path, &pass).await;
    assert!(versions["settle"].is_null(), "{versions}");
    assert!(versions["read_only"].is_string());
    let body = json!({ "key": "a", "keep": "left", "confirmed": true });
    let reply = site.write(&path, &pass, body).await;
    assert_eq!(reply.refusal(), refused(404, "not_found"));
}

#[tokio::test]
async fn an_agent_that_failed_gets_one_choice() {
    let (site, pass) = site(MockTeam::Failed).await;
    let card = ask(&site, &pass).await;
    assert_eq!(card["team"], "team", "{card}");
    assert_eq!(card["sentence"], "Service failed. What next?");
    let request = card["id"].as_str().expect("an id");
    let request = read(&site, &format!("/api/requests/{request}"), &pass).await;
    assert_eq!(request["choices"], json!([]), "{request}");
    let team = read(&site, TEAM, &pass).await["team"].clone();
    let down = &team["down"][0];
    assert_eq!(down["choices"].as_array().map(Vec::len), Some(3), "{down}");
    assert_eq!(down["choices"][0]["primary"], true);

    let body = |key: &str, choice: &str| {
        json!({
            "key": key, "run": team["run"], "request": down["request"],
            "choice": choice, "confirmed": true,
        })
    };
    let mut other = body("a", "restart");
    other["run"] = json!("exec-of-another-task");
    let reply = site.write(SERVICE, &pass, other).await;
    assert_eq!(reply.refusal(), refused(409, "state_changed"));
    // The agent failed again since the phone read it.
    let mut other = body("e", "restart");
    other["request"] = json!("req-before");
    let reply = site.write(SERVICE, &pass, other).await;
    assert_eq!(reply.refusal(), refused(409, "state_changed"));
    let nobody = format!("{TEAM}/agents/dev-99");
    let reply = site.write(&nobody, &pass, body("b", "restart")).await;
    assert_eq!(reply.refusal(), refused(404, "not_found"));

    for _ in 0..2 {
        let reply = site.write(SERVICE, &pass, body("c", "restart")).await;
        assert_eq!(reply.status, StatusCode::OK, "{}", reply.json());
    }
    let late = site.write(SERVICE, &pass, body("d", "without_it")).await;
    assert_eq!(late.refusal(), refused(409, "already_answered"));
}

#[tokio::test]
async fn a_request_opens_the_team_of_its_own_run() {
    // The last team waits for a choice between versions; an agent of the one before failed.
    let client = MockClient::new()
        .with_team(MockTeam::TwoVersions)
        .with_earlier_team();
    let site = Site::on(Devices::in_memory(), client);
    let pass = site.phone("Phone").await;
    let last = read(&site, TEAM, &pass).await["team"].clone();
    assert_eq!(last["down"], json!([]), "{last}");
    let board = read(&site, "/api/board", &pass).await;
    let failed = (board["requests"].as_array().expect("cards").iter())
        .find(|card| card["team"] == "team")
        .unwrap_or_else(|| panic!("no failed agent: {board}"));
    let request = failed["id"].as_str().expect("an id");

    let its_team = format!("{TEAM}/requests/{request}");
    let team = read(&site, &its_team, &pass).await["team"].clone();
    assert_ne!(team["run"], last["run"]);
    assert_eq!(team["down"][0]["request"], request, "{team}");
    // Its files are those of its run, and lead back to it.
    let which = team["shared"][0]["compare"]["which"].as_str();
    let which = which.expect("a name");
    assert_ne!(which, last["shared"][0]["compare"]["which"], "{last}");
    read(&site, &format!("{TASK}/versions/{which}"), &pass).await;
    let back = read(&site, &format!("{TEAM}/requests/{which}"), &pass).await;
    assert_eq!(back["team"]["run"], team["run"]);

    let body = json!({
        "key": "a", "run": team["run"], "request": request,
        "choice": "restart", "confirmed": true,
    });
    let reply = site.write(SERVICE, &pass, body).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.json());
    let team = read(&site, &format!("{TEAM}/requests/{which}"), &pass).await["team"].clone();
    assert_eq!(team["down"], json!([]), "{team}");
}

#[tokio::test]
async fn a_supervisor_that_failed_offers_two_choices() {
    let (site, pass) = site(MockTeam::SupervisorStopped).await;
    let card = ask(&site, &pass).await;
    assert_eq!(card["sentence"], "The supervisor failed. What next?");
    let team = read(&site, TEAM, &pass).await["team"].clone();
    let down = &team["down"][0];
    assert_eq!(down["choices"].as_array().map(Vec::len), Some(2), "{down}");
    let path = format!("{TEAM}/agents/{}", down["agent"].as_str().expect("an id"));
    let body = json!({
        "key": "a", "run": team["run"], "request": down["request"],
        "choice": "let_supervisor", "confirmed": true,
    });
    let reply = site.write(&path, &pass, body).await;
    assert_eq!(reply.refusal(), refused(400, "not_a_choice"));
}

#[tokio::test]
async fn two_versions_are_settled_once_and_never_united_from_a_phone() {
    let (site, pass) = site(MockTeam::TwoVersions).await;
    let card = ask(&site, &pass).await;
    assert_eq!(card["team"], "versions", "{card}");
    assert_eq!(card["sentence"], "Two versions to choose from");
    let shown = read(&site, VERSIONS, &pass).await;
    let settle = &shown["settle"];
    assert!(settle["say"].is_string(), "{shown}");
    assert!(settle["on_pc"].is_null(), "{shown}");
    let send = |body: Value| site.write(VERSIONS, &pass, body);
    for keep in ["unite", "united"] {
        let body = json!({ "key": keep, "keep": keep, "confirmed": true });
        assert_eq!(send(body).await.refusal(), refused(400, "bad_request"));
    }
    let path = json!({ "key": "p", "keep": "left", "path": "C:/secret", "repo": "x" });
    assert_eq!(send(path).await.refusal(), refused(400, "bad_request"));
    let empty = json!({ "key": "w", "keep": "say", "text": "  ", "confirmed": true });
    assert_eq!(send(empty).await.refusal(), refused(400, "words_needed"));
    let long = json!({ "key": "l", "keep": "say", "text": "x".repeat(70_000) });
    assert_eq!(send(long).await.refusal(), refused(413, "too_large"));

    let keep = json!({ "key": "k", "keep": "right", "confirmed": true });
    for _ in 0..2 {
        let reply = send(keep.clone()).await;
        assert_eq!(reply.status, StatusCode::OK, "{}", reply.json());
    }
    let late = json!({ "key": "z", "keep": "left", "confirmed": true });
    let late = send(late).await;
    assert_eq!(late.refusal(), refused(409, "already_answered"));
}

#[tokio::test]
async fn without_a_supervisor_mixing_them_is_for_the_computer() {
    let (site, pass) = site(MockTeam::Alone).await;
    let shown = read(&site, VERSIONS, &pass).await;
    assert!(shown["settle"]["say"].is_null(), "{shown}");
    let on_pc = &shown["settle"]["on_pc"];
    let line = "To mix the two, open the task on the computer.";
    assert_eq!(on_pc, line);
    let say = json!({ "key": "a", "keep": "say", "text": "x", "confirmed": true });
    let reply = site.write(VERSIONS, &pass, say).await;
    assert_eq!(reply.refusal(), refused(400, "not_a_choice"));
}

#[tokio::test]
async fn versions_of_another_task_or_of_a_path_are_not_found() {
    let (site, pass) = site(MockTeam::TwoVersions).await;
    for which in [
        "req-perm",
        "shared-0",
        "shared-9-exec-t-intervenants",
        "shared-0-exec-t-vague",
        "shared-",
        "src%2FSpeakers.tsx",
        "..%2Fsecret",
    ] {
        let path = format!("{TASK}/versions/{which}");
        let reply = site.read(&path, &pass).await;
        assert!(reply.status.is_client_error(), "{which}");
        let body = json!({ "key": which, "keep": "left", "confirmed": true });
        let reply = site.write(&path, &pass, body).await;
        assert!(reply.status.is_client_error(), "{which}");
    }
    let reply = site
        .read("/api/tasks/t-vague/versions/req-versions", &pass)
        .await;
    assert_eq!(reply.refusal(), refused(404, "not_found"));
}

#[tokio::test]
async fn a_task_without_a_team_says_nothing_of_one() {
    let (site, pass) = site(MockTeam::NoTeam).await;
    assert!(read(&site, TASK, &pass).await["team"].is_null());
    let page = read(&site, TEAM, &pass).await;
    assert!(page["offer"].is_null() && page["team"].is_null(), "{page}");
}
