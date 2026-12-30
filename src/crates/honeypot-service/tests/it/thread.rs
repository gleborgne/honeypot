//! The thread of a task (§8): what it keeps of the runs, and which agent gets a message the
//! human writes to the task.

use std::sync::Arc;

use crate::common::puppet::Puppets;
use crate::common::*;
use honeypot_core::HarnessKind;
use honeypot_engine::HarnessRegistry;
use honeypot_service::{HarnessSetup, ServiceConfig};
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

/// A 1x1 PNG.
const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";

fn config(env: &Env, puppets: &Puppets) -> ServiceConfig {
    let mut config = env.config();
    let mut registry = HarnessRegistry::new();
    registry.register(HarnessKind::Fake, Arc::new(puppets.clone()));
    config.harnesses = HarnessSetup::Custom(registry);
    config
}

struct Setup {
    service: Running,
    puppets: Puppets,
    task: String,
}

impl Setup {
    async fn new(env: &Env) -> Self {
        std::fs::write(env.root.join("agents/lead.yaml"), LEAD).unwrap();
        std::fs::write(env.root.join("orchestrations/team.yaml"), TEAM).unwrap();
        let puppets = Puppets::default();
        let service = Running::start(config(env, &puppets));
        let task = service.new_task("Speed up the site").await;
        Self {
            service,
            puppets,
            task,
        }
    }

    async fn start(&self) -> String {
        let path = format!("/projects/{PROJECT}/tasks/{}/executions", self.task);
        let run = self
            .service
            .post(&path, json!({ "orchestration": "team" }))
            .await;
        run["id"].as_str().unwrap().to_owned()
    }

    async fn thread(&self) -> Value {
        self.service
            .get(&format!("/tasks/{}/thread", self.task))
            .await
    }

    /// The entries of one kind, oldest first.
    async fn entries(&self, kind: &str) -> Vec<Value> {
        let thread = self.thread().await;
        let entries = thread["entries"].as_array().unwrap().iter();
        entries.filter(|e| e["kind"] == kind).cloned().collect()
    }

    fn messages(&self) -> String {
        format!("/tasks/{}/messages", self.task)
    }

    async fn refused(&self, body: Value) -> (StatusCode, Value) {
        let (status, error) = self
            .service
            .call(Method::POST, &self.messages(), Some(body))
            .await;
        (status, error["error"]["code"].clone())
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_message_to_the_task_reaches_the_agent_in_charge() {
    let env = Env::no_repo();
    let s = Setup::new(&env).await;
    assert_eq!(s.thread().await["recipient"], Value::Null);
    let nobody = s.refused(json!({ "text": "Hello?" })).await;
    assert_eq!(nobody, (StatusCode::CONFLICT, json!("nobody_to_write_to")));

    let run = s.start().await;
    let lead = s.puppets.wait("lead", 0).await;
    lead.ok(
        "spawn_agent",
        json!({ "profile": "fake-analyst", "task": "Measure the pages." }),
    )
    .await;
    let analyst = s.puppets.wait("fake-analyst", 0).await;

    let chief = json!({ "execution": run, "agent": "lead-1" });
    assert_eq!(s.thread().await["recipient"], chief);
    let sent = s
        .service
        .post(
            &s.messages(),
            json!({ "text": "Start with the home page." }),
        )
        .await;
    assert_eq!(sent["to"], chief);
    assert_eq!(sent.get("answered"), None);
    wait_for("the message at the lead", || async {
        let prompts = lead.prompts();
        prompts
            .iter()
            .any(|p| p.contains("home page"))
            .then_some(())
    })
    .await;

    // Someone else is named: the message goes there.
    let runs = s.service.get(&format!("/tasks/{}/agents", s.task)).await;
    assert_eq!(runs[0]["execution"], json!(run));
    let agents = runs[0]["agents"].as_array().unwrap();
    assert_eq!(agents.len(), 2, "{runs}");
    let child = agents.iter().find(|a| a["name"] == "fake-analyst").unwrap();
    let to = json!({ "execution": run, "agent": child["id"] });
    s.service
        .post(&s.messages(), json!({ "text": "Mobile too.", "to": to }))
        .await;
    wait_for("the message at the analyst", || async {
        let prompts = analyst.prompts();
        prompts
            .iter()
            .any(|p| p.contains("Mobile too"))
            .then_some(())
    })
    .await;
    let elsewhere = json!({ "text": "x", "to": { "execution": "other", "agent": "lead-1" } });
    let unknown = s.refused(elsewhere).await;
    assert_eq!(unknown, (StatusCode::NOT_FOUND, json!("unknown_execution")));

    // Both written messages show, then the answer of the analyst, which read one of them.
    analyst.end_turn();
    let answers = wait_for("the answer of the analyst", || async {
        let answers = s.entries("agent_message").await;
        (!answers.is_empty()).then_some(answers)
    })
    .await;
    assert_eq!(answers[0]["from"], to);
    let written = s.entries("message").await;
    assert_eq!(written.len(), 2, "{written:?}");
    assert_eq!(written[0]["from"], json!({ "by": "human" }));
    assert_eq!(written[1]["to"], to);

    let short = s
        .service
        .get(&format!("/tasks/{}/thread?limit=1", s.task))
        .await;
    assert_eq!(short["entries"].as_array().unwrap().len(), 1, "{short}");
    assert!(short["total"].as_u64().unwrap() > 1, "{short}");
    s.service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_message_answers_the_question_its_agent_waits_on() {
    let env = Env::no_repo();
    let s = Setup::new(&env).await;
    let run = s.start().await;
    let lead = s.puppets.wait("lead", 0).await;
    let asking = tokio::spawn({
        let lead = lead.clone();
        async move {
            let question = json!({ "question": "Which cache?", "options": ["Redis", "Memory"] });
            lead.ok("ask_human", question).await
        }
    });
    let question = wait_for("the question in the thread", || async {
        s.entries("question").await.pop()
    })
    .await;
    assert_eq!(question["agent"], "lead-1");
    assert_eq!(question["prompt"], "Which cache?");
    assert_eq!(question["options"], json!(["Redis", "Memory"]));
    assert_eq!(question["answer"], Value::Null);
    // The inbox carries the same question; a short thread keeps what waits for the human.
    let item = s.service.wait_for_inbox().await;
    assert_eq!(item["options"], question["options"]);
    assert_eq!(item["agent"], "lead-1");
    let short = s
        .service
        .get(&format!("/tasks/{}/thread?limit=0", s.task))
        .await;
    assert_eq!(short["entries"].as_array().unwrap().len(), 1, "{short}");

    let image = json!({ "media_type": "image/png", "data": PNG });
    let sent = s
        .service
        .post(
            &s.messages(),
            json!({
                "text": "Redis, see the graph.", "images": [image],
                "device": { "id": "d1", "name": "Pixel" },
            }),
        )
        .await;
    assert_eq!(sent["answered"], question["request"]);
    assert_eq!(sent["attachments"].as_array().unwrap().len(), 1);
    let request = question["request"].as_str().unwrap();
    let by = s.service.get(&format!("/requests/{request}/answer")).await;
    assert_eq!(by["device"]["name"], "Pixel", "{by}");
    let answer = asking.await.unwrap();
    assert!(
        answer.to_string().contains("Redis, see the graph."),
        "{answer}"
    );

    let question = s.entries("question").await.pop().unwrap();
    assert_eq!(question["answer"]["by"], json!({ "by": "human" }));
    assert_eq!(
        question["answer"]["answer"]["text"],
        "Redis, see the graph."
    );
    assert_eq!(s.service.get("/inbox").await["items"], json!([]));

    lead.ok("complete_step", json!({ "summary": "Done." }))
        .await;
    lead.end_turn();
    s.service.wait_for_status(&run, "succeeded").await;
    assert_eq!(s.entries("run_ended").await[0]["status"], "succeeded");
    // Nobody works: the one who was in charge still answers.
    let chief = json!({ "execution": run, "agent": "lead-1" });
    assert_eq!(s.thread().await["recipient"], chief);
    s.service.shutdown();
}

impl Setup {
    /// A run whose supervisor did its work and left.
    async fn finished(&self) -> String {
        let run = self.start().await;
        let lead = self.puppets.wait("lead", 0).await;
        lead.ok("complete_step", json!({ "summary": "Done." }))
            .await;
        lead.end_turn();
        self.service.wait_for_status(&run, "succeeded").await;
        run
    }

    async fn close(&self) -> (StatusCode, Value) {
        let path = format!("/projects/{PROJECT}/tasks/{}/close", self.task);
        self.service.call(Method::POST, &path, None).await
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_finished_task_still_answers_even_closed() {
    let env = Env::no_repo();
    let s = Setup::new(&env).await;
    let run = s.finished().await;
    let chief = json!({ "execution": run, "agent": "lead-1" });
    let sent = s
        .service
        .post(&s.messages(), json!({ "text": "Why this cache?" }))
        .await;
    assert_eq!(sent["to"], chief);
    let lead = s.puppets.wait("lead", 1).await;
    assert!(lead.resume.is_some(), "the same conversation");
    assert!(lead.prompts()[0].contains("Why this cache?"));

    // It shows at work, and its run is still over.
    let runs = s.service.get(&format!("/tasks/{}/agents", s.task)).await;
    assert_eq!(runs[0]["live"], true);
    let single = s.service.get(&format!("/executions/{run}/agents")).await;
    assert_eq!(single["execution"], runs[0]["execution"]);
    assert_eq!(single["live"], runs[0]["live"]);
    assert_eq!(single["agents"][0]["id"], runs[0]["agents"][0]["id"]);
    assert_eq!(runs[0]["agents"][0]["status"], "running", "{runs}");
    let execution = s.service.get(&format!("/executions/{run}")).await;
    assert_eq!(execution["status"], "succeeded");
    let task = format!("/tasks/{}", s.task);
    let view = s.service.get(&task).await;
    assert_eq!(view["status"], "succeeded");
    assert_eq!(view["column"], "in_progress", "{view}");

    // Its question reaches the inbox like any other.
    let asking = tokio::spawn({
        let lead = lead.clone();
        async move { lead.ok("ask_human", json!({ "question": "Sure?" })).await }
    });
    assert_eq!(s.service.wait_for_inbox().await["agent"], "lead-1");
    let answered = s
        .service
        .post(&s.messages(), json!({ "text": "Yes." }))
        .await;
    assert!(answered["answered"].is_string(), "{answered}");
    asking.await.unwrap();

    let (status, error) = s.close().await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(error["error"]["code"], "agent_talking");
    lead.end_turn();
    wait_for("the end of its answer", || async {
        let runs = s.service.get(&format!("/tasks/{}/agents", s.task)).await;
        (runs[0]["live"] == false).then_some(())
    })
    .await;
    assert_eq!(s.service.get(&task).await["column"], "done");
    assert_eq!(s.close().await.0, StatusCode::OK);
    // A refused message leaves it closed; one that is sent reopens it.
    assert_eq!(s.thread().await["recipient"], chief);
    let empty = s.refused(json!({ "text": " ", "to": chief })).await;
    assert_eq!(empty.1, json!("empty_message"));
    assert!(s.service.get(&task).await["closed_at"].is_string());
    let sent = s
        .service
        .post(&s.messages(), json!({ "text": "One more thing." }))
        .await;
    assert_eq!(sent["to"], chief);
    let lead = s.puppets.wait("lead", 2).await;
    assert!(lead.prompts()[0].contains("One more thing."));
    let view = s.service.get(&task).await;
    assert_eq!(view["closed_at"], Value::Null);
    assert_eq!(view["column"], "in_progress", "{view}");
    lead.end_turn();
    s.service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_message_wakes_up_an_interrupted_run() {
    let env = Env::no_repo();
    let s = Setup::new(&env).await;
    let run = s.start().await;
    s.puppets.wait("lead", 0).await;
    let Setup {
        service,
        puppets,
        task,
    } = s;
    service.crash();
    let s = Setup {
        service: Running::start(config(&env, &puppets)),
        puppets,
        task,
    };
    s.service.wait_for_status(&run, "interrupted").await;
    let chief = json!({ "execution": run, "agent": "lead-1" });
    assert_eq!(s.thread().await["recipient"], chief);
    let sent = s
        .service
        .post(&s.messages(), json!({ "text": "And the docs." }))
        .await;
    assert_eq!(sent["to"], chief);
    let lead = s.puppets.wait("lead", 1).await;
    wait_for("the message after the restart", || async {
        let said = lead.prompts().join("\n");
        said.contains("And the docs.").then_some(())
    })
    .await;
    lead.ok("complete_step", json!({ "summary": "Done." }))
        .await;
    lead.end_turn();
    s.service.wait_for_status(&run, "succeeded").await;
    s.service.shutdown();
}
