//! What the human decides for a team started from a plan: each choice is taken once, means what
//! its button says, and is about what they see.

use std::sync::Barrier;
use std::time::Duration;

use crate::common::*;
use crate::planned_team::*;
use honeypot_core::{
    AgentRunStatus, ExecutionEvent, ExecutionStatus, HumanAnswer, HumanRequestKind,
    PermissionDecision, TeamChoice, TeamEvent, VersionChoice,
};
use honeypot_engine::{EngineError, TaskSpec};
use honeypot_git::Repo;

fn reply(text: &str) -> HumanAnswer {
    HumanAnswer::Reply { text: text.into() }
}

/// Clicks that arrive together: one is taken, and it is the one the journal keeps.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn of_two_choices_at_once_only_one_is_taken() {
    let f = fixture(LEAD_ASKS, &worker("screen.txt"));
    let (h, request) = two_versions(&f).await;
    let id = h.id().clone();
    let together = Barrier::new(9);
    let taken: Vec<VersionChoice> = std::thread::scope(|scope| {
        let clicks: Vec<_> = (0..8)
            .map(|i| {
                let choice = match i % 2 {
                    0 => VersionChoice::Left,
                    _ => VersionChoice::Right,
                };
                let (f, id, request, together) = (&f, &id, &request, &together);
                scope.spawn(move || {
                    together.wait();
                    let done = f.engine.choose_version(id, request, choice.clone(), None);
                    done.is_ok().then_some(choice)
                })
            })
            .collect();
        // They all wait for the journal, and look at it one after the other.
        f.engine.read_state(&id, |_| {
            together.wait();
            std::thread::sleep(Duration::from_millis(300));
        });
        clicks
            .into_iter()
            .filter_map(|c| c.join().unwrap())
            .collect()
    });
    assert_eq!(taken.len(), 1, "{taken:?}");
    let state = finish(h).await;
    let journaled: Vec<VersionChoice> = f
        .journal(&id)
        .into_iter()
        .filter_map(|e| match e.event {
            ExecutionEvent::Team(TeamEvent::VersionChosen { choice, .. }) => Some(choice),
            _ => None,
        })
        .collect();
    assert_eq!(journaled, taken);
    assert_eq!(state.team.versions[0].choice.as_ref(), taken.first());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn stopping_the_run_from_the_question_about_an_agent_stops_it() {
    for answer in [
        HumanAnswer::Abort,
        HumanAnswer::Reject {
            feedback: "No".into(),
        },
    ] {
        let f = fixture(LEAD_OF_TWO, FAILS);
        let h = start(&f);
        let (request, _, _) = asked(&h, "service-3").await;
        blocked(&h, "words-4").await;
        f.engine.answer_human(h.id(), &request, answer).unwrap();
        let state = finish(h).await;
        assert_finished(&state, ExecutionStatus::Cancelled);
        assert_eq!(choice_of(&state, "service-3"), None);
        assert!(state.pending.is_empty(), "{:?}", state.pending);
        assert_eq!(f.router.sessions_of("lead")[0].prompts.len(), 1);
    }
}

/// "Leave it to the supervisor" needs a supervisor.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn nothing_is_left_to_a_supervisor_that_is_not_there() {
    let f = fixture(FAILS, FAILS);
    let h = start(&f);
    let id = h.id().clone();
    let (lead, _, _) = asked(&h, "lead-1").await;
    let refused = f.engine.answer_human(&id, &lead, reply("you"));
    assert!(matches!(refused, Err(EngineError::Invalid(_))));
    f.engine
        .answer_human(&id, &lead, HumanAnswer::Skip)
        .unwrap();
    soon("the supervisor is out", || {
        choice_of(&h.state(), "lead-1").map(|_| ())
    })
    .await;
    let (service, _, _) = asked(&h, "service-3").await;
    let refused = f.engine.answer_human(&id, &service, reply("you"));
    assert!(matches!(refused, Err(EngineError::Invalid(_))));
    // Refused is not answered: the question is still there.
    assert!(h.state().pending.contains_key(&service));
    f.engine
        .answer_human(&id, &service, HumanAnswer::Skip)
        .unwrap();
    does(&f, &f.engine, &h, "screen-2", "screen.txt", "x\n").await;
    does(&f, &f.engine, &h, "words-4", "words.txt", "x\n").await;
    let state = finish(h).await;
    assert_finished(&state, ExecutionStatus::Succeeded);
    assert_eq!(choice_of(&state, "service-3"), Some(TeamChoice::WithoutIt));
}

/// A helper of the agent works in the same copy, and finishes. The agent does not.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn work_of_an_agent_left_out_is_not_merged_because_its_helper_finished() {
    const WITH_HELPER: &str = "
name: team
steps:
  - id: build
    type: supervised
    supervisor: lead
    allowed_agents: [screen, service, words, aide]
";
    let agents = ["lead", "screen", "service", "words", "aide"].map(|a| (a, ""));
    let f = Fixture::new(&agents, &[("team", WITH_HELPER)], None);
    f.router.script("lead", FAILS);
    f.router.script("screen", &worker("screen.txt"));
    f.router.script("words", &worker("words.txt"));
    f.router.script(
        "service",
        r#"
turns:
  - events:
      - { type: permission_requested, request_id: p1, tool: Bash, input: { command: "npm test" } }
      - { type: tool_call, id: s1, name: spawn_agent, input: { agent: aide, prompt: "Read the code." } }
      - { type: message, text: "I wait." }
  - events: [{ type: error, message: "The test database does not answer" }]
"#,
    );
    f.router.script(
        "aide",
        "turns: [{ events: [{ type: message, text: Read. }] }]",
    );
    let h = start(&f);
    let id = h.id().clone();
    // The whole team first: the helper comes after it.
    blocked(&h, "words-4").await;
    let request = blocked(&h, "service-3").await;
    f.engine
        .answer_permission(&id, &request, PermissionDecision::AllowOnce)
        .unwrap();
    let (service, _, _) = asked(&h, "service-3").await;
    let state = h.state();
    let aide = state.agents.values().find(|a| a.name == "aide").unwrap();
    assert_eq!(aide.status, AgentRunStatus::Succeeded);
    assert_eq!(aide.worktree, state.agents["service-3"].worktree);
    commit(&copy(&f, &id, "service"), "half.txt", "half\n");
    f.engine
        .answer_human(&id, &service, HumanAnswer::Skip)
        .unwrap();
    let (lead, _, _) = asked(&h, "lead-1").await;
    f.engine
        .answer_human(&id, &lead, HumanAnswer::Skip)
        .unwrap();
    does(&f, &f.engine, &h, "screen-2", "screen.txt", "x\n").await;
    does(&f, &f.engine, &h, "words-4", "words.txt", "x\n").await;
    let state = finish(h).await;
    assert_finished(&state, ExecutionStatus::Succeeded);
    let main = f.worktree(&id);
    assert_eq!(read(&main, "words.txt"), "x\n");
    assert!(!main.join("half.txt").exists(), "nobody finished it");
}

/// The model the plan gave an agent is not one its profile lists: only the plan allows it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_agent_of_the_team_answers_with_its_model_once_the_run_is_over() {
    let f = fixture(LEAD, &worker("service.txt"));
    // For its second session. Its folder is merged and gone by then: it starts a new one.
    f.router.script(
        "screen",
        "turns: [{ events: [{ type: message, text: 'It is there.' }] }]",
    );
    let h = start(&f);
    let id = h.id().clone();
    for (agent, file) in [
        ("screen-2", "screen.txt"),
        ("service-3", "service.txt"),
        ("words-4", "words.txt"),
    ] {
        does(&f, &f.engine, &h, agent, file, "x\n").await;
    }
    assert_finished(&finish(h).await, ExecutionStatus::Succeeded);
    let task = TaskSpec::new("Add a greeting");
    f.engine
        .continue_agent(
            &f.project(),
            &id,
            &f.folder_of(&id),
            task,
            "screen-2",
            "Where is it?".into(),
            false,
        )
        .await
        .unwrap();
    let sessions = soon("the agent answers", || {
        let sessions = f.router.sessions_of("screen");
        (sessions.len() > 1 && !sessions[1].prompts.is_empty()).then_some(sessions)
    })
    .await;
    assert_eq!(sessions[1].spec.model.as_deref(), Some("model-of-screen"));
    soon("the talk ends", || {
        f.engine.open_executions().is_empty().then_some(())
    })
    .await;
}

/// Two agents may have the same short name: the human still tells their versions apart.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_agents_with_the_same_name_give_two_different_choices() {
    let f = fixture(LEAD_ASKS, &worker("screen.txt"));
    let mut seats = ["screen", "service", "words"].map(seat).to_vec();
    seats[0].label = "Forms".into();
    seats[1].label = " Forms ".into();
    let h = start_seats(&f, "team", seats);
    let id = h.id().clone();
    does(&f, &f.engine, &h, "screen-2", "screen.txt", "one\n").await;
    does(&f, &f.engine, &h, "service-3", "screen.txt", "two\n").await;
    does(&f, &f.engine, &h, "words-4", "words.txt", "x\n").await;
    let (request, kind, _) = asked(&h, "lead-1").await;
    assert_eq!(kind, HumanRequestKind::AskHuman);
    let options = f
        .journal(&id)
        .into_iter()
        .find_map(|e| match e.event {
            ExecutionEvent::HumanRequested {
                request: r,
                options,
                ..
            } if r == request => Some(options),
            _ => None,
        })
        .unwrap();
    assert_eq!(options.len(), 2);
    assert_ne!(options[0], options[1]);
    f.engine
        .answer_human(&id, &request, reply(&options[1]))
        .unwrap();
    let state = finish(h).await;
    assert_finished(&state, ExecutionStatus::Succeeded);
    assert_eq!(state.team.versions[0].choice, Some(VersionChoice::Right));
    assert_eq!(read(&f.worktree(&id), "screen.txt"), "two\n");
}

/// One agent moved the file the other one changed: Git stops at the new name, which only one of
/// the two commits has.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_two_versions_of_a_file_one_agent_moved_are_those_git_compares() {
    let f = fixture(LEAD_ASKS, &worker("README.md"));
    let long = |line: &str| format!("a\nb\nc\nd\ne\nf\n{line}\n");
    commit(&f.repo, "README.md", &long("demo"));
    let h = start(&f);
    let id = h.id().clone();
    let screen = blocked(&h, "screen-2").await;
    let dir = copy(&f, &id, "screen");
    git(&dir, &["mv", "README.md", "GUIDE.md"]);
    commit(&dir, "GUIDE.md", &long("one"));
    f.engine
        .answer_permission(&id, &screen, PermissionDecision::AllowOnce)
        .unwrap();
    is(&h, "screen-2", AgentRunStatus::Succeeded).await;
    does(&f, &f.engine, &h, "service-3", "README.md", &long("two")).await;
    does(&f, &f.engine, &h, "words-4", "words.txt", "x\n").await;
    let (request, _, _) = asked(&h, "lead-1").await;
    let found = h.state().team.versions[0].versions.clone();
    assert_eq!(found.path, "GUIDE.md");
    let repo = Repo::open(&f.repo).unwrap();
    let stops = repo.merge_stops(&found.left.rev, &found.right.rev).unwrap();
    let stages = &stops[&found.path];
    for (id, line) in [(&stages.ours, "one"), (&stages.theirs, "two")] {
        let text = repo.read_blob(id.as_deref().unwrap()).unwrap();
        assert_eq!(String::from_utf8_lossy(&text), long(line));
    }
    f.engine
        .choose_version(&id, &request, VersionChoice::Right, None)
        .unwrap();
    let state = finish(h).await;
    assert_finished(&state, ExecutionStatus::Succeeded);
    assert_eq!(state.team.versions.len(), 1, "asked once");
    let main = f.worktree(&id);
    assert_eq!(read(&main, "GUIDE.md"), long("two"));
    assert!(!main.join("README.md").exists());
}
