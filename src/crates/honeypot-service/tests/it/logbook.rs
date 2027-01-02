//! The logbook of a task: where its batches begin and end, whatever stops, and the notes of the
//! concierge, played by the test.

use std::sync::Arc;
use std::time::Duration;

use crate::common::puppet::{JOB, Puppet, Puppets};
use crate::common::*;
use honeypot_core::HarnessKind;
use honeypot_engine::HarnessRegistry;
use honeypot_service::task_concierge::Timings;
use honeypot_service::{Clock, HarnessSetup, ServiceConfig};
use jiff::tz::TimeZone;
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};

mod named;
mod orphans;
mod shell;
mod traces;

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

/// Longer than a batch takes to be written down once nothing moves.
const QUIET: Duration = Duration::from_millis(600);

struct Setup {
    service: Running,
    puppets: Puppets,
    task: String,
    run: String,
    lead: Puppet,
}

fn config(env: &Env, puppets: &Puppets) -> ServiceConfig {
    let mut config = env.config();
    let mut registry = HarnessRegistry::new();
    registry.register(HarnessKind::Fake, Arc::new(puppets.clone()));
    config.harnesses = HarnessSetup::Custom(registry);
    config.concierge_timings = Timings {
        group: Duration::from_millis(50),
        hold: Duration::from_secs(60),
    };
    // Before the time of the digest: it must not run here.
    let now = "2026-06-01T05:00:00Z".parse().unwrap();
    config.clock = Clock::new(move || now);
    config.time_zone = TimeZone::UTC;
    config
}

/// A task whose lead is at work. `concierge`: its agent file is there.
async fn start(env: &Env, concierge: bool) -> Setup {
    start_with(env, concierge, |_| {}).await
}

async fn start_with(env: &Env, concierge: bool, change: fn(&mut ServiceConfig)) -> Setup {
    std::fs::write(env.root.join("agents/lead.yaml"), LEAD).unwrap();
    std::fs::write(env.root.join("orchestrations/team.yaml"), TEAM).unwrap();
    if concierge {
        std::fs::write(env.root.join("agents/concierge.yaml"), CONCIERGE).unwrap();
    }
    let puppets = Puppets::default();
    let mut config = config(env, &puppets);
    change(&mut config);
    let service = Running::start(config);
    let task = service.new_task("Speed up the site").await;
    let run = launch(&service, &task).await;
    let lead = puppets.wait("lead", 0).await;
    Setup {
        service,
        puppets,
        task,
        run,
        lead,
    }
}

async fn launch(service: &Running, task: &str) -> String {
    launch_in(service, task, "worktree").await
}

async fn launch_in(service: &Running, task: &str, mode: &str) -> String {
    let run = service
        .post(
            &format!("/projects/{PROJECT}/tasks/{task}/executions"),
            json!({ "orchestration": "team", "mode": mode }),
        )
        .await;
    run["id"].as_str().unwrap().to_owned()
}

/// The lead says that the work is finished, then its last words.
async fn ends(lead: &Puppet, words: &str) {
    lead.ok("complete_step", json!({ "summary": "Done." }))
        .await;
    lead.answers(words);
}

fn note(done: &str) -> String {
    json!({ "done": [done], "left": [], "decide": [], "now": "The cache works." }).to_string()
}

impl Setup {
    fn path(&self, rest: &str) -> String {
        format!("/tasks/{}/{rest}", self.task)
    }

    async fn logbook(&self) -> Value {
        self.service.get(&self.path("logbook")).await
    }

    /// The entries, once there are `count`.
    async fn entries(&self, count: usize) -> Vec<Value> {
        let entries = wait_for(&format!("{count} entries"), || async {
            let entries = self.logbook().await["entries"].as_array().unwrap().clone();
            (entries.len() >= count).then_some(entries)
        })
        .await;
        assert_eq!(entries.len(), count, "{entries:?}");
        entries
    }

    /// Nothing more comes.
    async fn still(&self, count: usize) -> Vec<Value> {
        tokio::time::sleep(QUIET).await;
        self.entries(count).await
    }

    async fn noted(&self, nth: usize) -> Value {
        wait_for("the note", || async {
            let entry = self.logbook().await["entries"][nth].clone();
            entry["note"].is_object().then_some(entry)
        })
        .await
    }

    async fn analyst(&self, nth: usize) -> Puppet {
        let child = json!({ "profile": "fake-analyst", "task": "Measure the pages." });
        self.lead.ok("spawn_agent", child).await;
        self.puppets.wait("fake-analyst", nth).await
    }

    async fn write(&self, text: &str) {
        self.service
            .post(&self.path("messages"), json!({ "text": text }))
            .await;
    }

    async fn heard(&self, agent: &Puppet, text: &str) {
        wait_for(&format!("{text:?} at the agent"), || async {
            let prompts = agent.prompts();
            prompts.iter().any(|p| p.contains(text)).then_some(())
        })
        .await;
    }

    /// An entry, its note not written: the job got nothing it could use.
    async fn first_batch(&self) -> String {
        self.lead.writes("src/cache.rs");
        ends(&self.lead, "I changed 14 pages.").await;
        self.entries(1).await[0]["batch"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    /// Calls a route of the concierge while the test plays its `nth` job.
    async fn asks(&self, nth: usize, path: &str, body: Value, answer: &str) -> (StatusCode, Value) {
        let playing = async { self.puppets.wait(JOB, nth).await.answers(answer) };
        let call = self.service.call(Method::POST, path, Some(body));
        tokio::join!(call, playing).0
    }

    async fn no_budget(&self) {
        let mut settings = self.service.get("/settings").await["settings"].clone();
        settings["concierge"]["max_task_wakeups_per_day"] = json!(0);
        let (status, body) = self
            .service
            .call(Method::PUT, "/settings", Some(settings))
            .await;
        assert!(status.is_success(), "{body}");
    }

    async fn unavailable(&self, path: &str, body: Value, reason: &str) {
        let (status, error) = self.service.call(Method::POST, path, Some(body)).await;
        assert_eq!(status, StatusCode::CONFLICT, "{path}: {error}");
        assert_eq!(error["error"]["code"], "concierge_unavailable", "{error}");
        assert_eq!(error["error"]["reason"], reason, "{error}");
    }
}

/// How many times a batch was written in the journal of the task.
fn closed(env: &Env, task: &str) -> usize {
    let journal = std::fs::read_to_string(env.task_folder(task).events()).unwrap();
    journal.matches("\"batch_closed\"").count()
}

// ---------------------------------------------------------------------------
// Where a batch begins and ends
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn one_agent_that_changed_a_file_makes_an_entry() {
    let env = Env::no_repo();
    let s = start(&env, false).await;
    s.lead.writes("src/cache.rs");
    s.still(0).await;
    ends(&s.lead, "The pages are in a cache.").await;
    let entry = s.entries(1).await.remove(0);
    assert_eq!(entry["number"], 1, "{entry}");
    assert_eq!(entry["outcome"], "ended");
    assert_eq!(entry["asked"], json!(["Print hello on start."]));
    assert_eq!(entry["last_words"]["text"], "The pages are in a cache.");
    assert_eq!(entry["facts"]["agents"], json!(["lead"]));
    assert_eq!(entry["facts"]["orphans"], json!([]));
    assert!(entry["facts"]["files"]["count"].is_number(), "{entry}");
    // Without the concierge: the facts and the last words, and why there is no note.
    let logbook = s.logbook().await;
    assert_eq!(logbook["note_unavailable"], "no_agent", "{logbook}");
    assert_eq!(logbook["entries"][0]["note"], Value::Null);
    assert_eq!(logbook["writing"], json!([]));
    assert_eq!(s.puppets.count(JOB), 0);
    s.service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn three_agents_make_one_entry_when_the_last_one_ends() {
    let env = Env::no_repo();
    let s = start(&env, false).await;
    let first = s.analyst(0).await;
    let second = s.analyst(1).await;
    first.writes("src/a.rs");
    first.answers("A is done.");
    s.still(0).await;
    second.writes("src/b.rs");
    s.lead.answers("I wait for them.");
    s.still(0).await;
    second.answers("B is done.");
    // The lead reads their results, then ends.
    s.heard(&s.lead, "B is done.").await;
    s.still(0).await;
    ends(&s.lead, "Both are done.").await;
    let entry = s.entries(1).await.remove(0);
    assert_eq!(entry["last_words"]["text"], "Both are done.", "{entry}");
    let agents = entry["facts"]["agents"].as_array().unwrap();
    assert!(agents.contains(&json!("lead")), "{entry}");
    assert!(agents.contains(&json!("fake-analyst")), "{entry}");
    s.still(1).await;
    s.service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_message_during_the_work_stays_in_the_batch_and_the_next_one_opens_another() {
    let env = Env::no_repo();
    let s = start(&env, false).await;
    s.lead.writes("src/cache.rs");
    s.write("And the images.").await;
    s.heard(&s.lead, "And the images.").await;
    s.lead.writes("src/images.rs");
    ends(&s.lead, "Both are done.").await;
    let entry = s.entries(1).await.remove(0);
    let asked = json!(["Print hello on start.", "And the images."]);
    assert_eq!(entry["asked"], asked, "{entry}");

    // A plain question: nothing changed, no entry.
    s.write("Why a cache?").await;
    let lead = answering(&s, "Why a cache?").await;
    ends(&lead, "Because it is faster.").await;
    s.still(1).await;

    s.write("Now the fonts.").await;
    let lead = answering(&s, "Now the fonts.").await;
    lead.writes("src/fonts.rs");
    ends(&lead, "The fonts are done.").await;
    let entries = s.entries(2).await;
    assert_eq!(entries[1]["number"], 2);
    assert_eq!(entries[1]["asked"], json!(["Now the fonts."]));
    assert_eq!(entries[1]["last_words"]["text"], "The fonts are done.");
    s.service.shutdown();
}

/// The session of the lead that got `text`: the same one, or a new one that goes on with it.
async fn answering(s: &Setup, text: &str) -> Puppet {
    wait_for(&format!("{text:?} at the lead"), || async {
        for nth in (0..s.puppets.count("lead")).rev() {
            let lead = s.puppets.wait("lead", nth).await;
            if lead.prompts().iter().any(|p| p.contains(text)) {
                return Some(lead);
            }
        }
        None
    })
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_answer_to_a_question_goes_on_with_the_same_batch() {
    let env = Env::no_repo();
    let s = start(&env, false).await;
    s.lead.writes("src/cache.rs");
    let lead = s.lead.clone();
    let asking = tokio::spawn(async move {
        lead.ok("ask_human", json!({ "question": "Redis or memory?" }))
            .await
    });
    let item = s.service.wait_for_inbox().await;
    s.still(0).await;
    let path = format!("/inbox/{}/answer", item["request"].as_str().unwrap());
    let reply = json!({ "kind": "reply", "text": "Memory." });
    let (status, body) = s.service.call(Method::POST, &path, Some(reply)).await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    asking.await.unwrap();
    ends(&s.lead, "In memory, then.").await;
    let entry = s.entries(1).await.remove(0);
    assert_eq!(entry["asked"], json!(["Print hello on start."]), "{entry}");
    assert_eq!(entry["last_words"]["text"], "In memory, then.");
    s.service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_run_stopped_by_hand_is_interrupted() {
    let env = Env::no_repo();
    let s = start(&env, false).await;
    s.lead.writes("src/cache.rs");
    s.still(0).await;
    let path = format!("/executions/{}/cancel", s.run);
    s.service.post(&path, json!({})).await;
    let entry = s.entries(1).await.remove(0);
    assert_eq!(entry["outcome"], "interrupted", "{entry}");
    s.service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_variants_have_their_own_batches() {
    let env = Env::no_repo();
    let s = start(&env, false).await;
    let other = launch(&s.service, &s.task).await;
    let second = s.puppets.wait("lead", 1).await;
    s.lead.writes("src/cache.rs");
    second.writes("src/redis.rs");
    ends(&second, "With Redis.").await;
    let entry = s.entries(1).await.remove(0);
    assert_eq!(entry["last_words"]["text"], "With Redis.");
    s.still(1).await;
    ends(&s.lead, "In memory.").await;
    let entries = s.entries(2).await;
    let numbers: Vec<&Value> = entries.iter().map(|e| &e["number"]).collect();
    assert_eq!(numbers, [1, 2]);
    for (entry, run) in entries.iter().zip([&other, &s.run]) {
        let batch = entry["batch"].as_str().unwrap();
        assert!(batch.starts_with(run.as_str()), "{batch} is not of {run}");
        // Git counts for the whole task: with two variants, only what was seen is said.
        assert_eq!(entry["facts"]["files"]["count"], 1, "{entry}");
        assert_eq!(entry["facts"]["files"]["exact"], false, "{entry}");
    }
    s.service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_batch_cut_by_a_crash_is_closed_once_at_the_next_start() {
    let env = Env::no_repo();
    let mut s = start(&env, false).await;
    s.lead.writes("src/cache.rs");
    s.still(0).await;
    s.service.crash();
    for crash in [true, false, true] {
        s.service = Running::start(config(&env, &s.puppets));
        let entry = s.still(1).await.remove(0);
        assert_eq!(entry["outcome"], "interrupted", "{entry}");
        assert_eq!(closed(&env, &s.task), 1);
        match crash {
            true => s.service.crash(),
            false => s.service.shutdown(),
        }
    }

    // The human goes on: the rest of the work is another batch.
    s.service = Running::start(config(&env, &s.puppets));
    let path = format!("/executions/{}/resume", s.run);
    s.service.post(&path, json!({})).await;
    let lead = s.puppets.wait("lead", 1).await;
    lead.writes("src/images.rs");
    ends(&lead, "All is done.").await;
    let entries = s.entries(2).await;
    assert_eq!(entries[1]["outcome"], "ended", "{entries:?}");
    assert_ne!(entries[0]["batch"], entries[1]["batch"]);
    s.still(2).await;
    assert_eq!(closed(&env, &s.task), 2);
    s.service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_batch_that_ended_just_before_a_crash_is_found_again() {
    let env = Env::no_repo();
    let slow = |config: &mut ServiceConfig| {
        config.concierge_timings.group = Duration::from_secs(600);
    };
    let mut s = start_with(&env, false, slow).await;
    s.lead.writes("src/cache.rs");
    ends(&s.lead, "Done with the cache.").await;
    s.service.wait_for_status(&s.run, "succeeded").await;
    assert_eq!(s.logbook().await["entries"], json!([]));
    s.service.crash();
    s.service = Running::start(config(&env, &s.puppets));
    let entry = s.entries(1).await.remove(0);
    assert_eq!(entry["last_words"]["text"], "Done with the cache.");
    assert_eq!(entry["outcome"], "ended", "{entry}");
    s.still(1).await;
    assert_eq!(closed(&env, &s.task), 1);
    s.service.shutdown();
}

// ---------------------------------------------------------------------------
// The notes
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_note_of_a_lone_agent_keeps_only_what_the_agent_said() {
    let env = Env::no_repo();
    let s = start(&env, true).await;
    s.lead.writes("src/cache.rs");
    ends(&s.lead, "I changed 14 pages. The images are left.").await;
    let job = s.puppets.wait(JOB, 0).await;
    let logbook = s.logbook().await;
    assert_eq!(logbook["writing"][0], logbook["entries"][0]["batch"]);
    assert_eq!(logbook["note_unavailable"], Value::Null);
    let prompt = job.prompts().remove(0);
    assert!(prompt.contains("I changed 14 pages."), "{prompt}");
    assert!(prompt.contains("Print hello on start."), "{prompt}");
    assert!(prompt.chars().count() <= 16_000);

    let answer = json!({
        "done": ["14 pages are faster.", "99 pages are faster.", "See `src/ghost.rs`."],
        "left": ["The images."],
        "decide": ["Which images first?"],
        "now": "The pages are 80 % faster.",
    });
    job.answers(&answer.to_string());
    let entry = s.noted(0).await;
    let note = &entry["note"];
    assert_eq!(note["done"], json!(["14 pages are faster."]), "{note}");
    assert_eq!(note["left"], json!(["The images."]));
    // No agent asks anything.
    assert_eq!(note["decide"], json!([]));
    assert_eq!(note["now"], Value::Null);
    assert_eq!(note["by"]["by"], "concierge");
    // It is counted with the wake-ups of the day.
    let today = s.service.get("/concierge").await["task_wakeups_today"].clone();
    assert_eq!(today, 1);
    s.service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_answer_that_is_not_the_json_makes_no_note() {
    let env = Env::no_repo();
    let s = start(&env, true).await;
    let batch = s.first_batch().await;
    s.puppets.wait(JOB, 0).await.answers("All is well!");
    wait_for("the end of the job", || async {
        let logbook = s.logbook().await;
        (logbook["writing"] == json!([])).then_some(())
    })
    .await;
    assert_eq!(s.logbook().await["entries"][0]["note"], Value::Null);

    let redo = s.path(&format!("logbook/{batch}/redo"));
    let (status, entry) = s
        .asks(1, &redo, json!({}), &note("14 pages changed."))
        .await;
    assert_eq!(status, StatusCode::OK, "{entry}");
    assert_eq!(entry["note"]["done"], json!(["14 pages changed."]));
    assert_eq!(s.logbook().await["standing"]["text"], "The cache works.");
    let (status, error) = s.asks(2, &redo, json!({}), "no").await;
    assert_eq!(status, StatusCode::CONFLICT, "{error}");
    assert_eq!(error["error"]["reason"], "unusable_answer");
    // A failure takes nothing away.
    let entry = s.logbook().await["entries"][0].clone();
    assert_eq!(entry["note"]["done"], json!(["14 pages changed."]));
    s.service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_human_corrects_a_note_and_nothing_writes_over_it() {
    let env = Env::no_repo();
    let s = start(&env, true).await;
    let batch = s.first_batch().await;
    let job = s.puppets.wait(JOB, 0).await;
    let path = s.path(&format!("logbook/{batch}"));
    let mine = json!({ "done": ["  My words.  ", ""], "now": "Ready." });
    let (status, entry) = s.service.call(Method::PUT, &path, Some(mine)).await;
    assert_eq!(status, StatusCode::OK, "{entry}");
    assert_eq!(entry["note"]["done"], json!(["My words."]));
    assert_eq!(entry["note"]["by"]["by"], "human");
    // The concierge was still writing.
    job.answers(&note("14 pages changed."));
    wait_for("the end of the job", || async {
        (s.logbook().await["writing"] == json!([])).then_some(())
    })
    .await;
    let entry = s.logbook().await["entries"][0].clone();
    assert_eq!(entry["note"]["by"]["by"], "human", "{entry}");

    let redo = format!("{path}/redo");
    let (status, error) = s
        .service
        .call(Method::POST, &redo, Some(json!({ "force": false })))
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(error["error"]["code"], "edited_by_human", "{error}");
    let force = json!({ "force": true });
    let (status, entry) = s.asks(1, &redo, force, &note("14 pages changed.")).await;
    assert_eq!(status, StatusCode::OK, "{entry}");
    assert_eq!(entry["note"]["by"]["by"], "concierge");

    let nowhere = s.path("logbook/none-1");
    let body = json!({ "done": [] });
    let (status, error) = s.service.call(Method::PUT, &nowhere, Some(body)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(error["error"]["code"], "unknown_batch");
    let long = json!({ "done": ["a".repeat(501)] });
    let (status, _) = s.service.call(Method::PUT, &path, Some(long)).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    s.service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_spent_budget_is_said_and_the_entry_is_there() {
    let env = Env::no_repo();
    let s = start(&env, true).await;
    s.no_budget().await;
    let batch = s.first_batch().await;
    let logbook = s.logbook().await;
    assert_eq!(logbook["note_unavailable"], "budget", "{logbook}");
    let redo = s.path(&format!("logbook/{batch}/redo"));
    s.unavailable(&redo, json!({}), "budget").await;
    s.unavailable("/concierge/since", json!({}), "budget").await;
    let text = json!({ "text": "a, b" });
    s.unavailable(&s.path("points/split"), text, "budget").await;
    s.unavailable(&s.path("pull-request-text"), json!({}), "budget")
        .await;
    assert_eq!(s.puppets.count(JOB), 0);
    s.service.shutdown();
}

/// The task comes from outside, as an import would say it.
fn make_external(folder: &std::path::Path) -> usize {
    let mut changed = 0;
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            changed += make_external(&path);
        } else if path.extension().is_some_and(|e| e == "jsonl") {
            let text = std::fs::read_to_string(&path).unwrap();
            let new = text.replace("\"external_content\":false", "\"external_content\":true");
            if new != text {
                std::fs::write(&path, new).unwrap();
                changed += 1;
            }
        }
    }
    changed
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_text_from_outside_never_goes_to_a_small_job() {
    let env = Env::no_repo();
    let mut s = start(&env, true).await;
    s.lead.writes("src/cache.rs");
    s.still(0).await;
    s.service.crash();
    assert!(make_external(env.layout.root()) > 0);
    s.service = Running::start(config(&env, &s.puppets));

    let batch = s.still(1).await[0]["batch"].as_str().unwrap().to_owned();
    assert_eq!(s.logbook().await["note_unavailable"], "external_content");
    let redo = s.path(&format!("logbook/{batch}/redo"));
    s.unavailable(&redo, json!({ "force": true }), "external_content")
        .await;
    let text = json!({ "text": "a, b" });
    s.unavailable(&s.path("points/split"), text, "external_content")
        .await;
    s.unavailable(&s.path("pull-request-text"), json!({}), "external_content")
        .await;
    let since = json!({ "since": "2020-01-01T00:00:00Z" });
    let found = s.service.post("/concierge/since", since).await;
    assert_eq!(found["lines"], json!([]), "{found}");
    assert_eq!(found["left_out"], 1);
    assert_eq!(s.puppets.count(JOB), 0);
    s.service.shutdown();
}

// ---------------------------------------------------------------------------
// The other small jobs
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn what_happened_is_told_once_for_the_same_facts() {
    let env = Env::no_repo();
    let s = start(&env, true).await;
    s.first_batch().await;
    let job = s.puppets.wait(JOB, 0).await;
    job.answers(&note("14 pages changed."));
    s.noted(0).await;
    let since = json!({ "since": "2020-01-01T00:00:00Z" });
    let answer = json!({ "sentences": ["14 pages are faster.", "77 pages are red."] }).to_string();
    let (status, found) = s.asks(1, "/concierge/since", since.clone(), &answer).await;
    assert_eq!(status, StatusCode::OK, "{found}");
    assert_eq!(found["lines"], json!(["14 pages are faster."]));
    assert_eq!(found["tasks"], json!([s.task]));
    let again = s.service.post("/concierge/since", since).await;
    assert_eq!(again["lines"], found["lines"]);
    assert_eq!(s.puppets.count(JOB), 2);
    // Nothing moved since a time to come: no job.
    let later = json!({ "since": "2100-01-01T00:00:00Z" });
    let found = s.service.post("/concierge/since", later).await;
    assert_eq!(found["lines"], json!([]));
    assert_eq!(s.puppets.count(JOB), 2);
    s.service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_versions_are_explained_and_kept() {
    let env = Env::no_repo();
    let s = start(&env, true).await;
    let publish = |content: &str, based_on: u32| {
        json!({
            "name": "plan", "kind": "plan", "title": "Plan", "summary": "The plan.",
            "content": content, "based_on": based_on,
        })
    };
    let mut first = publish("One\nTwo\n", 0);
    first.as_object_mut().unwrap().remove("based_on");
    s.lead.ok("publish_document", first).await;
    s.lead
        .ok("publish_document", publish("One\nThree\n", 1))
        .await;
    let path = s.path("documents/plan/explain");
    let body = json!({ "from": 1, "to": 2 });
    let answer = json!({ "sentence": "The second step changed." }).to_string();
    let (status, found) = s.asks(0, &path, body.clone(), &answer).await;
    assert_eq!(status, StatusCode::OK, "{found}");
    assert_eq!(found["text"], "The second step changed.");
    let prompt = s.puppets.wait(JOB, 0).await.prompts().remove(0);
    assert!(
        prompt.contains("Three") && !prompt.contains("One"),
        "{prompt}"
    );
    // From memory, even without a budget.
    s.no_budget().await;
    assert_eq!(s.service.post(&path, body).await["text"], found["text"]);
    let same = json!({ "from": 2, "to": 2 });
    assert_eq!(s.service.post(&path, same).await["text"], Value::Null);
    let missing = json!({ "from": 1, "to": 9 });
    let (status, _) = s.service.call(Method::POST, &path, Some(missing)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(s.puppets.count(JOB), 1);
    s.service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_text_is_cut_into_points_without_creating_them() {
    let env = Env::no_repo();
    let s = start(&env, true).await;
    let path = s.path("points/split");
    let answer = json!({ "points": ["Fix the logo", "Slow search"] }).to_string();
    let text = json!({ "text": "Fix the logo, and the search is slow. Slow search is bad." });
    let (status, found) = s.asks(0, &path, text, &answer).await;
    assert_eq!(status, StatusCode::OK, "{found}");
    let points = found["points"].as_array().unwrap();
    assert!(points.contains(&json!("Fix the logo")), "{found}");
    let task = s.service.get(&format!("/tasks/{}", s.task)).await;
    assert!(!task["points"].to_string().contains("logo"), "{task}");
    let long = json!({ "text": "a ".repeat(8_000) });
    let (status, error) = s.service.call(Method::POST, &path, Some(long)).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(error["error"]["code"], "text_too_long", "{error}");
    s.service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pull_request_is_written_from_the_logbook() {
    let env = Env::no_repo();
    let s = start(&env, true).await;
    let path = s.path("pull-request-text");
    let (status, error) = s.service.call(Method::POST, &path, Some(json!({}))).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(error["error"]["code"], "empty_logbook", "{error}");
    s.first_batch().await;
    let job = s.puppets.wait(JOB, 0).await;
    job.answers(&note("14 pages changed."));
    s.noted(0).await;
    let answer = json!({
        "title": "Put the pages in a cache", "changes": ["14 pages changed."], "left": [],
    });
    let (status, text) = s.asks(1, &path, json!({}), &answer.to_string()).await;
    assert_eq!(status, StatusCode::OK, "{text}");
    assert_eq!(text["title"], "Put the pages in a cache");
    let body = text["body"].as_str().unwrap();
    assert!(body.contains("14 pages changed."), "{body}");
    s.service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pull_request_is_kept_by_language_and_written_again_when_asked() {
    let env = Env::no_repo();
    let s = start(&env, true).await;
    let path = s.path("pull-request-text");
    s.first_batch().await;
    let job = s.puppets.wait(JOB, 0).await;
    job.answers(&note("14 pages changed."));
    s.noted(0).await;
    let answer = |title: &str| {
        json!({ "title": title, "changes": ["14 pages changed."], "left": [] }).to_string()
    };
    let french = json!({ "language": "fr" });
    let english = json!({ "language": "en", "again": false });
    let (_, text) = s.asks(1, &path, french.clone(), &answer("Un cache")).await;
    assert_eq!(text["title"], "Un cache", "{text}");
    let (_, text) = s.asks(2, &path, english.clone(), &answer("A cache")).await;
    assert_eq!(text["title"], "A cache", "{text}");
    let kept = async |body: &Value| s.service.post(&path, body.clone()).await["title"].clone();
    assert_eq!(kept(&french).await, "Un cache");
    assert_eq!(s.puppets.count(JOB), 3);

    // Again: a new job, whose text takes the place of the first in its language only.
    let again = json!({ "language": "fr", "again": true });
    let (status, text) = s
        .asks(3, &path, again.clone(), &answer("Le cache des pages"))
        .await;
    assert_eq!(status, StatusCode::OK, "{text}");
    assert_eq!(kept(&french).await, "Le cache des pages");
    assert_eq!(kept(&english).await, "A cache");

    // An answer that cannot be used, then no budget: the text already there stays.
    let (status, error) = s.asks(4, &path, again.clone(), "Sorry.").await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(error["error"]["reason"], "unusable_answer", "{error}");
    assert_eq!(kept(&french).await, "Le cache des pages");
    s.no_budget().await;
    s.unavailable(&path, again, "budget").await;
    assert_eq!(kept(&french).await, "Le cache des pages");
    assert_eq!(s.puppets.count(JOB), 5);
    let other = json!({ "language": "xx" });
    let (status, _) = s.service.call(Method::POST, &path, Some(other)).await;
    assert!(status.is_client_error(), "{status}");
    s.service.shutdown();
}
