use honeypot_core::KanbanColumn;
use honeypot_core::projection::PointState;

use super::*;
use crate::board::{BoardClient, BoardTask};

fn scene(name: &str) -> MockClient {
    MockClient::new().with_agent_review(MockAgentReview::of_screen(name).unwrap())
}

fn task_of(client: &MockClient) -> BoardTask {
    client.board_task(&TASK.into()).unwrap()
}

fn code<T: std::fmt::Debug>(result: ClientResult<T>) -> String {
    match result.unwrap_err() {
        ClientError::Api { code, .. } => code,
        other => panic!("{other:?}"),
    }
}

fn review_on(client: &MockClient) -> ExecutionId {
    task_of(client).agent_review.unwrap().execution
}

/// Each mockup and the state its scene gives.
#[test]
fn each_mockup_has_its_scene() {
    let review = |name| task_of(&scene(name)).agent_review;
    assert_eq!(review("agent-review-ask"), None);
    assert!(review("agent-review-running").unwrap().is_running());
    let done = review("agent-review-done").unwrap();
    assert_eq!(done.open_remarks().count(), 3);
    let chosen = done
        .remarks
        .iter()
        .filter(|r| r.severity.is_chosen_at_first());
    assert_eq!(chosen.map(|r| r.id).collect::<Vec<_>>(), [1, 2]);
    let failed = review("agent-review-failed").unwrap();
    assert!(matches!(failed.state, AgentReviewState::Failed { .. }));
    assert!(review("agent-review-nothing").unwrap().remarks.is_empty());
    assert_eq!(MockAgentReview::of_screen("home"), None);
}

/// A click on a remark opens its place: the changes of the task hold every one of them.
#[test]
fn the_changes_hold_the_place_of_each_remark() {
    let client = scene("agent-review-done");
    let view = client.review(&TASK.into()).unwrap();
    assert_eq!(view.diff.files.len(), 12);
    assert_eq!(view.criteria.len(), CRITERIA.len());
    for remark in task_of(&client).agent_review.unwrap().remarks {
        let place = remark.place.unwrap();
        let line = place.lines.unwrap().start;
        let file = view.diff.files.iter().find(|f| f.path == place.path);
        let added = |l: &DiffLine| l.new_no == Some(line) && l.kind == DiffKind::Added;
        assert!(
            file.unwrap().lines.iter().any(added),
            "{}:{line}",
            place.path
        );
    }
}

#[test]
fn the_task_advances_while_the_reviewer_reads() {
    let client = scene("agent-review-running");
    assert_eq!(task_of(&client).column, KanbanColumn::InProgress);
    let offer = client.review_offer(&TASK.into()).unwrap().unwrap();
    assert_eq!(offer.refused.as_deref(), Some("review_running"));
    assert_eq!(offer.files.all, 12);
    let review = review_on(&client);
    let stopped = client.stop_agent_review(&TASK.into(), &review).unwrap();
    assert_eq!(stopped.state, AgentReviewState::Stopped);
    assert_eq!(task_of(&client).column, KanbanColumn::ToReview);
    assert_eq!(
        code(client.stop_agent_review(&TASK.into(), &review)),
        "no_review_running"
    );
}

#[test]
fn the_popup_offers_two_scopes_and_a_price() {
    let client = scene("agent-review-ask");
    let task = TaskId::from(TASK);
    let offer = client.review_offer(&task).unwrap().unwrap();
    assert_eq!((offer.refused, offer.files), (None, FILES));
    let cost = offer.who.cost.unwrap();
    assert_eq!((cost.low, cost.high, cost.samples), (40_000, 90_000, 6));
    assert_eq!(offer.models.iter().filter(|m| m.recommended).count(), 1);
    let started = client.start_agent_review(
        &task,
        &ReviewStart {
            scope: ReviewScope::LastBatch,
            ..ReviewStart::default()
        },
    );
    assert_eq!(started.unwrap().scope, ReviewScope::LastBatch);
    assert!(task_of(&client).agent_review.unwrap().is_running());
    let again = client.start_agent_review(&task, &ReviewStart::default());
    assert_eq!(code(again), "review_running");
}

#[test]
fn remarks_become_points_or_are_set_aside() {
    let client = scene("agent-review-done");
    let task = TaskId::from(TASK);
    let review = review_on(&client);
    let kept = client.decide_remarks(&task, &review, &[3], &RemarkAction::KeepAsPoints);
    let kept = kept.unwrap();
    assert_eq!(kept.sent, None);
    let point = |id: u64| {
        let points = task_of(&client).points;
        points.into_iter().find(|p| p.id == id).unwrap()
    };
    assert_eq!(point(kept.points[0]).state, PointState::Available);

    let fixed = client.decide_remarks(&task, &review, &[1, 2], &RemarkAction::Fix);
    let fixed = fixed.unwrap();
    assert_eq!(fixed.sent, Some(FixSent::Review));
    assert_eq!(fixed.review.open_remarks().count(), 0);
    let sent = point(fixed.points[0]);
    assert!(sent.was_received(), "{:?}", sent.state);
    assert!(sent.place.is_some());

    let twice = client.decide_remarks(&task, &review, &[1], &RemarkAction::Fix);
    assert_eq!(code(twice), "remarks_handled");
    let unknown = client.decide_remarks(&task, &review, &[9], &RemarkAction::Fix);
    assert_eq!(code(unknown), "invalid_remarks");
}

/// The person looked at a review while somebody asked for another one.
#[test]
fn a_gesture_on_an_older_review_reaches_nothing() {
    let client = scene("agent-review-done");
    let task = TaskId::from(TASK);
    let shown = review_on(&client);
    let next = client.start_agent_review(&task, &ReviewStart::default());
    let next = next.unwrap().execution;
    assert_ne!(next, shown);
    assert_eq!(
        code(client.stop_agent_review(&task, &shown)),
        "review_changed"
    );
    assert!(task_of(&client).agent_review.unwrap().is_running());
    for action in [RemarkAction::Fix, RemarkAction::KeepAsPoints] {
        let decided = client.decide_remarks(&task, &shown, &[1], &action);
        assert_eq!(code(decided), "review_changed");
    }
    assert!(task_of(&client).points.is_empty());
    client.stop_agent_review(&task, &next).unwrap();
}

#[test]
fn a_fixed_remark_comes_back_to_check() {
    let task = task_of(&scene("agent-review-handled"));
    let review = task.agent_review.unwrap();
    let back = |id| match review.outcome_of(id).unwrap().outcome {
        RemarkOutcome::Point { point } => {
            let view = task.points.iter().find(|p| p.id == point);
            view.map(|p| p.state)
        }
        RemarkOutcome::Dismissed { .. } => None,
    };
    assert_eq!(back(1), Some(PointState::ToCheck));
    assert_eq!(back(2), Some(PointState::ToCheck));
    assert_eq!(back(3), None);
}

#[test]
fn the_launch_remembers_the_answer_of_the_project() {
    let client = scene("agent-review-ask");
    let project = ProjectId::from("honeypot");
    let on = || client.review_at_launch(&project).unwrap().unwrap().on;
    assert!(!on());
    let options = |agent_review| LaunchOptions {
        orchestration: "feature-standard".into(),
        agent_review,
        ..LaunchOptions::default()
    };
    let new = |client: &MockClient| {
        let links = vec![project.clone()].into();
        let title = "Essai".into();
        client
            .add_task(crate::board::NewTask {
                title,
                description: String::new(),
                links,
                ticket_url: None,
            })
            .unwrap()
    };
    client
        .start_execution(&new(&client), options(Some(true)))
        .unwrap();
    assert!(on());
    client
        .start_execution(&new(&client), options(None))
        .unwrap();
    assert!(on());
    client
        .start_execution(&new(&client), options(Some(false)))
        .unwrap();
    assert!(!on());
}

#[test]
fn the_roles_have_their_scenes() {
    let client = scene("settings-roles");
    let roles = client.roles().unwrap().unwrap();
    let small = roles.role(TeamRole::SmallJobs).unwrap();
    assert_eq!(small.choice, small.recommended);
    assert_eq!(roles.role(TeamRole::Chief).unwrap().choice, None);
    let chosen = model(HarnessKind::Codex, "gpt-5");
    let after = client.choose_role(TeamRole::Developer, Some(&chosen));
    let after = after.unwrap();
    assert_eq!(
        after.role(TeamRole::Developer).unwrap().choice,
        Some(chosen)
    );
    let bad = model(HarnessKind::Claude, "--yolo");
    let bad = client.choose_role(TeamRole::Chief, Some(&bad));
    assert_eq!(code(bad), "invalid_role_model");

    let client = scene("agent-review-fallback");
    let offer = client.review_offer(&TASK.into()).unwrap().unwrap();
    assert_eq!(offer.who.cost, None);
    assert_eq!(offer.who.fallback.unwrap().reason, FallbackReason::NoQuota);
    assert_eq!(offer.who.reviewer.unwrap().harness, HarnessKind::Claude);
}
