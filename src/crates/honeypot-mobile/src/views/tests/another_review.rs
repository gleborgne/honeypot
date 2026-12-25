//! Somebody asks for another review between what the phone read and what it sends.

use std::cell::Cell;

use honeypot_client::AgentReviewClient;
use honeypot_client::board::BoardClient;
use honeypot_client::mock::{MockAgentReview, MockClient};
use honeypot_core::agent_review::ReviewScope;
use honeypot_core::answered::DeviceRef;
use honeypot_core::{ExecutionId, TaskId};
use serde_json::{from_value, json};

use crate::caller::Pc;
use crate::views::agent_review;

fn device() -> DeviceRef {
    DeviceRef {
        id: "d".into(),
        name: "Phone".into(),
    }
}

/// What the gateway read is still right; the next review starts just before the service answers.
fn meanwhile<T>(
    case: MockAgentReview,
    act: impl FnOnce(&Pc<'_>, &TaskId, &ExecutionId) -> crate::refusal::Answer<T>,
) -> (MockClient, String) {
    let client = MockClient::new().with_agent_review(case);
    let task = TaskId::from("t-intervenants");
    let of = || client.board_task(&task).unwrap().agent_review.unwrap();
    let shown = of().execution;
    let first = Cell::new(true);
    let may_write = || {
        if first.replace(false) {
            if of().is_running() {
                client.stop_agent_review(&task, &shown).unwrap();
            }
            let next = client.start_agent_review(&task, None, ReviewScope::All);
            assert_ne!(next.unwrap().execution, shown);
        }
        Ok(())
    };
    let refused = act(&Pc::new(&client, &may_write, device()), &task, &shown);
    let code = refused.err().expect("refused").code;
    (client, code.to_string())
}

#[test]
fn the_next_review_is_not_stopped() {
    let (client, code) = meanwhile(MockAgentReview::Running, |pc, task, shown| {
        let body = json!({ "key": "k", "review": shown });
        agent_review::stop(pc, task, from_value(body).unwrap())
    });
    assert_eq!(code, "state_changed");
    let task = client.board_task(&"t-intervenants".into()).unwrap();
    assert!(task.agent_review.unwrap().is_running());
}

#[test]
fn the_remarks_of_the_next_review_are_not_decided() {
    let (client, code) = meanwhile(MockAgentReview::Done, |pc, task, shown| {
        let body = json!({ "key": "k", "review": shown, "remarks": [1], "action": "keep" });
        agent_review::decide(pc, task, from_value(body).unwrap())
    });
    assert_eq!(code, "state_changed");
    let task = client.board_task(&"t-intervenants".into()).unwrap();
    assert!(task.points.is_empty());
}
