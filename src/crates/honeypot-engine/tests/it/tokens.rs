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
