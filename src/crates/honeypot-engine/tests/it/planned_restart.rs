//! The service stops in the middle of a team started from a plan, between two lines of the
//! journal: what the human decided still holds, and the plan still has its agents.

use crate::common::*;
use crate::planned_team::*;
use honeypot_core::{
    AgentRunStatus, ExecutionEvent, ExecutionStatus, HumanAnswer, HumanRequestKind, TeamChoice,
    TeamEvent,
};
use honeypot_engine::{Engine, ExecutionHandle};

/// Stops the service and starts another one, as if the first had died right after the first
/// event `last` accepts.
async fn died_after(
    f: &Fixture,
    h: ExecutionHandle,
    last: impl Fn(&ExecutionEvent) -> bool,
) -> (Engine, ExecutionHandle) {
    let id = h.id().clone();
    f.engine.shut_down().await;
    drop(h);
    let kept = f.journal(&id).iter().position(|e| last(&e.event)).unwrap() + 1;
    let path = f.journal_path(&id);
    let text = std::fs::read_to_string(&path).unwrap();
    let lines: String = text.split_inclusive('\n').take(kept).collect();
    std::fs::write(&path, lines).unwrap();
    let _ = std::fs::remove_dir_all(f.folder_of(&id).run_snapshots(&id));
    goes_on(f, &id)
}

fn restarts(agent: &'static str) -> impl Fn(&ExecutionEvent) -> bool {
    move |event| {
        matches!(event, ExecutionEvent::Team(TeamEvent::Chosen { agent: a, choice })
            if a == agent && *choice == TeamChoice::Restart)
    }
}

/// Its session never started: the question is all that is left of it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_question_about_an_agent_that_could_not_start_is_asked_again() {
    let f = fixture(LEAD_OF_TWO, "");
    let h = start(&f);
    let (before, kind, _) = asked(&h, "service-3").await;
    assert_eq!(kind, HumanRequestKind::StepFailure);
    does(&f, &f.engine, &h, "screen-2", "screen.txt", "x\n").await;
    blocked(&h, "words-4").await;
    // It could start now, and nobody asked for it.
    f.router.script("service", &worker("service.txt"));

    let (engine, h) = restarted(&f, h).await;
    let id = h.id().clone();
    let (request, kind, _) = asked(&h, "service-3").await;
    assert_ne!(request, before);
    assert_eq!(kind, HumanRequestKind::StepFailure);
    assert!(f.router.sessions_of("service").is_empty());
    engine
        .answer_human(&id, &request, HumanAnswer::Skip)
        .unwrap();
    does(&f, &engine, &h, "words-4", "words.txt", "x\n").await;
    let state = finish(h).await;
    assert_finished(&state, ExecutionStatus::Succeeded);
    assert_eq!(choice_of(&state, "service-3"), Some(TeamChoice::WithoutIt));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_agent_the_human_starts_again_does_so_after_a_restart_of_the_service() {
    let f = fixture(LEAD, FAILS);
    f.router.script("service", &worker("service.txt"));
    let (h, request) = service_fails(&f).await;
    f.engine
        .answer_human(h.id(), &request, HumanAnswer::Retry)
        .unwrap();
    blocked(&h, "service-3").await;

    let (engine, h) = died_after(&f, h, restarts("service-3")).await;
    let id = h.id().clone();
    let sessions = f.router.sessions_of("service").len();
    does(&f, &engine, &h, "service-3", "service.txt", "x\n").await;
    let state = finish(h).await;
    assert_finished(&state, ExecutionStatus::Succeeded);
    let service = f.router.sessions_of("service").split_off(sessions);
    let told = &service[0].prompts[0];
    assert!(told.contains("The human asks you to go on"), "{told}");
    assert!(told.contains("The test database does not answer"), "{told}");
    assert_eq!(read(&f.worktree(&id), "service.txt"), "x\n");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_supervisor_the_human_starts_again_does_so_after_a_restart_of_the_service() {
    let f = fixture(FAILS, &worker("service.txt"));
    f.router.script("lead", LEAD);
    let h = start(&f);
    let (request, _, _) = asked(&h, "lead-1").await;
    does(&f, &f.engine, &h, "screen-2", "screen.txt", "x\n").await;
    blocked(&h, "service-3").await;
    blocked(&h, "words-4").await;
    f.engine
        .answer_human(h.id(), &request, HumanAnswer::Retry)
        .unwrap();
    is(&h, "lead-1", AgentRunStatus::Asleep).await;

    let (engine, h) = died_after(&f, h, restarts("lead-1")).await;
    let id = h.id().clone();
    does(&f, &engine, &h, "service-3", "service.txt", "x\n").await;
    does(&f, &engine, &h, "words-4", "words.txt", "x\n").await;
    let state = finish(h).await;
    assert_finished(&state, ExecutionStatus::Succeeded);
    assert_eq!(state.agents.len(), 4);
    assert!(told(&f, "lead").contains("The human asks you to go on"));
    assert_eq!(read(&f.worktree(&id), "service.txt"), "x\n");
}

/// The service stops before the supervisor is woken with what the human chose.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_supervisor_reads_what_the_human_chose_after_a_restart_of_the_service() {
    for (answer, words) in [
        (HumanAnswer::Skip, "go on without it"),
        (
            HumanAnswer::Reply { text: "you".into() },
            "leaves it to you",
        ),
    ] {
        let f = fixture(LEAD_OF_TWO, FAILS);
        let h = start(&f);
        let (request, _, _) = asked(&h, "service-3").await;
        does(&f, &f.engine, &h, "screen-2", "screen.txt", "x\n").await;
        blocked(&h, "words-4").await;
        is(&h, "lead-1", AgentRunStatus::Asleep).await;
        f.engine.answer_human(h.id(), &request, answer).unwrap();
        is(&h, "service-3", AgentRunStatus::Failed).await;

        let (engine, h) = died_after(&f, h, |event| {
            matches!(event, ExecutionEvent::AgentStatusChanged { agent, status, .. }
                if agent == "service-3" && *status == AgentRunStatus::Failed)
        })
        .await;
        let before = f.router.sessions_of("lead").len();
        does(&f, &engine, &h, "words-4", "words.txt", "x\n").await;
        let state = finish(h).await;
        assert_finished(&state, ExecutionStatus::Succeeded);
        let since = f.router.sessions_of("lead").split_off(before);
        let since = since.into_iter().flat_map(|s| s.prompts);
        let lead = since.collect::<Vec<_>>().join("\n---\n");
        assert!(lead.contains(words), "{lead}");
        assert!(lead.contains("The test database does not answer"), "{lead}");
    }
}

/// The service dies before the first agent of the plan is in the journal, or after its copy of
/// the code and before the agent itself.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_team_cut_while_it_was_created_has_all_its_agents() {
    let first = |event: &ExecutionEvent| matches!(event, ExecutionEvent::AgentRegistered { agent, .. } if agent == "lead-1");
    let copied = |event: &ExecutionEvent| matches!(event, ExecutionEvent::WorktreeCreated { .. });
    let second = |event: &ExecutionEvent| matches!(event, ExecutionEvent::AgentRegistered { agent, .. } if agent == "screen-2");
    let cuts: [&dyn Fn(&ExecutionEvent) -> bool; 3] = [&first, &copied, &second];
    for cut in cuts {
        let f = fixture(LEAD, &worker("service.txt"));
        let h = start(&f);
        blocked(&h, "words-4").await;

        let (engine, h) = died_after(&f, h, cut).await;
        let state = soon("the whole team is there", || {
            let state = h.state();
            (state.agents.len() >= 4).then_some(state)
        })
        .await;
        for (agent, label) in [
            ("screen-2", "The screen"),
            ("service-3", "The service"),
            ("words-4", "The words"),
        ] {
            let found = &state.agents[agent];
            assert_eq!(found.label.as_deref(), Some(label));
            assert_eq!(found.parent.as_deref(), Some("lead-1"));
            let tree = found.worktree.as_deref().expect("its own copy");
            assert!(copy(&f, h.id(), tree).is_dir(), "{tree}");
        }
        assert_eq!(state.agents.len(), 4);
        engine.cancel(h.id()).await.unwrap();
    }
}
