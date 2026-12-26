//! A team started from a plan: HoneyPot creates its agents, the human decides when one of them
//! fails, and two versions of a file become one.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use crate::common::*;
use honeypot_config::resolve::{ResolvedSeat, ResolvedStep};
use honeypot_core::projection::PendingKind;
use honeypot_core::{
    AgentRunStatus, ExecutionEvent, ExecutionId, ExecutionState, ExecutionStatus, HarnessKind,
    HumanAnswer, HumanRequestKind, MailOutcome, PermissionDecision, RequestId, RunsOn, TeamChoice,
    VersionChoice,
};
use honeypot_engine::{
    Engine, EngineConfig, EngineError, ExecutionHandle, HarnessRegistry, StartRequest, TaskSpec,
    WorkspaceMode,
};

const TEAM: &str = "
name: team
steps:
  - id: build
    type: supervised
    supervisor: lead
    allowed_agents: [screen, service, words]
    max_agents: 3
";

/// The same, whose work a human reads.
const READ: &str = "
name: read
steps:
  - id: build
    type: supervised
    supervisor: lead
    allowed_agents: [screen, service, words]
    max_agents: 3
  - id: review
    type: human_gate
    kind: review
    on_reject: { goto: build }
";

/// Sleeps, then merges the three copies and ends the step.
pub(crate) const LEAD: &str = r#"
turns:
  - events: [{ type: message, text: "They are at work." }]
  - events:
      - { type: tool_call, id: i1, name: integrate_worktree, input: { name: screen } }
      - { type: tool_call, id: i2, name: integrate_worktree, input: { name: service } }
      - { type: tool_call, id: i3, name: integrate_worktree, input: { name: words } }
      - { type: tool_call, id: c1, name: complete_step, input: { summary: "United." } }
"#;

/// The same, where only the first and the last copies are merged.
pub(crate) const LEAD_OF_TWO: &str = r#"
turns:
  - events: [{ type: message, text: "They are at work." }]
  - events:
      - { type: tool_call, id: i1, name: integrate_worktree, input: { name: screen } }
      - { type: tool_call, id: i3, name: integrate_worktree, input: { name: words } }
      - { type: tool_call, id: c1, name: complete_step, input: { summary: "United." } }
"#;

pub(crate) const FAILS: &str = r#"
turns:
  - events:
      - { type: message, text: "I start." }
      - { type: error, message: "The test database does not answer" }
"#;

/// Changes `file`, waits for a permission, reads its messages, hands its work back.
pub(crate) fn worker(file: &str) -> String {
    format!(
        r#"
turns:
  - events:
      - {{ type: tool_call, id: e1, name: Write, input: {{ file_path: "{file}", content: x }} }}
      - {{ type: tool_result, id: e1, output: ok }}
      - {{ type: permission_requested, request_id: p1, tool: Bash, input: {{ command: "npm test" }} }}
      - {{ type: tool_call, id: m1, name: read_messages, input: {{}} }}
      - {{ type: tool_call, id: s1, name: submit_result, input: {{ done: ["Wrote {file}."], risks: ["Read it again."] }} }}
      - {{ type: message, text: "The long story of {file}." }}
  - events: [{{ type: message, text: "Noted." }}]
"#
    )
}

pub(crate) fn fixture(lead: &str, service: &str) -> Fixture {
    let agents = [("lead", ""), ("screen", ""), ("service", ""), ("words", "")];
    let f = Fixture::new(&agents, &[("team", TEAM), ("read", READ)], None);
    f.router.script("lead", lead);
    f.router.script("screen", &worker("screen.txt"));
    // Without one, its session does not even start.
    if !service.is_empty() {
        f.router.script("service", service);
    }
    f.router.script("words", &worker("words.txt"));
    f
}

pub(crate) fn seat(name: &str) -> ResolvedSeat {
    ResolvedSeat {
        key: name.to_owned(),
        label: format!("The {name}"),
        profile: name.to_owned(),
        prompt: format!("Do the part {name}."),
        items: Vec::new(),
        runs_on: RunsOn {
            model: Some(format!("model-of-{name}")),
            ..RunsOn::default()
        },
    }
}

pub(crate) fn start(f: &Fixture) -> ExecutionHandle {
    start_recipe(f, "team")
}

fn start_recipe(f: &Fixture, recipe: &str) -> ExecutionHandle {
    start_seats(f, recipe, ["screen", "service", "words"].map(seat).to_vec())
}

pub(crate) fn start_seats(f: &Fixture, recipe: &str, seats: Vec<ResolvedSeat>) -> ExecutionHandle {
    let mut resolved = f.resolve(recipe);
    let ResolvedStep::Supervised(step) = &mut resolved.root.steps[0] else {
        panic!("a supervised step");
    };
    step.seats = seats;
    let task = TaskSpec::new("Add a greeting");
    f.engine
        .start(StartRequest {
            folder: f.task_folder(&task),
            task,
            resolved,
            mode: WorkspaceMode::Worktree,
            repos: None,
            start_from: Vec::new(),
            commits: Default::default(),
        })
        .unwrap()
}

pub(crate) async fn soon<T>(what: &str, f: impl Fn() -> Option<T>) -> T {
    for _ in 0..6000 {
        if let Some(found) = f() {
            return found;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("never: {what}");
}

/// The permission `agent` waits for.
pub(crate) async fn blocked(h: &ExecutionHandle, agent: &str) -> RequestId {
    soon(&format!("{agent} asks"), || {
        let state = h.state();
        let mut pending = state.pending.iter();
        pending.find_map(|(id, p)| match &p.kind {
            PendingKind::Permission { agent: by, .. } if by == agent => Some(id.clone()),
            _ => None,
        })
    })
    .await
}

/// What `agent` asks the human.
pub(crate) async fn asked(
    h: &ExecutionHandle,
    agent: &str,
) -> (RequestId, HumanRequestKind, String) {
    soon(&format!("{agent} asks the human"), || {
        let state = h.state();
        let mut pending = state.pending.iter();
        pending.find_map(|(id, p)| match &p.kind {
            PendingKind::Human {
                agent: Some(by),
                kind,
                prompt,
                ..
            } if by == agent => Some((id.clone(), *kind, prompt.clone())),
            _ => None,
        })
    })
    .await
}

pub(crate) async fn is(h: &ExecutionHandle, agent: &str, status: AgentRunStatus) {
    soon(&format!("{agent} is {status:?}"), || {
        let state = h.state();
        let found = state.agents.get(agent)?;
        (found.status == status).then_some(())
    })
    .await;
}

pub(crate) fn copy(f: &Fixture, id: &ExecutionId, name: &str) -> PathBuf {
    f.folder_of(id).worktree(name).join("app")
}

pub(crate) fn commit(dir: &Path, file: &str, text: &str) {
    std::fs::write(dir.join(file), text).unwrap();
    git(dir, &["add", "-A"]);
    git(dir, &["commit", "-q", "-m", file]);
}

pub(crate) fn read(dir: &Path, file: &str) -> String {
    let text = std::fs::read_to_string(dir.join(file)).unwrap_or_default();
    text.replace("\r\n", "\n")
}

/// `agent` writes `file` in its copy, commits it and finishes.
pub(crate) async fn does(
    f: &Fixture,
    e: &Engine,
    h: &ExecutionHandle,
    agent: &str,
    file: &str,
    text: &str,
) {
    let request = blocked(h, agent).await;
    let name = agent.split('-').next().unwrap();
    commit(&copy(f, h.id(), name), file, text);
    e.answer_permission(h.id(), &request, PermissionDecision::AllowOnce)
        .unwrap();
    is(h, agent, AgentRunStatus::Succeeded).await;
}

pub(crate) fn choice_of(state: &ExecutionState, agent: &str) -> Option<TeamChoice> {
    state.team.down.get(agent).and_then(|d| d.choice)
}

/// What the supervisor was told, all at once.
pub(crate) fn told(f: &Fixture, agent: &str) -> String {
    let sessions = f.router.sessions_of(agent);
    let prompts = sessions.iter().flat_map(|s| s.prompts.clone());
    prompts.collect::<Vec<_>>().join("\n---\n")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn honeypot_creates_the_agents_and_their_supervisor_reads_short_reports() {
    let f = fixture(LEAD, &worker("service.txt"));
    let h = start(&f);
    let id = h.id().clone();
    for (agent, file) in [
        ("screen-2", "screen.txt"),
        ("service-3", "service.txt"),
        ("words-4", "words.txt"),
    ] {
        does(&f, &f.engine, &h, agent, file, "x\n").await;
    }
    let state = finish(h).await;
    assert_finished(&state, ExecutionStatus::Succeeded);
    assert_eq!(state.agents.len(), 4);
    let screen = &f.router.sessions_of("screen")[0];
    assert_eq!(screen.spec.model.as_deref(), Some("model-of-screen"));
    assert!(screen.prompts[0].contains("Do the part screen."));
    let main = f.worktree(&id);
    for file in ["screen.txt", "service.txt", "words.txt"] {
        assert_eq!(read(&main, file), "x\n", "{file}");
    }
    // What was said and what was seen, and not the whole story.
    let lead = told(&f, "lead");
    assert!(lead.contains("Wrote service.txt."), "{lead}");
    assert!(lead.contains("Read it again."), "{lead}");
    assert!(
        lead.contains("Files HoneyPot saw it change: service.txt"),
        "{lead}"
    );
    assert!(!lead.contains("The long story"), "{lead}");
    let hand_back = &state.team.hand_backs["words-4"].hand_back;
    assert_eq!(hand_back.files, ["words.txt"]);
    assert_eq!(f.replay(&id), state);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn work_sent_back_is_corrected_by_one_agent() {
    let f = fixture(LEAD, &worker("service.txt"));
    f.router.script(
        "lead",
        r#"
turns:
  - events:
      - { type: tool_call, id: c2, name: complete_step, input: { summary: "Corrected." } }
"#,
    );
    let mut rx = f.engine.subscribe();
    let h = start_recipe(&f, "read");
    let id = h.id().clone();
    for (agent, file) in [
        ("screen-2", "screen.txt"),
        ("service-3", "service.txt"),
        ("words-4", "words.txt"),
    ] {
        does(&f, &f.engine, &h, agent, file, "x\n").await;
    }
    let (request, _, step) = next_human(&mut rx, &id).await;
    assert_eq!(step, "review");
    let feedback = "Say hello twice".into();
    f.engine
        .answer_human(&id, &request, HumanAnswer::Reject { feedback })
        .unwrap();
    let (request, _, _) = next_human(&mut rx, &id).await;
    f.engine
        .answer_human(&id, &request, crate::engine::approve())
        .unwrap();
    let state = finish(h).await;
    assert_finished(&state, ExecutionStatus::Succeeded);
    let names: Vec<&str> = state.agents.keys().map(String::as_str).collect();
    assert_eq!(names.len(), 5, "the team is not created again: {names:?}");
}

/// Starts a team whose second agent fails, the two others being over.
pub(crate) async fn service_fails(f: &Fixture) -> (ExecutionHandle, RequestId) {
    let h = start(f);
    let (request, kind, prompt) = asked(&h, "service-3").await;
    assert_eq!(kind, HumanRequestKind::StepFailure);
    assert!(
        prompt.contains("The test database does not answer"),
        "{prompt}"
    );
    assert!(prompt.contains("The service"), "{prompt}");
    // The others go on meanwhile, and nobody wakes the supervisor for that.
    does(f, &f.engine, &h, "screen-2", "screen.txt", "x\n").await;
    does(f, &f.engine, &h, "words-4", "words.txt", "x\n").await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(f.router.sessions_of("lead")[0].prompts.len(), 1);
    assert!(h.state().team.is_down("service-3"));
    (h, request)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_team_goes_on_without_the_agent_that_failed() {
    let f = fixture(LEAD_OF_TWO, FAILS);
    let (h, request) = service_fails(&f).await;
    let id = h.id().clone();
    let copy = copy(&f, &id, "service");
    commit(&copy, "half.txt", "half\n");
    f.engine
        .answer_human(&id, &request, HumanAnswer::Skip)
        .unwrap();
    let state = finish(h).await;
    assert_finished(&state, ExecutionStatus::Succeeded);
    assert_eq!(choice_of(&state, "service-3"), Some(TeamChoice::WithoutIt));
    assert_eq!(state.agents["service-3"].status, AgentRunStatus::Failed);
    assert!(told(&f, "lead").contains("go on without it"));
    let main = f.worktree(&id);
    assert_eq!(read(&main, "words.txt"), "x\n");
    // What it wrote stays in its copy.
    assert!(!main.join("half.txt").exists());
    assert_eq!(read(&copy, "half.txt"), "half\n");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_supervisor_takes_over_the_agent_that_failed() {
    let f = fixture(LEAD_OF_TWO, FAILS);
    let (h, request) = service_fails(&f).await;
    let answer = HumanAnswer::Reply { text: "you".into() };
    f.engine.answer_human(h.id(), &request, answer).unwrap();
    let state = finish(h).await;
    assert_finished(&state, ExecutionStatus::Succeeded);
    let choice = choice_of(&state, "service-3");
    assert_eq!(choice, Some(TeamChoice::LetSupervisor));
    assert!(told(&f, "lead").contains("leaves it to you"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_agent_that_failed_starts_again() {
    let f = fixture(LEAD, FAILS);
    f.router.script("service", &worker("service.txt"));
    let (h, request) = service_fails(&f).await;
    let id = h.id().clone();
    f.engine
        .answer_human(&id, &request, HumanAnswer::Retry)
        .unwrap();
    does(&f, &f.engine, &h, "service-3", "service.txt", "x\n").await;
    let state = finish(h).await;
    assert_finished(&state, ExecutionStatus::Succeeded);
    assert_eq!(state.agents.len(), 4, "the same agent goes on");
    assert_eq!(choice_of(&state, "service-3"), Some(TeamChoice::Restart));
    let service = told(&f, "service");
    assert!(service.contains("The human asks you to go on"), "{service}");
    assert_eq!(read(&f.worktree(&id), "service.txt"), "x\n");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_agents_on_one_file_are_told_once() {
    let f = fixture(LEAD, &worker("screen.txt"));
    let h = start(&f);
    let id = h.id().clone();
    let shared = soon("the file is seen", || {
        h.state().team.shared.first().cloned()
    })
    .await;
    assert_eq!(shared.path, "screen.txt");
    assert_eq!(shared.agents, ["screen-2", "service-3"]);
    assert!(!shared.same_copy);
    // Different lines of the same new file cannot be united by Git: the same text can.
    does(&f, &f.engine, &h, "screen-2", "screen.txt", "x\n").await;
    does(&f, &f.engine, &h, "service-3", "screen.txt", "x\n").await;
    does(&f, &f.engine, &h, "words-4", "words.txt", "x\n").await;
    let state = finish(h).await;
    assert_finished(&state, ExecutionStatus::Succeeded);
    assert_eq!(state.team.shared.len(), 1);
    assert!(state.is_united(&state.team.shared[0]));
    let sent: Vec<_> = f
        .journal(&id)
        .into_iter()
        .filter_map(|e| match e.event {
            ExecutionEvent::AgentMailSent(mail) => Some(mail),
            _ => None,
        })
        .collect();
    assert_eq!(sent.len(), 2, "{sent:?}");
    for (to, other) in [("screen-2", "The service"), ("service-3", "The screen")] {
        let mail = sent.iter().find(|m| m.to == to).expect(to);
        assert!(mail.text.contains(other), "{mail:?}");
    }
    let lost = f.journal(&id).into_iter().any(|e| {
        matches!(
            e.event,
            ExecutionEvent::AgentMailSettled {
                outcome: MailOutcome::Undelivered,
                ..
            }
        )
    });
    assert!(!lost, "both read it");
}

/// Merges, asks the human about the second copy, and ends the step.
pub(crate) const LEAD_ASKS: &str = r#"
turns:
  - events: [{ type: message, text: "They are at work." }]
  - events:
      - { type: tool_call, id: i1, name: integrate_worktree, input: { name: screen } }
      - { type: tool_call, id: i2, name: integrate_worktree, input: { name: service } }
      - { type: tool_call, id: i3, name: integrate_worktree, input: { name: service } }
      - { type: tool_call, id: i4, name: integrate_worktree, input: { name: words } }
      - { type: tool_call, id: c1, name: complete_step, input: { summary: "United." } }
"#;

/// The run, once the human must choose between two versions of `screen.txt`.
pub(crate) async fn two_versions(f: &Fixture) -> (ExecutionHandle, RequestId) {
    let h = start(f);
    does(f, &f.engine, &h, "screen-2", "screen.txt", "one\n").await;
    does(f, &f.engine, &h, "service-3", "screen.txt", "two\n").await;
    does(f, &f.engine, &h, "words-4", "words.txt", "x\n").await;
    let (request, kind, prompt) = asked(&h, "lead-1").await;
    assert_eq!(kind, HumanRequestKind::AskHuman);
    assert!(prompt.contains("screen.txt"), "{prompt}");
    let state = h.state();
    let found = &state.team.versions[0].versions;
    assert_eq!(found.request, request);
    assert_eq!(found.left.agent.as_deref(), Some("screen-2"));
    assert_eq!(found.right.agent.as_deref(), Some("service-3"));
    assert_eq!((&*found.path, &*found.worktree), ("screen.txt", "service"));
    (h, request)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_human_chooses_a_version_and_the_merge_goes_on() {
    for (choice, kept) in [
        (VersionChoice::Left, "one\n"),
        (VersionChoice::Right, "two\n"),
    ] {
        let f = fixture(LEAD_ASKS, &worker("screen.txt"));
        let (h, request) = two_versions(&f).await;
        let id = h.id().clone();
        // The first time, the supervisor was told to unite them itself.
        assert_eq!(h.state().team.versions.len(), 1);
        f.engine
            .choose_version(&id, &request, choice.clone(), None)
            .unwrap();
        let twice = f.engine.choose_version(&id, &request, choice.clone(), None);
        assert!(matches!(twice, Err(EngineError::UnknownRequest(_))));
        let state = finish(h).await;
        assert_finished(&state, ExecutionStatus::Succeeded);
        assert_eq!(state.team.versions[0].choice, Some(choice));
        assert_eq!(read(&f.worktree(&id), "screen.txt"), kept);
        // The other version stays in the history of its copy.
        let right = &state.team.versions[0].versions.right.rev;
        let other = git(&f.repo, &["show", &format!("{right}:screen.txt")]);
        assert_eq!(other, "two\n");
        assert_eq!(f.replay(&id), state);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_human_says_what_to_keep_and_the_supervisor_unites() {
    let f = fixture(LEAD_ASKS, &worker("screen.txt"));
    let (h, request) = two_versions(&f).await;
    let id = h.id().clone();
    let said = VersionChoice::Say {
        text: "Keep both lines".into(),
    };
    f.engine
        .choose_version(&id, &request, said.clone(), None)
        .unwrap();
    let state = finish(h).await;
    assert_eq!(state.team.versions[0].choice, Some(said));
    // The fake supervisor does nothing of it: nothing was chosen in its place.
    assert_eq!(read(&f.worktree(&id), "screen.txt"), "one\n");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_supervisor_that_stopped_starts_again() {
    let f = fixture(FAILS, &worker("service.txt"));
    f.router.script("lead", LEAD);
    let h = start(&f);
    let id = h.id().clone();
    let (request, kind, _) = asked(&h, "lead-1").await;
    assert_eq!(kind, HumanRequestKind::StepFailure);
    // Its agents go on without it.
    does(&f, &f.engine, &h, "screen-2", "screen.txt", "x\n").await;
    f.engine
        .answer_human(&id, &request, HumanAnswer::Retry)
        .unwrap();
    does(&f, &f.engine, &h, "service-3", "service.txt", "x\n").await;
    does(&f, &f.engine, &h, "words-4", "words.txt", "x\n").await;
    let state = finish(h).await;
    assert_finished(&state, ExecutionStatus::Succeeded);
    assert_eq!(state.agents.len(), 4);
    assert_eq!(choice_of(&state, "lead-1"), Some(TeamChoice::Restart));
    assert!(told(&f, "lead").contains("Your agents:"));
    assert_eq!(read(&f.worktree(&id), "service.txt"), "x\n");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn without_a_supervisor_honeypot_unites_and_the_human_settles_the_rest() {
    let f = fixture(FAILS, &worker("screen.txt"));
    let h = start(&f);
    let id = h.id().clone();
    let (request, _, _) = asked(&h, "lead-1").await;
    f.engine
        .answer_human(&id, &request, HumanAnswer::Skip)
        .unwrap();
    // It waits for the agents before it unites anything.
    does(&f, &f.engine, &h, "screen-2", "screen.txt", "one\n").await;
    does(&f, &f.engine, &h, "words-4", "words.txt", "x\n").await;
    assert!(h.state().team.versions.is_empty());
    does(&f, &f.engine, &h, "service-3", "screen.txt", "two\n").await;
    let (request, _, _) = asked(&h, "lead-1").await;
    assert!(h.state().team.versions[0].versions.alone);
    // Nobody is there to do as they say.
    let say = VersionChoice::Say {
        text: "Keep both".into(),
    };
    let refused = f.engine.choose_version(&id, &request, say, None);
    assert!(matches!(refused, Err(EngineError::Invalid(_))));
    let words = HumanAnswer::Reply {
        text: "Keep both".into(),
    };
    let refused = f.engine.answer_human(&id, &request, words);
    assert!(matches!(refused, Err(EngineError::Invalid(_))));
    // The human united them in the editor.
    let main = f.worktree(&id);
    std::fs::write(f.tmp.path().join("united"), "one\ntwo\n").unwrap();
    let file = f.tmp.path().join("united");
    let blob = git(&main, &["hash-object", "-w", file.to_str().unwrap()]);
    let united = VersionChoice::United {
        blob: blob.trim().to_owned(),
    };
    f.engine
        .choose_version(&id, &request, united, None)
        .unwrap();
    let state = finish(h).await;
    assert_finished(&state, ExecutionStatus::Succeeded);
    assert_eq!(choice_of(&state, "lead-1"), Some(TeamChoice::WithoutIt));
    assert_eq!(read(&main, "screen.txt"), "one\ntwo\n");
    assert_eq!(read(&main, "words.txt"), "x\n");
    assert_eq!(f.router.sessions_of("lead").len(), 1, "no agent resumes");
}

/// Stops the service and starts another one, where the run goes on.
pub(crate) async fn restarted(f: &Fixture, h: ExecutionHandle) -> (Engine, ExecutionHandle) {
    let id = h.id().clone();
    f.engine.shut_down().await;
    drop(h);
    goes_on(f, &id)
}

/// Another service starts, and the run `id` goes on there.
pub(crate) fn goes_on(f: &Fixture, id: &ExecutionId) -> (Engine, ExecutionHandle) {
    let mut harnesses = HarnessRegistry::new();
    harnesses.register_bridged(HarnessKind::Fake, Arc::new(f.router.clone()));
    let engine = Engine::new(EngineConfig::new(f.layout.clone(), harnesses));
    let folder = f.folder_of(id);
    engine.recover_interrupted(&folder).unwrap();
    let task = TaskSpec::new("Add a greeting");
    let h = engine
        .resume_interrupted(&f.project(), id, &folder, task)
        .unwrap();
    (engine, h)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_restart_of_the_service_keeps_the_team_and_its_questions() {
    // The supervisor ends its first turn again when it comes back, then merges.
    let f = fixture(LEAD_OF_TWO, FAILS);
    let h = start(&f);
    let (before, _, _) = asked(&h, "service-3").await;
    does(&f, &f.engine, &h, "screen-2", "screen.txt", "x\n").await;
    blocked(&h, "words-4").await;
    is(&h, "lead-1", AgentRunStatus::Asleep).await;

    let (engine, h) = restarted(&f, h).await;
    let id = h.id().clone();
    let (request, kind, _) = asked(&h, "service-3").await;
    assert_ne!(request, before, "asked again");
    assert_eq!(kind, HumanRequestKind::StepFailure);
    does(&f, &engine, &h, "words-4", "words.txt", "x\n").await;
    let state = h.state();
    assert_eq!(state.agents.len(), 4, "nobody is created twice");
    assert_eq!(state.team.down.len(), 1);
    assert_eq!(f.router.sessions_of("service").len(), 1, "it does not run");
    engine
        .answer_human(&id, &request, HumanAnswer::Skip)
        .unwrap();
    let state = finish(h).await;
    assert_finished(&state, ExecutionStatus::Succeeded);
    assert_eq!(choice_of(&state, "service-3"), Some(TeamChoice::WithoutIt));
    assert_eq!(read(&f.worktree(&id), "words.txt"), "x\n");
    assert_eq!(f.replay(&id), state);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_restart_of_the_service_does_not_wake_a_supervisor_the_human_left() {
    let f = fixture(FAILS, &worker("service.txt"));
    let h = start(&f);
    let (request, _, _) = asked(&h, "lead-1").await;
    f.engine
        .answer_human(h.id(), &request, HumanAnswer::Skip)
        .unwrap();
    does(&f, &f.engine, &h, "screen-2", "screen.txt", "x\n").await;
    blocked(&h, "service-3").await;
    blocked(&h, "words-4").await;

    let (engine, h) = restarted(&f, h).await;
    let id = h.id().clone();
    does(&f, &engine, &h, "service-3", "service.txt", "x\n").await;
    does(&f, &engine, &h, "words-4", "words.txt", "x\n").await;
    let state = finish(h).await;
    assert_finished(&state, ExecutionStatus::Succeeded);
    assert_eq!(f.router.sessions_of("lead").len(), 1);
    let main = f.worktree(&id);
    for file in ["screen.txt", "service.txt", "words.txt"] {
        assert_eq!(read(&main, file), "x\n", "{file}");
    }
}
