//! The tokens of the turns, journaled as the harness reports them.

use crate::common::*;

use honeypot_core::event::ExecutionEvent;
use honeypot_core::{ExecutionStatus, TokenUsage};
use honeypot_engine::WorkspaceMode;

const TWO_AGENTS: &str = r"
name: pair
steps:
  - { id: write, type: agent, agent: dev }
  - { id: read, type: agent, agent: reviewer }
";

#[tokio::test]
async fn a_turn_is_journaled_with_its_tokens_or_as_unknown() {
    let f = Fixture::no_repos(
        &[("dev", ""), ("reviewer", "")],
        &[("pair", TWO_AGENTS)],
        None,
    );
    f.router.script(
        "dev",
        r"
turns:
  - events:
      - { type: message, text: Written. }
    usage: { input_tokens: 1200, output_tokens: 34, cached_input_tokens: 1000 }
",
    );
    // This harness says nothing of what the turn cost.
    f.router.script(
        "reviewer",
        r"
turns:
  - events:
      - { type: message, text: Read. }
",
    );
    let handle = f.start("pair", WorkspaceMode::CurrentBranch);
    let id = handle.id().clone();
    let state = finish(handle).await;
    assert_finished(&state, ExecutionStatus::Succeeded);

    let spent = TokenUsage {
        input_tokens: 1200,
        output_tokens: 34,
        cached_input_tokens: Some(1000),
    };
    let journaled: Vec<_> = f
        .journal(&id)
        .into_iter()
        .filter_map(|e| match e.event {
            ExecutionEvent::AgentTurnCompleted { step, usage, .. } => {
                Some((step.to_string(), usage))
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        journaled,
        [("write".to_owned(), Some(spent)), ("read".to_owned(), None)]
    );

    let agent = |name: &str| {
        let found = state.agents.iter().find(|(_, track)| track.name == name);
        state.tokens.of(found.unwrap().0)
    };
    assert_eq!(agent("dev").known, Some(spent));
    assert!(agent("dev").is_complete());
    assert_eq!(agent("reviewer").known, None);
    let total = state.tokens.total();
    assert_eq!(total.known, Some(spent));
    assert_eq!((total.known_turns, total.unknown_turns), (1, 1));
    assert_eq!(f.replay(&id).tokens, state.tokens);
}

/// The performance traces say what the journal leaves out, and hold no text.
#[tokio::test]
async fn a_turn_is_traced_with_its_cause_and_what_honeypot_added() {
    use honeypot_trace::{Cause, Limits, Tracer, TurnEnd, What};

    let traces = tempfile::tempdir().unwrap();
    let tracer = Tracer::open(traces.path(), Limits::default()).unwrap();
    let given = tracer.clone();
    let f = Fixture::custom_no_repos(
        &[("dev", ""), ("reviewer", "")],
        &[("pair", TWO_AGENTS)],
        move |layout, router, _| {
            let mut harnesses = honeypot_engine::HarnessRegistry::new();
            let fake = std::sync::Arc::new(router.clone());
            harnesses.register_bridged(honeypot_core::HarnessKind::Fake, fake);
            let config = honeypot_engine::EngineConfig::new(layout, harnesses);
            honeypot_engine::Engine::new(config.with_tracer(given))
        },
    );
    f.router.script(
        "dev",
        r"
turns:
  - events:
      - { type: tool_call, id: t1, name: Bash, input: { command: git log --grep=zebra } }
      - { type: tool_result, id: t1, output: a secret zebra, is_error: true }
      - { type: message, text: The zebra is written. }
    usage: { input_tokens: 1200, output_tokens: 34, cached_input_tokens: 1000 }
",
    );
    let read = "turns:\n  - events:\n      - { type: message, text: Read. }\n";
    f.router.script("reviewer", read);
    let handle = f.start("pair", WorkspaceMode::CurrentBranch);
    let id = handle.id().clone();
    let state = finish(handle).await;
    assert_finished(&state, ExecutionStatus::Succeeded);
    tracer.flush();

    let lines = honeypot_trace::read(traces.path(), None).unwrap().lines;
    let turns: Vec<_> = lines
        .iter()
        .filter_map(|line| match &line.what {
            What::Turn(work) => Some((line, work)),
            _ => None,
        })
        .collect();
    assert_eq!(turns.len(), 2, "{lines:?}");
    let (line, work) = &turns[0];
    assert_eq!(line.run.as_deref(), Some(id.as_str()));
    assert!(line.ms.is_some() && work.first_ms.is_some());
    assert_eq!(work.causes, [Cause::Start].into());
    assert_eq!(work.end, Some(TurnEnd::Completed));
    assert_eq!(work.tokens.unwrap().cached_input_tokens, Some(1000));
    assert!(work.own_bytes > 0 && work.own_bytes < work.prompt_bytes);
    let bash = work.tools["Bash"];
    assert_eq!((bash.n, bash.failed, bash.read), (1, 1, 14));
    assert_eq!(turns[1].1.tokens, None);

    let started = |w: &&honeypot_trace::Line| matches!(w.what, What::Session(_));
    assert_eq!(lines.iter().filter(started).count(), 2);
    let over = What::Run {
        status: ExecutionStatus::Succeeded,
    };
    assert!(lines.iter().any(|line| line.what == over));
    let written = serde_json::to_string(&lines).unwrap();
    assert!(!written.contains("zebra"), "{written}");
}
