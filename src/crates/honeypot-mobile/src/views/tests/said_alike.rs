//! A review by an agent and a team: the Board, the list and the task of the phone say the sentence
//! of the PC.

use honeypot_client::mock::{MockAgentReview, MockTeam};
use honeypot_view::board::{Scene, sentence};
use jiff::Timestamp;

use super::*;

const TASK: &str = "t-intervenants";

/// What the phone says of the task, once it was compared with the PC.
async fn said(client: MockClient) -> String {
    let phone = Phone::on(client).await;
    let shown = phone.read("/api/board?lang=en").await;
    let (tasks, cards) = (phone.pc.board().unwrap(), phone.pc.kanban().unwrap());
    let inbox = phone.pc.inbox().unwrap();
    let scene = Scene {
        tasks: &tasks,
        cards: &cards,
        inbox: &inbox,
        now: Timestamp::now(),
    };
    let _english = honeypot_i18n::use_locale_here("en");
    let board = scene.board(None);
    let row = board.find(&TaskId::from(TASK)).expect("on the PC");
    let on_pc = sentence(row, &scene).whole();
    let mut rows = (shown["groups"].as_array().expect("groups").iter())
        .flat_map(|group| group["rows"].as_array().expect("rows"));
    let on_phone = rows.find(|row| row["id"] == TASK).expect("on the phone");
    assert_eq!(on_phone["sentence"], json!(on_pc));
    // The card of what waits says it too, on the Board and on the task.
    if let Some(card) = (shown["requests"].as_array().expect("requests").iter())
        .find(|card| card["task"] == TASK)
        .filter(|card| !card["team"].is_null())
    {
        assert_eq!(card["sentence"], json!(on_pc));
        let task = phone.read(&format!("/api/tasks/{TASK}?lang=en")).await;
        assert_eq!(task["ask"]["sentence"], json!(on_pc), "{task}");
    }
    on_pc
}

#[tokio::test]
async fn a_review_by_an_agent() {
    let of = |case| said(MockClient::new().with_agent_review(case));
    assert!(of(MockAgentReview::Running).await.contains("Review"));
    assert!(of(MockAgentReview::Done).await.contains("3 remarks"));
    assert!(of(MockAgentReview::Failed).await.contains("review failed"));
    of(MockAgentReview::Ask).await;
    of(MockAgentReview::Nothing).await;
    of(MockAgentReview::Handled).await;
}

#[tokio::test]
async fn a_team() {
    let of = |case| said(MockClient::new().with_team(case));
    assert_eq!(of(MockTeam::Proposal).await, "Start 3 agents?");
    assert!(of(MockTeam::Failed).await.contains("failed"));
    assert!(of(MockTeam::SupervisorStopped).await.contains("upervisor"));
    let versions = of(MockTeam::TwoVersions).await;
    assert_eq!(of(MockTeam::Alone).await, versions);
    of(MockTeam::Working).await;
    of(MockTeam::Over).await;
}
