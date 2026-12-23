//! The concierge of a task (§17), played by the test: what it may answer, what it may send,
//! and what happens without it.

use std::sync::Arc;
use std::time::Duration;

use crate::common::puppet::{Puppet, Puppets};
use crate::common::*;
use honeypot_core::HarnessKind;
use honeypot_engine::HarnessRegistry;
use honeypot_service::task_concierge::Timings;
use honeypot_service::{Clock, HarnessSetup};
use jiff::tz::TimeZone;
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};
use tokio::task::JoinHandle;

const LEAD: &str = "name: lead\nharness: fake\ninstructions: You lead the work.\n";
const CONCIERGE: &str =
    "name: concierge\nharness: fake\ntools:\n  allow: []\ninstructions: Write the digest.\n";
const TEAM: &str = r#"
name: team
steps:
  - id: build
    type: supervised
    supervisor: lead
    allowed_agents: [fake-analyst]
"#;

/// Long enough for a test to look before the human gets the question.
const HOLD: Duration = Duration::from_secs(60);

/// A task with a lead and an analyst at work.
struct Setup {
    service: Running,
    puppets: Puppets,
    task: String,
    lead: Puppet,
}

impl Setup {
    async fn new(env: &Env, hold: Duration) -> Self {
        std::fs::write(env.root.join("agents/lead.yaml"), LEAD).unwrap();
        std::fs::write(env.root.join("agents/concierge.yaml"), CONCIERGE).unwrap();
        std::fs::write(env.root.join("orchestrations/team.yaml"), TEAM).unwrap();
        let puppets = Puppets::default();
        let mut config = env.config();
        let mut registry = HarnessRegistry::new();
        registry.register(HarnessKind::Fake, Arc::new(puppets.clone()));
        config.harnesses = HarnessSetup::Custom(registry);
        config.concierge_timings = Timings {
            group: Duration::from_millis(50),
            hold,
        };
        // Before the time of the digest: it must not run here.
        let now = "2026-06-01T05:00:00Z".parse().unwrap();
        config.clock = Clock::new(move || now);
        config.time_zone = TimeZone::UTC;
        let service = Running::start(config);

        let task = service.new_task("Speed up the site").await;
        let text = json!({ "description": "Pages are slow.\nKeep the public URLs unchanged." });
        let path = format!("/tasks/{task}");
        let (status, body) = service.call(Method::PATCH, &path, Some(text)).await;
        assert!(status.is_success(), "{body}");
        let path = format!("/projects/{PROJECT}/tasks/{task}/executions");
        service
            .post(&path, json!({ "orchestration": "team" }))
            .await;
        let lead = puppets.wait("lead", 0).await;
        Self {
            service,
            puppets,
            task,
            lead,
        }
    }

    async fn with_analyst(env: &Env, hold: Duration) -> (Self, Puppet) {
        let s = Self::new(env, hold).await;
        let child = json!({ "profile": "fake-analyst", "task": "Measure the pages." });
        s.lead.ok("spawn_agent", child).await;
        let analyst = s.puppets.wait("fake-analyst", 0).await;
        (s, analyst)
    }

    fn ask(&self, question: &str) -> JoinHandle<Value> {
        let (lead, question) = (self.lead.clone(), json!({ "question": question }));
        tokio::spawn(async move { lead.ok("ask_human", question).await })
    }

    async fn thread(&self) -> Value {
        let path = format!("/tasks/{}/thread", self.task);
        self.service.get(&path).await
    }

    async fn entries(&self, kind: &str) -> Vec<Value> {
        let thread = self.thread().await;
        let entries = thread["entries"].as_array().unwrap().iter();
        entries.filter(|e| e["kind"] == kind).cloned().collect()
    }

    async fn write(&self, text: &str) -> Value {
        let path = format!("/tasks/{}/messages", self.task);
        self.service.post(&path, json!({ "text": text })).await
    }

    /// The question of the inbox once the human has it.
    async fn released(&self) -> Value {
        wait_for("the question at the human", || async {
            let inbox = self.service.get("/inbox").await;
            let item = inbox["items"].as_array()?.first()?.clone();
            item.get("concierge_until").is_none().then_some(item)
        })
        .await
    }

    async fn wakeups(&self) -> Value {
        self.service.get("/concierge").await["task_wakeups_today"].clone()
    }
}

async fn heard(agent: &Puppet, text: &str) {
    wait_for(&format!("{text:?} at the agent"), || async {
        let prompts = agent.prompts();
        prompts.iter().any(|p| p.contains(text)).then_some(())
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn it_answers_a_question_only_with_a_real_quote() {
    let env = Env::new();
    let (s, _analyst) = Setup::with_analyst(&env, HOLD).await;
    let asking = s.ask("May I rename the URLs?");
    let concierge = s.puppets.wait("concierge", 0).await;
    let item = s.service.wait_for_inbox().await;
    assert!(item["concierge_until"].is_string(), "{item}");
    let thread = s.thread().await;
    assert_eq!(thread["concierge"], true);
    assert_eq!(thread["held"].as_object().unwrap().len(), 1, "{thread}");

    let prompt = concierge.prompts().remove(0);
    for part in [
        "Keep the public URLs unchanged.",
        "`r1/lead-1`",
        "waits for the answer to Q1",
        "- Q1: question of `r1/lead-1`",
        "May I rename the URLs?",
    ] {
        assert!(prompt.contains(part), "{part:?} is not in {prompt}");
    }

    let answer = |quote: &str| {
        json!({
            "question": "Q1",
            "text": "No, keep them.",
            "source": "description",
            "quote": quote,
        })
    };
    let made_up = answer("Renaming the URLs is not allowed");
    let refused = concierge.refused("answer_question", made_up).await;
    assert!(refused.contains("not in the source"), "{refused}");
    // The agent reads nothing before its answer.
    let to = json!({ "agent": "r1/lead-1", "text": "Keep them." });
    let refused = concierge.refused("message_agent", to).await;
    assert!(refused.contains("answer_question"), "{refused}");
    concierge
        .ok("answer_question", answer("keep the public URLs"))
        .await;

    let got = asking.await.unwrap().to_string();
    assert!(got.contains("No, keep them."), "{got}");
    assert!(got.contains("concierge"), "{got}");
    let question = s.entries("question").await.pop().unwrap();
    assert_eq!(question["answer"]["by"], json!({ "by": "concierge" }));
    assert_eq!(question["answer"]["source"]["from"], "description");
    assert_eq!(s.service.get("/inbox").await["items"], json!([]));
    assert_eq!(s.wakeups().await, 1);

    // It remembers what it wrote, and is not woken up by itself.
    concierge
        .ok("notebook_write", json!({ "content": "URLs stay." }))
        .await;
    let notebook = env.task_folder(&s.task).concierge_notebook();
    assert_eq!(std::fs::read_to_string(notebook).unwrap(), "URLs stay.");
    concierge.end_turn();
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(s.puppets.count("concierge"), 1);
    s.service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_question_it_leaves_is_for_the_human() {
    let env = Env::new();
    let (s, _analyst) = Setup::with_analyst(&env, HOLD).await;
    let asking = s.ask("Redis or memory?");
    let concierge = s.puppets.wait("concierge", 0).await;
    concierge
        .ok("leave_to_human", json!({ "question": "Q1" }))
        .await;
    let item = s.released().await;
    // Too late to change its mind.
    let late = json!({
        "question": "Q1",
        "text": "Memory.",
        "source": "description",
        "quote": "Keep the public URLs unchanged.",
    });
    let refused = concierge.refused("answer_question", late).await;
    assert!(refused.contains("the human has Q1"), "{refused}");
    concierge.end_turn();

    let path = format!("/inbox/{}/answer", item["request"].as_str().unwrap());
    let reply = json!({ "kind": "reply", "text": "Redis." });
    let (status, body) = s.service.call(Method::POST, &path, Some(reply)).await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    assert!(asking.await.unwrap().to_string().contains("Redis."));

    // A wake-up that does nothing leaves the question too.
    let _asking = s.ask("Which color?");
    let concierge = s.puppets.wait("concierge", 1).await;
    concierge.end_turn();
    let item = s.released().await;
    assert_eq!(item["prompt"], "Which color?");
    s.service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_slow_concierge_does_not_keep_a_question() {
    let env = Env::new();
    let (s, _analyst) = Setup::with_analyst(&env, Duration::from_millis(1500)).await;
    let _asking = s.ask("Redis or memory?");
    // It never does anything.
    let _concierge = s.puppets.wait("concierge", 0).await;
    let item = s.released().await;
    assert_eq!(item["prompt"], "Redis or memory?");
    s.service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn it_sorts_the_messages_written_to_the_task() {
    let env = Env::new();
    let (s, analyst) = Setup::with_analyst(&env, HOLD).await;
    analyst.uses("Bash", 1);
    let sent = s.write("Measure the mobile pages first.").await;
    assert_eq!(sent["to"], Value::Null);
    let concierge = s.puppets.wait("concierge", 0).await;
    let prompt = concierge.prompts().remove(0);
    assert!(prompt.contains("The human wrote to the task"), "{prompt}");
    assert!(prompt.contains("    seen: "), "{prompt}");
    let nobody = json!({ "agent": "r7/dev-1", "text": "Mobile first." });
    concierge.refused("message_agent", nobody).await;
    let to = json!({ "agent": "r1/fake-analyst-2", "text": "Mobile first." });
    concierge.ok("message_agent", to).await;
    concierge
        .ok("reply", json!({ "text": "The analyst has it." }))
        .await;
    heard(&analyst, "Mobile first.").await;

    // The three of them show, in order.
    let messages = s.entries("message").await;
    let from: Vec<&Value> = messages.iter().map(|m| &m["from"]["by"]).collect();
    assert_eq!(from, ["human", "concierge", "concierge"], "{messages:?}");
    assert_eq!(messages[1]["to"]["agent"], "fake-analyst-2");

    // The result of an agent, once it has one.
    let of_analyst = json!({ "agent_id": "r1/fake-analyst-2" });
    let result = concierge.ok("read_result", of_analyst.clone()).await;
    assert_eq!(result["result"], Value::Null, "{result}");
    analyst.end_turn();
    let result = wait_for("the result of the analyst", || async {
        let result = concierge.ok("read_result", of_analyst.clone()).await;
        (!result["result"].is_null()).then_some(result)
    })
    .await;
    assert_eq!(result["result"], "Done.");
    concierge.end_turn();
    s.service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_message_it_forgets_goes_to_the_agent_in_charge() {
    let env = Env::new();
    let (s, _analyst) = Setup::with_analyst(&env, HOLD).await;
    s.write("Also look at the images.").await;
    let concierge = s.puppets.wait("concierge", 0).await;
    // Written during the wake-up: for the next one.
    s.write("And at the fonts.").await;
    concierge.end_turn();
    heard(&s.lead, "Also look at the images.").await;
    let concierge = s.puppets.wait("concierge", 1).await;
    let prompt = concierge.prompts().remove(0);
    let news = prompt.split("# News").nth(1).unwrap();
    assert!(news.contains("fonts") && !news.contains("images"), "{news}");
    concierge.end_turn();
    heard(&s.lead, "And at the fonts.").await;
    s.service.shutdown();
}

/// Two messages in one wake-up, the first one written while another wake-up ran.
async fn two_messages(s: &Setup) -> Puppet {
    s.write("Hello.").await;
    let first = s.puppets.wait("concierge", 0).await;
    s.write("Where are we?").await;
    s.write("Also look at the images.").await;
    first.ok("reply", json!({ "text": "Hello!" })).await;
    first.end_turn();
    s.puppets.wait("concierge", 1).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_answer_to_one_message_does_not_settle_the_other() {
    let env = Env::new();
    let (s, _analyst) = Setup::with_analyst(&env, HOLD).await;
    let concierge = two_messages(&s).await;
    let prompt = concierge.prompts().remove(0);
    assert!(prompt.contains("- M2. The human wrote"), "{prompt}");

    // It has to say which one it answers: nothing goes out before.
    let refused = concierge
        .refused("reply", json!({ "text": "Half way." }))
        .await;
    assert!(refused.contains("M1, M2"), "{refused}");
    let to_first = json!({ "text": "Half way.", "messages": ["M1"] });
    concierge.ok("reply", to_first).await;
    concierge.end_turn();

    heard(&s.lead, "Also look at the images.").await;
    let prompts = s.lead.prompts().join("\n");
    assert!(!prompts.contains("Where are we?"), "{prompts}");
    assert!(!prompts.contains("Hello."), "{prompts}");
    s.service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_message_an_agent_refuses_goes_to_the_agent_in_charge() {
    let env = Env::new();
    let (s, _analyst) = Setup::with_analyst(&env, HOLD).await;
    let concierge = two_messages(&s).await;
    let ok = json!({ "agent": "r1/fake-analyst-2", "text": "Where are we?", "messages": ["M1"] });
    concierge.ok("message_agent", ok).await;
    // No such agent in the run: the engine refuses.
    let gone = json!({ "agent": "r1/dev-9", "text": "The images.", "messages": ["M2"] });
    concierge.refused("message_agent", gone).await;
    // Saying that it went well changes nothing.
    let claim = json!({ "text": "The developer has it.", "messages": ["M2"] });
    concierge.ok("reply", claim).await;
    concierge.end_turn();
    heard(&s.lead, "Also look at the images.").await;
    assert!(!s.lead.prompts().join("\n").contains("Where are we?"));
    s.service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_task_works_without_it() {
    let env = Env::new();
    let s = Setup::new(&env, HOLD).await;
    // One agent: nothing to sort.
    let sent = s.write("Start with the home page.").await;
    assert_eq!(sent["to"]["agent"], "lead-1");
    assert_eq!(s.thread().await["concierge"], false);

    // Turned off in the settings.
    let child = json!({ "profile": "fake-analyst", "task": "Measure the pages." });
    s.lead.ok("spawn_agent", child).await;
    s.puppets.wait("fake-analyst", 0).await;
    assert_eq!(s.thread().await["concierge"], true);
    let mut settings = s.service.get("/settings").await["settings"].clone();
    settings["concierge"]["max_task_wakeups_per_day"] = json!(0);
    s.service
        .call(Method::PUT, "/settings", Some(settings))
        .await;
    let sent = s.write("Then the search page.").await;
    assert_eq!(sent["to"]["agent"], "lead-1");
    let _asking = s.ask("Redis or memory?");
    let item = s.service.wait_for_inbox().await;
    assert_eq!(item.get("concierge_until"), None, "{item}");
    assert_eq!(s.puppets.count("concierge"), 0);
    s.service.shutdown();
}
