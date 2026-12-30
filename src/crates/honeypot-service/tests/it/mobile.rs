//! The phones: their doors, what they do on the real service, and who answered.

use std::net::Ipv4Addr;

use crate::common::phones::{NAME, Outside, Phone};
use crate::common::*;
use honeypot_core::GlobalEvent;
use honeypot_service::{Service, ServiceConfig};
use honeypot_store::MachineSettings;
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};

struct Lab {
    env: Env,
    outside: Outside,
    service: Running,
}

fn config(env: &Env, outside: &Outside) -> ServiceConfig {
    let mut config = env.config();
    config.mobile = outside.setup();
    config
}

impl Lab {
    fn new() -> Self {
        Self::with(None, Outside::default())
    }

    fn with(flow: Option<&str>, outside: Outside) -> Self {
        let env = Env::new();
        if let Some(flow) = flow {
            std::fs::write(env.root.join("orchestrations/fake-flow.yaml"), flow).unwrap();
        }
        let service = Running::start(config(&env, &outside));
        Self {
            env,
            outside,
            service,
        }
    }

    async fn set(&self, change: Value) -> Value {
        let (status, view) = self
            .service
            .call(Method::PUT, "/mobile", Some(change))
            .await;
        assert_eq!(status, StatusCode::OK, "{view}");
        view
    }

    /// Turns the local network on and pairs a phone there.
    async fn phone(&self, name: &str) -> Phone {
        let status = self.set(json!({ "lan": true })).await;
        let mut phone = Phone::at(status["lan"]["url"].as_str().unwrap());
        let pairing = self
            .service
            .post("/mobile/pairing", json!({ "channel": "lan" }))
            .await;
        let (status, session) = phone.pair(pairing["code"].as_str().unwrap(), name).await;
        assert_eq!(status, StatusCode::OK, "{session}");
        phone
    }

    async fn delete(&self, path: &str) -> (StatusCode, Value) {
        self.service.call(Method::DELETE, path, None).await
    }

    fn journal(&self) -> Vec<GlobalEvent> {
        let path = self.env.layout.global_events();
        let events = honeypot_store::read_from::<GlobalEvent>(&path, 1).unwrap();
        events.into_iter().map(|event| event.event).collect()
    }
}

fn code(answer: &(StatusCode, Value)) -> (u16, &str) {
    let code = answer.1["error"]["code"].as_str().unwrap_or_default();
    (answer.0.as_u16(), code)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_phone_does_the_whole_journey() {
    let lab = Lab::new();
    let off = lab.service.get("/mobile").await;
    assert_eq!(off["lan"]["on"], false, "{off}");
    assert_eq!(off["tailscale"]["on"], false);
    assert_eq!(off["devices"], json!([]));

    let phone = lab.phone("Pixel de Léa").await;
    assert_eq!(
        phone.see("/api/session").await["device_name"],
        "Pixel de Léa"
    );
    let status = lab.service.get("/mobile").await;
    assert_eq!(status["devices"][0]["name"], "Pixel de Léa");
    assert_eq!(status["pairing"], Value::Null, "one use");

    // A task made on the PC waits for its review.
    let task = lab.service.new_task("Greet").await;
    let execution = lab.service.run(&task).await;
    let request = lab.service.wait_for_inbox().await;
    let request = request["request"].as_str().unwrap().to_owned();
    let board = phone.see("/api/board").await;
    assert_eq!(board["requests"][0]["id"], request.as_str(), "{board}");
    let view = phone.see(&format!("/api/requests/{request}")).await;
    assert_eq!(view["choices"].as_array().unwrap().len(), 2, "{view}");

    let words = json!({ "key": "k1", "text": "In French please.", "images": [] });
    let path = format!("/api/tasks/{task}/messages");
    let thread = phone.see(&format!("/api/tasks/{task}/thread")).await;
    assert_eq!(thread["can_write"], true, "{thread}");
    let sent = phone.post(&path, words.clone()).await;
    assert_eq!(sent.0, StatusCode::NO_CONTENT, "{}", sent.1);
    let sent = phone.post(&path, words).await;
    assert_eq!(sent.0, StatusCode::NO_CONTENT, "{}", sent.1);
    let thread = phone.see(&format!("/api/tasks/{task}/thread")).await;
    // Its bubble holds the text a second time as long as the agent has not read it.
    let blocks = thread["blocks"].as_array().unwrap().iter();
    let said = blocks.filter(|block| block["text"] == "In French please.");
    assert_eq!(said.count(), 1, "{thread:#}");

    // The message put an agent to work: until it is done, no answer about the code is taken.
    let review = wait_for("a review that can be approved", || async {
        let view = phone.see(&format!("/api/requests/{request}")).await;
        view["review"]["seen"].is_string().then_some(view)
    })
    .await;
    // The gate has no way back: refusing ends the run, and needs a yes.
    let answer = format!("/api/requests/{request}/answer");
    let refused = phone
        .post(&answer, json!({ "kind": "request_changes", "text": "No." }))
        .await;
    assert_eq!(code(&refused), (409, "confirmation_required"));
    let folder = lab.env.layout.root().display().to_string();
    assert!(
        !review.to_string().contains(&folder.replace('\\', "\\\\")),
        "{review}"
    );
    assert!(!review.to_string().contains("runs"), "{review}");
    let done = phone
        .post(
            &answer,
            json!({
                "kind": "approve",
                "seen": review["review"]["seen"],
                "text": "Use this screenshot.",
                "images": [{ "name": "shot.png", "media_type": "image/png", "data": "iVBORw0KGgo=" }]
            }),
        )
        .await;
    assert_eq!(done.0, StatusCode::NO_CONTENT, "{}", done.1);
    lab.service.wait_for_status(&execution, "succeeded").await;
    let path = lab
        .env
        .folder_of(&execution)
        .run_events(&execution.as_str().into());
    let journal = honeypot_store::read_from::<honeypot_core::ExecutionEvent>(path, 1).unwrap();
    assert!(journal.iter().any(|entry| matches!(
        &entry.event,
        honeypot_core::ExecutionEvent::HumanMessage { text, attachments, .. }
            if text == "Use this screenshot." && attachments.len() == 1
    )));

    // The second answer learns who was first, on the phone and on the PC.
    let late = phone.post(&answer, json!({ "kind": "approve" })).await;
    assert_eq!(code(&late), (409, "already_answered"));
    let sentence = late.1["error"]["answered"]["sentence"].as_str().unwrap();
    assert!(sentence.contains("Pixel de Léa"), "{sentence}");
    let late = lab
        .service
        .call(
            Method::POST,
            &format!("/inbox/{request}/answer"),
            Some(json!({ "kind": "approve" })),
        )
        .await;
    assert_eq!(code(&late), (409, "already_answered"));
    let answered = &late.1["error"]["answered"];
    assert_eq!(answered["outcome"], "approved", "{late:?}");
    assert_eq!(answered["by"], "phone");
    assert_eq!(answered["device"]["name"], "Pixel de Léa");
    let same = lab
        .service
        .get(&format!("/requests/{request}/answer"))
        .await;
    assert_eq!(&same, answered);

    // A task made and started on the phone.
    let choices = phone.see("/api/new-task").await;
    let runners = choices["projects"][0]["runners"].as_array().unwrap();
    let shown = runners.iter().find(|r| r["id"] == ORCHESTRATION);
    let revision = &shown.expect("the recipe")["revision"];
    let mut body = json!({
        "key": "k2", "text": "Say goodbye\nOn exit.", "project": PROJECT, "start": ORCHESTRATION,
    });
    let unseen = phone.post("/api/tasks", body.clone()).await;
    assert_eq!(code(&unseen), (409, "recipe_changed"));
    body["revision"] = revision.clone();
    let made = phone.post("/api/tasks", body.clone()).await;
    assert_eq!(made.0, StatusCode::OK, "{}", made.1);
    assert_eq!(made.1["warning"], Value::Null, "{}", made.1);
    assert_eq!(phone.post("/api/tasks", body).await.1, made.1);
    let next = lab.service.wait_for_inbox().await;
    assert_eq!(next["task"], made.1["id"], "{next}");
    let made = made.1["id"].as_str().unwrap();
    let view = phone.see(&format!("/api/tasks/{made}")).await;
    assert_eq!(view["title"], "Say goodbye");

    // Kept for later, then started.
    let body = json!({ "key": "k3", "text": "Later", "project": PROJECT });
    let later = phone.post("/api/tasks", body).await.1["id"].clone();
    let start = format!("/api/tasks/{}/start", later.as_str().unwrap());
    let started = phone
        .post(
            &start,
            json!({
                "key": "k4", "runner": ORCHESTRATION, "revision": revision, "project": PROJECT,
            }),
        )
        .await;
    assert_eq!(started.0, StatusCode::NO_CONTENT, "{}", started.1);

    // Not a way to the local API.
    for path in ["/api/v1/projects", "/api/v1/settings", "/api/v1/mobile"] {
        let (status, body) = phone.get(path).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}: {body}");
    }
    for path in ["/api/board", "/api/session", "/api/new-task"] {
        let text = phone.see(path).await.to_string();
        assert!(!text.contains(&lab.service.token), "{path}");
    }
    lab.service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_revoked_phone_is_out_and_the_journal_says_it() {
    let lab = Lab::new();
    let phone = lab.phone("Pixel").await;
    let other = lab.phone("iPhone").await;
    let status = lab.service.get("/mobile").await;
    let id = status["devices"][1]["id"].as_str().unwrap().to_owned();
    let path = format!("/mobile/devices/{id}");
    assert_eq!(lab.delete(&path).await.0, StatusCode::NO_CONTENT);
    assert_eq!(code(&phone.get("/api/board").await), (401, "not_paired"));
    other.see("/api/board").await;
    assert_eq!(code(&lab.delete(&path).await), (404, "unknown_device"));

    // Everything off, the list still works, and the phones stay known after a restart.
    let off = lab.set(json!({ "lan": false })).await;
    assert_eq!(
        off["lan"],
        json!({ "on": false, "url": null, "problem": null, "detail": null })
    );
    let Lab {
        env,
        outside,
        service,
    } = lab;
    service.shutdown();
    let lab = Lab {
        service: Running::start(config(&env, &outside)),
        env,
        outside,
    };
    let status = lab.service.get("/mobile").await;
    let id = status["devices"][0]["id"].as_str().unwrap().to_owned();
    let path = format!("/mobile/devices/{id}");
    assert_eq!(lab.delete(&path).await.0, StatusCode::NO_CONTENT);
    assert_eq!(code(&lab.delete(&path).await), (404, "unknown_device"));

    let said: Vec<String> = (lab.journal().into_iter())
        .filter_map(|event| match event {
            GlobalEvent::DevicePaired { name, .. } => Some(format!("paired {name}")),
            GlobalEvent::DeviceRevoked { device } => Some(format!("revoked {device}")),
            _ => None,
        })
        .collect();
    assert_eq!(said.len(), 4, "{said:?}");
    assert_eq!(said[..2], ["paired Pixel", "paired iPhone"]);
    assert_eq!(said[3], format!("revoked {id}"));
    let file = std::fs::read_to_string(lab.env.layout.global_dir().join("phones.json")).unwrap();
    assert!(!file.contains(&id), "{file}");
    lab.service.shutdown();
}

/// Nothing listens at `url` any more. The system may lend the free port to another test for a while.
async fn closed_at(url: &str) {
    let host = url.trim_start_matches("http://");
    wait_for("the door is closed", || async {
        let answer = tokio::net::TcpStream::connect(host).await;
        answer.is_err().then_some(())
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_doors_follow_the_settings_and_the_network() {
    let lab = Lab::new();
    let closed = lab
        .service
        .call(
            Method::POST,
            "/mobile/pairing",
            Some(json!({ "channel": "lan" })),
        )
        .await;
    assert_eq!(code(&closed), (409, "mobile_channel_off"));
    let phone = lab.phone("Pixel").await;

    // The settings page never opens nor closes a door.
    let mut settings = lab.service.get("/settings").await["settings"].clone();
    settings["mobile"] = json!({ "lan": false, "tailscale": true });
    let (status, saved) = lab
        .service
        .call(Method::PUT, "/settings", Some(settings))
        .await;
    assert_eq!(status, StatusCode::OK, "{saved}");
    let stored = MachineSettings::load(&lab.env.layout).unwrap().mobile;
    assert!(stored.lan && !stored.tailscale);
    phone.see("/api/board").await;

    // The network goes, then comes back.
    let pairing = json!({ "channel": "lan" });
    lab.service.post("/mobile/pairing", pairing).await;
    *lab.outside.address.lock().unwrap() = None;
    wait_for("no network", || async {
        let status = lab.service.get("/mobile").await;
        (status["lan"]["problem"] == "no_network").then(|| {
            assert_eq!(status["lan"]["url"], Value::Null);
            assert_eq!(
                status["pairing"],
                Value::Null,
                "the code was for that address"
            );
        })
    })
    .await;
    closed_at(&phone.url).await;
    *lab.outside.address.lock().unwrap() = Some(Ipv4Addr::LOCALHOST);
    let url = wait_for("the network", || async {
        let status = lab.service.get("/mobile").await;
        status["lan"]["url"].as_str().map(str::to_owned)
    })
    .await;
    let back = Phone { url, ..phone };
    back.see("/api/board").await;

    // Off: nothing listens any more.
    lab.set(json!({ "lan": false })).await;
    closed_at(&back.url).await;
    lab.service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn tailscale_gets_one_entry_and_loses_only_that_one() {
    let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let tailscale_port = free.local_addr().unwrap().port();
    drop(free);
    let outside = Outside {
        tailscale_port,
        ..Outside::default()
    };
    let lab = Lab::with(None, outside);
    lab.outside.tailnet.lock().unwrap().served = json!({
        "TCP": { "443": { "HTTPS": true } },
        "Web": { format!("{NAME}:443"): { "Handlers": { "/": { "Path": "/srv" } } } },
    });
    let on = lab.set(json!({ "tailscale": true })).await;
    let url = format!("https://{NAME}:7443");
    assert_eq!(on["tailscale"]["url"], url.as_str(), "{on}");
    let added = lab.outside.changes();
    assert_eq!(added.len(), 1, "{added:?}");
    let target = added[0].rsplit(' ').next().unwrap().to_owned();
    assert!(target.starts_with("http://127.0.0.1:"), "{target}");

    // What `tailscale serve` leads to answers only to that name.
    assert_eq!(Phone::at(&target).get("/api/session").await.0, 403);

    // Tailscale signs out, then in again.
    let running = lab.outside.tailnet.lock().unwrap().status.clone();
    lab.outside.tailnet.lock().unwrap().status = json!({ "BackendState": "Stopped" });
    wait_for("the problem", || async {
        let status = lab.service.get("/mobile").await;
        (status["tailscale"]["problem"] == "tailscale_stopped").then_some(())
    })
    .await;
    lab.outside.tailnet.lock().unwrap().status = running;
    wait_for("the way in", || async {
        let status = lab.service.get("/mobile").await;
        status["tailscale"]["url"].is_string().then_some(())
    })
    .await;

    let off = lab.set(json!({ "tailscale": false })).await;
    assert_eq!(off["tailscale"]["on"], false);
    assert_eq!(off["tailscale"]["problem"], Value::Null, "{off}");
    let served = lab.outside.tailnet.lock().unwrap().served.clone();
    assert_eq!(served["TCP"], json!({ "443": { "HTTPS": true } }));
    assert_eq!(served["Web"].as_object().unwrap().len(), 1);
    lab.service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_address_of_another_program_is_left_alone() {
    let lab = Lab::new();
    let theirs = json!({
        "TCP": { "7443": { "HTTPS": true } },
        "Web": { format!("{NAME}:7443"): { "Handlers": { "/": { "Proxy": "http://127.0.0.1:3000" } } } },
    });
    lab.outside.tailnet.lock().unwrap().served = theirs.clone();
    let on = lab.set(json!({ "tailscale": true })).await;
    assert_eq!(on["tailscale"]["problem"], "tailscale_failed", "{on}");
    assert_eq!(on["tailscale"]["url"], Value::Null);
    lab.set(json!({ "tailscale": false })).await;
    assert_eq!(lab.outside.tailnet.lock().unwrap().served, theirs);
    assert!(lab.outside.changes().is_empty());

    lab.outside.tailnet.lock().unwrap().installed = false;
    let on = lab.set(json!({ "tailscale": true })).await;
    assert_eq!(on["tailscale"]["problem"], "tailscale_missing", "{on}");
    lab.service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_reply_that_opens_a_gate_before_a_command_needs_a_yes() {
    let flow = SHIPS.replace("kind: review", "kind: question");
    let lab = Lab::with(Some(&flow), Outside::default());
    let phone = lab.phone("Pixel").await;
    let task = lab.service.new_task("Greet").await;
    let execution = lab.service.run(&task).await;
    let request = lab.service.wait_for_inbox().await["request"].clone();
    let answer = format!("/api/requests/{}/answer", request.as_str().unwrap());
    let mut reply = json!({ "kind": "reply", "text": "Go." });
    let refused = phone.post(&answer, reply.clone()).await;
    assert_eq!(code(&refused), (409, "confirmation_required"));
    reply["confirmed"] = json!(true);
    // The answer says which code it is about.
    let blind = phone.post(&answer, reply.clone()).await;
    assert_eq!(code(&blind), (409, "code_changed"));
    let shown = answer.trim_end_matches("/answer");
    reply["seen"] = phone.see(shown).await["question"]["seen"].clone();
    let sent = phone.post(&answer, reply).await;
    assert_eq!(sent.0, StatusCode::NO_CONTENT, "{}", sent.1);
    lab.service.wait_for_status(&execution, "succeeded").await;
    lab.service.shutdown();
}

const SHIPS: &str = "
name: fake-flow
steps:
  - { id: spec, type: agent, agent: fake-analyst, input: task.md, output: plan.md }
  - id: plan-review
    type: human_gate
    kind: review
    show: plan.md
    on_reject: { goto: spec }
  - { id: greet, type: action, action: run_command, command: git --version }
";

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_gate_before_a_command_needs_a_yes_and_the_words_reach_the_agents() {
    let lab = Lab::with(Some(SHIPS), Outside::default());
    let phone = lab.phone("Pixel").await;
    let task = lab.service.new_task("Greet").await;
    let execution = lab.service.run(&task).await;
    let first = lab.service.wait_for_inbox().await["request"].clone();
    let first = first.as_str().unwrap();
    let effects = format!("/executions/{execution}/requests/{first}/effects");
    let effects = lab.service.get(&effects).await;
    assert_eq!(effects["next"], json!(["run_command"]), "{effects}");
    assert_eq!(effects["reject_ends"], false);
    assert_eq!(effects["rejected"], json!([]));

    let answer = format!("/api/requests/{first}/answer");
    let refused = phone.post(&answer, json!({ "kind": "approve" })).await;
    assert_eq!(code(&refused), (409, "confirmation_required"));
    let view = phone.see(&format!("/api/requests/{first}")).await;
    let changes = json!({
        "kind": "request_changes", "text": "Shorter, please.", "seen": view["review"]["seen"],
    });
    let sent = phone.post(&answer, changes).await;
    assert_eq!(sent.0, StatusCode::NO_CONTENT, "{}", sent.1);
    let second = wait_for("the next review", || async {
        let item = lab.service.wait_for_inbox().await;
        let id = item["request"].as_str().unwrap().to_owned();
        (id != first).then_some(id)
    })
    .await;
    let events = lab
        .service
        .get(&format!("/executions/{execution}/events"))
        .await
        .to_string();
    assert!(
        events.contains(r#""feedback":"Shorter, please.""#),
        "{events}"
    );
    assert!(events.contains(r#""name":"Pixel""#), "{events}");

    let view = phone.see(&format!("/api/requests/{second}")).await;
    let body = json!({
        "kind": "approve", "confirmed": true, "seen": view["review"]["seen"],
    });
    let sent = phone
        .post(&format!("/api/requests/{second}/answer"), body)
        .await;
    assert_eq!(sent.0, StatusCode::NO_CONTENT, "{}", sent.1);
    lab.service.wait_for_status(&execution, "succeeded").await;

    let gone = format!("/executions/{execution}/requests/{second}/effects");
    let gone = lab.service.call(Method::GET, &gone, None).await;
    assert_eq!(code(&gone), (404, "unknown_request"));
    let nobody = lab
        .service
        .call(Method::GET, "/requests/nothing/answer", None)
        .await;
    assert_eq!(code(&nobody), (404, "unknown_request"));
    lab.service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_entry_that_could_not_be_removed_is_removed_later() {
    let lab = Lab::new();
    lab.set(json!({ "tailscale": true })).await;
    lab.outside.tailnet.lock().unwrap().refuses = true;
    let off = lab.set(json!({ "tailscale": false })).await;
    assert_eq!(off["tailscale"]["on"], false, "{off}");
    assert_eq!(off["tailscale"]["url"], Value::Null);
    assert_eq!(off["tailscale"]["problem"], "tailscale_failed");

    // The service still knows after a restart that the entry is its own.
    let Lab {
        env,
        outside,
        service,
    } = lab;
    service.shutdown();
    let lab = Lab {
        service: Running::start(config(&env, &outside)),
        env,
        outside,
    };
    wait_for("the problem", || async {
        let status = lab.service.get("/mobile").await;
        (status["tailscale"]["problem"] == "tailscale_failed").then_some(())
    })
    .await;
    lab.outside.tailnet.lock().unwrap().refuses = false;
    let off = lab.set(json!({ "tailscale": false })).await;
    assert_eq!(off["tailscale"]["problem"], Value::Null, "{off}");
    let served = lab.outside.tailnet.lock().unwrap().served.clone();
    assert_eq!(served, json!({ "TCP": {}, "Web": {} }));
    lab.service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_tailscale_that_never_answers_holds_nothing_up() {
    let lab = Lab::new();
    let phone = lab.phone("Pixel").await;
    lab.set(json!({ "tailscale": true })).await;
    lab.outside.tailnet.lock().unwrap().hangs = true;
    wait_for("a command that hangs", || async {
        (lab.outside.tailnet.lock().unwrap().hanging > 0).then_some(())
    })
    .await;
    let quickly = async {
        let pairing = json!({ "channel": "lan" });
        lab.service.post("/mobile/pairing", pairing).await;
        let closed = lab.delete("/mobile/pairing").await;
        assert_eq!(closed.0, StatusCode::NO_CONTENT);
        let status = lab.service.get("/mobile").await;
        assert_eq!(status["pairing"], Value::Null, "{status}");
        let id = status["devices"][0]["id"].as_str().unwrap();
        let revoked = lab.delete(&format!("/mobile/devices/{id}")).await;
        assert_eq!(revoked.0, StatusCode::NO_CONTENT);
        assert_eq!(code(&phone.get("/api/board").await), (401, "not_paired"));

        // The command that hangs is given up as soon as the settings change.
        lab.outside.tailnet.lock().unwrap().hangs = false;
        let off = lab.set(json!({ "tailscale": false })).await;
        assert_eq!(off["tailscale"]["problem"], Value::Null, "{off}");
        assert_eq!(lab.outside.changes().len(), 2);
    };
    let limit = std::time::Duration::from_secs(10);
    (tokio::time::timeout(limit, quickly).await).expect("nothing waits for Tailscale");
    lab.service.shutdown();
}

/// The journal of the service made `global/` with the rights of the umask, and someone of the same
/// group put a phone and a token there before the first pairing.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn what_others_put_in_the_data_folder_opens_nothing() {
    use std::os::unix::fs::PermissionsExt;

    let lab = Lab::new();
    let phone = lab.phone("Theirs").await;
    phone.see("/api/board").await;
    let Lab {
        env,
        outside,
        service,
    } = lab;
    service.shutdown();
    let known = std::fs::read_to_string(env.layout.api_token_file()).unwrap();
    let global = env.layout.global_dir();
    std::fs::set_permissions(&global, std::fs::Permissions::from_mode(0o775)).unwrap();

    let lab = Lab {
        service: Running::start(config(&env, &outside)),
        env,
        outside,
    };
    let status = lab.service.get("/mobile").await;
    assert_eq!(status["devices"], json!([]), "{status}");
    let token = std::fs::read_to_string(lab.env.layout.api_token_file()).unwrap();
    assert_ne!(token, known);
    let mode = std::fs::metadata(&global).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o700);
    lab.service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_second_start_on_a_taken_port_leaves_the_token_of_the_first() {
    let env = Env::new();
    let service = env.start();
    let second = || async {
        let mut config = env.config();
        config.addr = service.addr;
        let refused = Service::start(config).await.err().expect("a taken port");
        assert!(refused.to_string().contains("listening"), "{refused:#}");
    };
    let path = env.layout.api_token_file();
    // As an older version left it under the umask 002.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let open = std::fs::Permissions::from_mode(0o775);
        std::fs::set_permissions(env.layout.global_dir(), open).unwrap();
    }
    second().await;
    assert_eq!(std::fs::read_to_string(&path).unwrap(), service.token);
    service.get("/projects").await;
    // Nor does it write one.
    std::fs::remove_file(&path).unwrap();
    second().await;
    assert!(!path.exists());
    service.shutdown();
}

/// The gateway reconnects to the local API and shows its token: whoever takes the port of a
/// service that stops must not be told it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_port_of_the_api_is_free_only_once_the_phones_are_gone() {
    use std::io::Write;

    let lab = Lab::new();
    let phone = lab.phone("Pixel").await;
    phone.see("/api/board").await;
    // A request that never ends holds the door as long as it can.
    let host = phone.url.trim_start_matches("http://");
    let mut unfinished = std::net::TcpStream::connect(host).unwrap();
    let (cookie, key) = (&phone.cookie, &phone.key);
    let head = format!(
        "POST /api/chats HTTP/1.1\r\nhost: {host}\r\norigin: http://{host}\r\ncookie: {cookie}\r\n\
         x-hp-key: {key}\r\ncontent-type: application/json\r\ncontent-length: 100\r\n\r\n{{"
    );
    unfinished.write_all(head.as_bytes()).unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;

    let api = lab.service.addr;
    let Lab { service, .. } = lab;
    let stopped = std::thread::spawn(move || service.shutdown());
    let other = wait_for("the port", || async {
        tokio::net::TcpListener::bind(api).await.ok()
    })
    .await;
    let limit = std::time::Duration::from_secs(3);
    let told = tokio::time::timeout(limit, other.accept()).await;
    assert!(told.is_err(), "something still speaks to the API");
    stopped.join().unwrap();
}

/// The worktree of the run was emptied: the phone reads its changes in the history. Without
/// them, it says so, and approves nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_phone_approves_a_run_whose_folder_is_gone() {
    let lab = Lab::with(Some(crate::lost_worktree::FLOW), Outside::default());
    let phone = lab.phone("Pixel").await;
    let mut asked = Vec::new();
    for _ in 0..2 {
        let task = lab.service.new_task("Greet").await;
        let execution = lab.service.run(&task).await;
        let request = wait_for("the review", || async {
            let inbox = lab.service.get("/inbox").await;
            let items = inbox["items"].as_array().cloned().unwrap_or_default();
            let ours = items.iter().find(|item| item["execution"] == *execution);
            ours.map(|item| item["request"].as_str().unwrap().to_owned())
        })
        .await;
        let dir = lab.env.worktree_of(&execution);
        std::fs::remove_dir_all(&dir).unwrap();
        std::fs::create_dir(&dir).unwrap();
        asked.push((execution, format!("/api/requests/{request}")));
    }

    let (execution, request) = &asked[0];
    let diff = phone.see(&format!("{request}/diff")).await;
    assert!(diff.to_string().contains("from-the-run"), "{diff}");
    let view = phone.see(request).await;
    assert_eq!(view["review"]["unreadable"], Value::Null, "{view}");
    let approve = json!({ "kind": "approve", "seen": view["review"]["seen"] });
    let done = phone.post(&format!("{request}/answer"), approve).await;
    assert_eq!(done.0, StatusCode::NO_CONTENT, "{}", done.1);
    lab.service.wait_for_status(execution, "succeeded").await;

    let (execution, request) = &asked[1];
    for name in crate::lost_worktree::refs(&lab.env, execution) {
        git(&lab.env.repo, &["update-ref", "-d", &name]);
    }
    let view = phone.see(request).await;
    assert!(view["review"]["unreadable"].is_string(), "{view}");
    let approve = json!({ "kind": "approve", "confirmed": true });
    let refused = phone.post(&format!("{request}/answer"), approve).await;
    assert_eq!(code(&refused), (409, "diff_unavailable"));
}
