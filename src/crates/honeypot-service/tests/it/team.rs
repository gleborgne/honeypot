//! A team from the plan (lot 5): offered once, started by the human, and what the human decides
//! when an agent fails, when the supervisor stops, or when two versions of a file remain.

use std::path::PathBuf;

use honeypot_core::projection::ExecutionState;
use honeypot_core::team_view::TeamView;
use honeypot_core::{ExecutionEvent, ExecutionId, Projection};
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};

use crate::common::puppet::Puppet;
use crate::common::*;
use crate::document_answers::again;
use crate::documents::{Setup, launch, update};

mod shown;

fn plan(service_file: &str) -> Value {
    json!({
        "name": "plan",
        "kind": "plan",
        "title": "Search the speakers",
        "summary": "Three parts.",
        "content": "# Plan",
        "items": [
            { "id": "1", "title": "Screen", "files": ["screen.txt"] },
            { "id": "2", "title": "Service", "files": [service_file] },
            { "id": "3", "title": "Sorting", "waits_for": ["2"] },
            { "id": "4", "title": "Words", "files": ["words.txt"] },
        ],
    })
}

/// A task whose plan was written, and waits for the human to read it.
async fn planned(env: &Env) -> Setup {
    planned_by(env, json!({ "orchestration": "agent:lead" })).await
}

async fn planned_by(env: &Env, body: Value) -> Setup {
    let s = launch(env, body).await;
    let lead = s.puppets.wait("lead", 0).await;
    lead.ok("publish_document", plan("service.txt")).await;
    assert_eq!(offer(&s).await, Value::Null, "its author still works");
    lead.end_turn();
    s.service.wait_for_status(&s.run, "waiting_review").await;
    s
}

fn path(s: &Setup, rest: &str) -> String {
    format!("/tasks/{}/{rest}", s.task)
}

async fn offer(s: &Setup) -> Value {
    s.service.get(&path(s, "team-proposal")).await
}

async fn offered(s: &Setup) -> Value {
    let task = s.service.get(&format!("/tasks/{}", s.task)).await;
    task["glance"]["team_offered"].clone()
}

async fn answer(s: &Setup, body: Value) -> (StatusCode, Value) {
    let path = path(s, "team-proposal");
    s.service.call(Method::POST, &path, Some(body)).await
}

async fn refused(s: &Setup, rest: &str, body: Value) -> String {
    let (status, error) = s
        .service
        .call(Method::POST, &path(s, rest), Some(body))
        .await;
    assert!(status.is_client_error(), "{rest}: {status} {error}");
    error["error"]["code"]
        .as_str()
        .or(error["code"].as_str())
        .unwrap_or_else(|| panic!("no code in {error}"))
        .to_owned()
}

async fn post(s: &Setup, rest: &str, body: Value) -> Value {
    s.service.post(&path(s, rest), body).await
}

async fn team(s: &Setup) -> Value {
    s.service.get(&path(s, "team")).await
}

/// The agents of the team, once it started.
struct Crew {
    run: String,
    supervisor: Puppet,
    screen: Puppet,
    service: Puppet,
    words: Puppet,
}

/// The planner is the first session, whatever the order of the next ones.
async fn crew(s: &Setup, run: &str) -> Crew {
    let one = "You do one part of the plan";
    let part = |title: &'static str| {
        let line = format!(". {title} (`plan#");
        s.puppets.find(title, 1, move |p| {
            let first = &p.prompts()[0];
            first.contains(one) && first.contains(&line)
        })
    };
    Crew {
        run: run.to_owned(),
        supervisor: s
            .puppets
            .find("the supervisor", 1, |p| !p.prompts()[0].contains(one))
            .await,
        screen: part("Screen").await,
        service: part("Service").await,
        words: part("Words").await,
    }
}

async fn started(s: &Setup) -> Crew {
    let (status, run) = answer(s, json!({ "start": true })).await;
    assert_eq!(status, StatusCode::CREATED, "{run}");
    crew(s, run["execution"].as_str().unwrap()).await
}

/// The agent that does the part called `title`.
async fn member(s: &Setup, title: &str) -> Value {
    let view = team(s).await;
    let agents = view["agents"].as_array().unwrap();
    let found = agents.iter().find(|a| a["label"] == title);
    found
        .unwrap_or_else(|| panic!("no {title} in {view}"))
        .clone()
}

async fn copy(env: &Env, s: &Setup, run: &str, title: &str) -> PathBuf {
    let member = member(s, title).await;
    let name = member["worktree"].as_str().unwrap().to_owned();
    env.folder_of(run).worktree(&name).join("app")
}

/// The agent of a part writes its file, commits it and hands its work back.
async fn does(env: &Env, s: &Setup, crew: &Crew, title: &str, file: &str, text: &str) {
    let (puppet, items): (_, &[&str]) = match title {
        "Screen" => (&crew.screen, &["1"]),
        "Service" => (&crew.service, &["2", "3"]),
        _ => (&crew.words, &["4"]),
    };
    let dir = copy(env, s, &crew.run, title).await;
    std::fs::write(dir.join(file), text).unwrap();
    git(&dir, &["add", "-A"]);
    git(&dir, &["commit", "-q", "-m", file]);
    puppet.writes(file);
    for item in items {
        let item = format!("plan#{item}");
        puppet
            .ok("update_item", update(&item, "done", "Done."))
            .await;
    }
    puppet
        .ok(
            "submit_result",
            json!({ "done": [format!("Wrote {title}.")], "left": [], "risks": ["Read it again."] }),
        )
        .await;
    puppet.end_turn();
    wait_for(&format!("{title} is done"), || async {
        (member(s, title).await["status"] == "succeeded").then_some(())
    })
    .await;
}

/// What waits for the human about the agent of a part, or about the supervisor.
async fn down(s: &Setup, title: Option<&str>) -> Value {
    wait_for("an agent is down", || async {
        let view = team(s).await;
        let agents = view["agents"].as_array()?;
        let found = agents.iter().find(|a| match title {
            Some(title) => a["label"] == title,
            None => a["leads"] == true,
        })?;
        (!found["down"]["request"].is_null()).then(|| found.clone())
    })
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_human_starts_the_team_with_the_models_they_chose() {
    let env = Env::new();
    let s = planned(&env).await;
    // The role of the developers works here, the one of the supervisor has no account.
    let sonnet = json!({ "harness": "fake", "model": "sonnet" });
    let opus = json!({ "harness": "claude", "model": "opus" });
    for (role, model) in [("developer", &sonnet), ("chief", &opus)] {
        let path = format!("/roles/{role}");
        let (status, view) = (s.service)
            .call(Method::PUT, &path, Some(model.clone()))
            .await;
        assert_eq!(status, StatusCode::OK, "{view}");
    }
    let proposal = offer(&s).await;
    let inbox = s.service.get("/inbox").await;
    let waits = &inbox["items"][0];
    assert_eq!(waits["kind"], "review", "{inbox}");
    assert_eq!(proposal["request"], waits["request"], "{inbox}");
    assert_eq!(proposal["parts"][0]["agent"]["model"], "sonnet");
    assert_eq!(proposal["supervisor"]["harness"], "fake", "{proposal}");
    let said = json!([{ "role": "chief", "wanted": opus, "reason": "no_account" }]);
    assert_eq!(proposal["fallbacks"], said);
    let titles: Vec<&Value> = (proposal["parts"].as_array().unwrap().iter())
        .map(|p| &p["title"])
        .collect();
    assert_eq!(titles, ["Screen", "Service", "Words"], "{proposal}");
    assert_eq!(
        proposal["parts"][1]["items"].as_array().unwrap().len(),
        2,
        "what waits for it goes with it"
    );
    assert_eq!(proposal["supervisor"]["profile"], "lead");
    assert_eq!(proposal["cost"], Value::Null);
    assert_eq!(offered(&s).await, 3);
    assert_eq!(team(&s).await, Value::Null, "nothing started");
    assert_eq!(s.puppets.count("lead"), 1);

    let wrong = json!({ "start": true, "parts": [{ "id": "9", "model": "x" }] });
    assert_eq!(refused(&s, "team-proposal", wrong).await, "unknown_part");
    let old = json!({ "start": true, "version": 7 });
    assert_eq!(refused(&s, "team-proposal", old).await, "team_plan_changed");

    let id = proposal["parts"][2]["id"].clone();
    let picked = json!({
        "start": true,
        "version": proposal["version"],
        "parts": [{ "id": id, "model": "haiku" }],
    });
    let (status, run) = answer(&s, picked).await;
    assert_eq!(status, StatusCode::CREATED, "{run}");
    let crew = crew(&s, run["execution"].as_str().unwrap()).await;
    s.service.wait_for_status(&s.run, "succeeded").await;
    assert_eq!(offer(&s).await, Value::Null);
    assert_eq!(offered(&s).await, Value::Null);
    assert_eq!(
        refused(&s, "team-proposal", json!({ "start": true })).await,
        "no_team_proposal"
    );
    let words = member(&s, "Words").await;
    assert_eq!(words["agent"]["model"], "haiku", "{words}");
    let screen = member(&s, "Screen").await;
    assert_eq!(screen["agent"]["model"], "sonnet", "{screen}");
    let view = team(&s).await;
    assert_eq!(view["execution"], crew.run.as_str());
    assert_eq!(view["planned"], true);
    assert_eq!(view["agents"].as_array().unwrap().len(), 4);

    // The supervisor reads what was handed back, with what HoneyPot saw.
    does(&env, &s, &crew, "Words", "words.txt", "x\n").await;
    let hand_back = member(&s, "Words").await["hand_back"].clone();
    assert_eq!(hand_back["done"][0], "Wrote Words.", "{hand_back}");
    assert_eq!(hand_back["risks"][0], "Read it again.");
    s.service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_review_asked_with_the_plan_reads_the_work() {
    let env = Env::new();
    let body = json!({ "orchestration": "agent:lead", "agent_review": true });
    let s = planned_by(&env, body).await;
    let (status, run) = answer(&s, json!({ "start": false })).await;
    assert_eq!(status, StatusCode::CREATED, "{run}");
    let run = run["execution"].as_str().unwrap();
    let alone = s.puppets.wait("lead", 1).await;
    assert_eq!(s.puppets.count("reviewer"), 0, "nothing to read yet");
    std::fs::write(env.worktree_of(run).join("hello.txt"), "hello\n").unwrap();
    alone.end_turn();
    s.puppets.wait("reviewer", 0).await;
    let task = s.service.get(&format!("/tasks/{}", s.task)).await;
    assert_eq!(task["agent_review"]["reviewed"], run, "{task}");
    s.service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_team_that_was_refused_is_never_offered_again() {
    let env = Env::new();
    let mut s = planned(&env).await;
    let (status, run) = answer(&s, json!({ "start": false })).await;
    assert_eq!(status, StatusCode::CREATED, "{run}");
    let alone = s.puppets.wait("lead", 1).await;
    assert!(alone.prompts()[0].contains("Carry out the plan `plan`"));
    assert_eq!(offer(&s).await, Value::Null);
    assert_eq!(team(&s).await, Value::Null, "one agent is no team");
    alone.end_turn();
    let run = run["execution"].as_str().unwrap().to_owned();
    s.service.wait_for_status(&run, "waiting_review").await;
    assert_eq!(offer(&s).await, Value::Null, "answered for this plan");
    assert_eq!(s.puppets.count("lead"), 2, "a single agent");

    s.service.crash();
    s.service = again(&env, &s.puppets);
    assert_eq!(offer(&s).await, Value::Null, "remembered");
    s.service.shutdown();
}

/// The team is told from the journal without what the tools said: it must be the one the whole
/// journal tells.
fn the_outline_tells_the_same_team(env: &Env, run: &str) {
    let run = ExecutionId::from(run);
    let path = env.folder_of(run.as_str()).run_events(&run);
    let whole = honeypot_store::read_from::<ExecutionEvent>(path.clone(), 1).unwrap();
    let mut journal = honeypot_store::TranscriptJournal::default();
    journal.refresh(&path).unwrap();
    let mut state = ExecutionState::default();
    whole.iter().for_each(|event| state.apply(event));
    let now = whole.last().unwrap().ts;
    let team = |events: &[_]| {
        TeamView::of(&run, events, &state, &Default::default(), &|_| None, now).unwrap()
    };
    let (long, short) = (team(&whole), team(journal.metadata()));
    assert_eq!(long.agents.len(), 4);
    assert!(long.agents.iter().all(|agent| !agent.spans.is_empty()));
    assert_eq!(long, short);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn one_agent_of_three_fails_and_the_others_go_on() {
    let env = Env::new();
    let s = planned(&env).await;
    let crew = started(&s).await;
    crew.supervisor.end_turn();
    let early = json!({ "action": "without_it" });
    let id = member(&s, "Service").await["id"].clone();
    let route = format!("team/{}", id.as_str().unwrap());
    assert_eq!(
        refused(&s, &route, early.clone()).await,
        "agent_not_down",
        "it works"
    );
    crew.service.fails("The test database does not answer");
    let seen = down(&s, Some("Service")).await;
    let what = &seen["down"];
    assert!(what["reason"].as_str().unwrap().contains("test database"));
    assert_eq!(
        what["choices"],
        json!(["restart", "let_supervisor", "without_it"])
    );
    assert_eq!(what["remaining"], 2, "{what}");
    does(&env, &s, &crew, "Screen", "screen.txt", "x\n").await;

    let (status, _) = s
        .service
        .call(Method::POST, &path(&s, &route), Some(early.clone()))
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let items = wait_for("the items left", || async {
        let plan = s.service.get(&format!("{}/plan", s.documents)).await;
        let items = plan["items"].as_array()?.clone();
        (items[2]["status"] == "dropped").then_some(items)
    })
    .await;
    assert_eq!(items[1]["status"], "dropped");
    assert_ne!(items[3]["status"], "dropped", "the words go on");
    assert_eq!(refused(&s, &route, early).await, "agent_not_down");
    does(&env, &s, &crew, "Words", "words.txt", "x\n").await;
    the_outline_tells_the_same_team(&env, &crew.run);
    s.service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_supervisor_that_stopped_is_started_again() {
    let env = Env::new();
    let s = planned(&env).await;
    let crew = started(&s).await;
    let early = refused(&s, "team/supervisor/restart", json!({})).await;
    assert_eq!(early, "agent_not_down");
    let before = s.puppets.count("lead");
    crew.supervisor.fails("The tool stopped");
    let seen = down(&s, None).await;
    assert_eq!(seen["down"]["choices"], json!(["restart", "without_it"]));
    // Its agents go on.
    does(&env, &s, &crew, "Screen", "screen.txt", "x\n").await;
    let (status, _) = s
        .service
        .call(
            Method::POST,
            &path(&s, "team/supervisor/restart"),
            Some(json!({})),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let next = s.puppets.wait("lead", before).await;
    let told = next.prompts().join("\n");
    assert!(told.contains("Your agents:"), "{told}");
    s.service.shutdown();
}

/// Both wrote `screen.txt`; `alone`: the human goes on without the supervisor first.
async fn two_versions(env: &Env, s: &Setup, crew: &Crew) -> Value {
    does(env, s, crew, "Screen", "screen.txt", "one\n").await;
    does(env, s, crew, "Service", "screen.txt", "two\n").await;
    does(env, s, crew, "Words", "words.txt", "x\n").await;
    let shared = team(s).await["shared"].clone();
    assert_eq!(shared[0]["path"], "screen.txt", "{shared}");
    // Read only, while nobody has to choose.
    let query = path(s, "team/versions?path=screen.txt");
    let view = s.service.get(&query).await;
    assert_eq!(view["can_choose"], false, "{view}");
    assert_eq!(view["left"]["text"], "one\n", "{view}");
    assert_eq!(view["left"]["added"], json!([{ "from": 1, "to": 1 }]));
    view
}

async fn to_settle(s: &Setup) -> Value {
    wait_for("two versions to settle", || async {
        let view = team(s).await;
        let found = view["versions"].as_array()?.first()?.clone();
        (found["open"] == true).then_some(found)
    })
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_human_keeps_one_of_two_versions() {
    let env = Env::new();
    let s = planned(&env).await;
    let crew = started(&s).await;
    crew.supervisor.end_turn();
    two_versions(&env, &s, &crew).await;
    let name = |title: &'static str| async {
        let member = member(&s, title).await;
        json!({ "name": member["worktree"] })
    };
    crew.supervisor
        .ok("integrate_worktree", name("Screen").await)
        .await;
    let (_, advice) = crew
        .supervisor
        .tool("integrate_worktree", name("Service").await)
        .await;
    assert!(advice.contains("screen.txt"), "{advice}");
    let (again, second) = (crew.supervisor.clone(), name("Service").await);
    let merge = tokio::spawn(async move { again.tool("integrate_worktree", second).await });
    let found = to_settle(&s).await;
    let request = found["request"].as_str().unwrap();
    // The answer to a document that asks the very same words chooses nothing here.
    let inbox = s.service.get("/inbox").await;
    let mut waiting = inbox["items"].as_array().unwrap().iter();
    let words = waiting.find(|i| i["request"] == request).unwrap()["prompt"].clone();
    let mut notes =
        json!({ "name": "notes", "kind": "other", "title": "Notes", "summary": "One." });
    notes["content"] = json!("# Notes");
    notes["questions"] = json!([{ "id": "q1", "text": words }]);
    crew.supervisor.ok("publish_document", notes).await;
    let given = path(&s, "documents/notes/questions/q1/answer");
    let answered = s.service.post(&given, json!({ "text": "Later" })).await;
    let state = answered["questions"][0]["answer"]["state"].clone();
    assert_eq!(state, "waiting", "{answered}");
    let view = s
        .service
        .get(&path(&s, &format!("team/versions?request={request}")))
        .await;
    assert_eq!(view["left"]["text"], "one\n", "{view}");
    assert_eq!(view["right"]["text"], "two\n");
    assert_eq!(view["right"]["said"], "Wrote Service.");
    assert_eq!(view["right"]["added"], json!([{ "from": 1, "to": 1 }]));
    assert_eq!(
        (&view["can_choose"], &view["can_say"], &view["can_unite"]),
        (&json!(true), &json!(true), &json!(false))
    );
    let unite = json!({ "request": request, "action": "unite" });
    assert_eq!(
        refused(&s, "team/versions", unite).await,
        "supervisor_unites"
    );
    let empty = json!({ "request": request, "action": "say", "text": " " });
    assert_eq!(refused(&s, "team/versions", empty).await, "empty_message");
    let right = json!({ "request": request, "action": "right" });
    assert_eq!(
        post(&s, "team/versions", right.clone()).await,
        Value::Null,
        "nothing to open"
    );
    let (error, said) = merge.await.unwrap();
    assert!(!error, "{said}");
    refused(&s, "team/versions", right).await;
    let text = std::fs::read_to_string(env.worktree_of(&crew.run).join("screen.txt")).unwrap();
    assert_eq!(text.trim(), "two");
    s.service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_human_unites_the_file_when_nobody_leads() {
    let env = Env::new();
    let s = planned(&env).await;
    let crew = started(&s).await;
    crew.supervisor.fails("The tool stopped");
    down(&s, None).await;
    let (status, _) = s
        .service
        .call(
            Method::POST,
            &path(&s, "team/supervisor"),
            Some(json!({ "action": "without_it" })),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let before = s.puppets.count("lead");
    does(&env, &s, &crew, "Screen", "screen.txt", "one\n").await;
    does(&env, &s, &crew, "Words", "words.txt", "x\n").await;
    does(&env, &s, &crew, "Service", "screen.txt", "two\n").await;
    let request = to_settle(&s).await["request"].clone();
    let say = json!({ "request": request, "action": "say", "text": "Both" });
    assert_eq!(refused(&s, "team/versions", say).await, "nobody_to_tell");
    let united = json!({ "request": request, "action": "united" });
    assert_eq!(
        refused(&s, "team/versions", united.clone()).await,
        "nothing_to_unite"
    );
    let marked = json!({ "request": request, "action": "unite" });
    let opened = post(&s, "team/versions", marked.clone()).await;
    let file = PathBuf::from(opened["file"].as_str().unwrap());
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.contains("one") && text.contains("two"), "{text}");
    assert_eq!(
        refused(&s, "team/versions", united.clone()).await,
        "versions_not_united"
    );
    std::fs::write(&file, "one\ntwo\n").unwrap();
    // Opened again, it keeps what they did.
    post(&s, "team/versions", marked).await;
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "one\ntwo\n");
    post(&s, "team/versions", united).await;
    s.service.wait_for_status(&crew.run, "waiting_review").await;
    let main = env.worktree_of(&crew.run);
    let read = |name: &str| std::fs::read_to_string(main.join(name)).unwrap();
    assert_eq!(read("screen.txt").replace("\r\n", "\n"), "one\ntwo\n");
    assert_eq!(read("words.txt").trim(), "x");
    assert_eq!(s.puppets.count("lead"), before, "no agent resumes");
    assert_eq!(team(&s).await["over"], true);
    s.service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_choice_still_waits_after_a_restart_of_the_service() {
    let env = Env::new();
    let mut s = planned(&env).await;
    let crew = started(&s).await;
    crew.supervisor.end_turn();
    does(&env, &s, &crew, "Screen", "screen.txt", "x\n").await;
    crew.service.fails("The test database does not answer");
    let before = down(&s, Some("Service")).await;
    s.service.crash();

    s.service = again(&env, &s.puppets);
    let stopped = member(&s, "Service").await;
    assert_eq!(stopped["down"]["choices"], json!([]), "{stopped}");
    let resume = format!("/executions/{}/resume", crew.run);
    s.service.post(&resume, json!({})).await;
    let after = down(&s, Some("Service")).await;
    assert_eq!(after["down"]["at"], before["down"]["at"]);
    let view = team(&s).await;
    assert_eq!(view["agents"].as_array().unwrap().len(), 4, "{view}");
    let screen = member(&s, "Screen").await;
    assert_eq!(screen["hand_back"]["done"][0], "Wrote Screen.");
    let route = format!("team/{}", after["id"].as_str().unwrap());
    let (status, _) = s
        .service
        .call(
            Method::POST,
            &path(&s, &route),
            Some(json!({ "action": "restart" })),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    wait_for("it works again", || async {
        let status = member(&s, "Service").await["status"].clone();
        (status != "failed").then_some(())
    })
    .await;
    s.service.shutdown();
}
