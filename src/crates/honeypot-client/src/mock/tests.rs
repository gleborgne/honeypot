use super::*;
use crate::board::{BoardClient, TaskChange};
use honeypot_core::KanbanColumn;

#[test]
fn the_demo_image_is_a_png_of_the_expected_size() {
    let png = sample_png();
    assert_eq!(&png[..8], &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]);
    assert_eq!(&png[16..24], &[0, 0, 0, 96, 0, 0, 0, 64]);
    assert_eq!(&png[png.len() - 8..png.len() - 4], b"IEND");
}

#[test]
fn editing_a_task_changes_its_fields_and_its_dependency() {
    let client = MockClient::new();
    let task = TaskId::from("t-codex");
    let before = client.task_fields(&task).unwrap();
    assert_eq!(before.depends_on, Some(TaskId::from("t-quota")));
    client
        .change_task(
            &task,
            TaskChange {
                title: Some("Nouveau titre".into()),
                description: Some("Détails".into()),
                criteria: Some(vec!["a".into(), "b".into()]),
            },
        )
        .unwrap();
    client
        .remove_dependency(&task, &TaskId::from("t-quota"))
        .unwrap();
    let after = client.task_fields(&task).unwrap();
    assert_eq!(after.title, "Nouveau titre");
    assert_eq!(after.description, "Détails");
    assert_eq!(after.criteria, ["a", "b"]);
    assert_eq!(after.depends_on, None);
    let card = client
        .kanban()
        .unwrap()
        .into_iter()
        .find(|c| c.id == task)
        .unwrap();
    assert_eq!(card.title, "Nouveau titre");
    assert!(matches!(
        client.change_task(
            &TaskId::from("nope"),
            TaskChange {
                title: Some("x".into()),
                ..TaskChange::default()
            }
        ),
        Err(ClientError::NotFound(_))
    ));
}

#[test]
fn removing_a_project_hides_it_and_makes_it_addable_again() {
    let client = MockClient::new();
    // A project with a live execution refuses the removal, like the service.
    let tasks = client.kanban().unwrap();
    let busy = client
        .projects()
        .unwrap()
        .into_iter()
        .map(|p| p.id)
        .find(|id| crate::facts::running_executions(&tasks, id) > 0);
    if let Some(busy) = busy {
        assert!(matches!(
            client.remove_project(&busy),
            Err(ClientError::Api { ref code, .. }) if code == "project_busy"
        ));
    }

    // A project without live executions goes away and can be added again.
    let free = ProjectId::from("docs-site");
    client.add_project(&free).unwrap();
    client.remove_project(&free).unwrap();
    assert!(client.projects().unwrap().iter().all(|p| p.id != free));
    assert!(client.addable_projects().unwrap().contains(&free));
    assert!(matches!(
        client.remove_project(&free),
        Err(ClientError::Api { ref code, .. }) if code == "unknown_project"
    ));
    client.add_project(&free).unwrap();
    assert!(client.projects().unwrap().iter().any(|p| p.id == free));
}

#[test]
fn closing_a_finished_task_moves_it_out_of_the_kanban_until_reopened() {
    let client = MockClient::new();
    let tasks = client.kanban().unwrap();
    // A live task refuses the close, like the service.
    let live = (tasks.iter())
        .find(|t| t.status.is_some_and(|s| !api::is_final(s)))
        .expect("a live demo task");
    {
        assert!(matches!(
            client.close_task(&live.project, &live.id),
            Err(ClientError::Api { ref code, .. }) if code == "execution_active"
        ));
    }
    // Unless the human said that it may stop.
    client.end_task(&live.project, &live.id).unwrap();
    assert!(client.kanban().unwrap().iter().all(|t| t.id != live.id));
    client.reopen_task(&live.project, &live.id).unwrap();
    let done = tasks
        .iter()
        .find(|t| t.status.is_some_and(api::is_final))
        .expect("a finished demo task")
        .clone();
    let report = client.close_task(&done.project, &done.id).unwrap();
    assert!(!report.is_empty());
    assert!(client.kanban().unwrap().iter().all(|t| t.id != done.id));
    assert_eq!(client.closed_tasks().unwrap()[0].id, done.id);

    client.reopen_task(&done.project, &done.id).unwrap();
    client.snooze_task(&done.id, 4).unwrap();
    let snoozed = |c: &MockClient| c.board_task(&done.id).unwrap().snoozed_at.is_some();
    assert!(snoozed(&client));
    client.unsnooze_task(&done.id).unwrap();
    assert!(!snoozed(&client));
    assert!(client.kanban().unwrap().iter().any(|t| t.id == done.id));
    assert!(client.closed_tasks().unwrap().is_empty());
}

#[test]
fn the_demo_inbox_has_one_alert_per_rule_and_dismissing_one_removes_it() {
    let client = MockClient::new();
    let alerts = |c: &MockClient| -> Vec<StallRule> {
        c.inbox()
            .unwrap()
            .iter()
            .filter_map(|d| match d.body {
                DecisionBody::StuckAlert { rule, .. } => Some(rule),
                _ => None,
            })
            .collect()
    };
    assert_eq!(
        alerts(&client),
        vec![
            StallRule::NoProgress,
            StallRule::RepeatedError,
            StallRule::LongAction,
            StallRule::LoopNearMax,
            StallRule::GoesInCircles
        ]
    );
    assert!(client.inbox().unwrap().iter().any(|d| d.overdue));
    client
        .dismiss_alert(&RequestId::from("alert-quota"))
        .unwrap();
    assert_eq!(alerts(&client).len(), 4);
    // Already gone: not an error.
    client
        .dismiss_alert(&RequestId::from("alert-quota"))
        .unwrap();
}

#[test]
fn answering_removes_the_decision_and_resumes_the_task() {
    let client = MockClient::new();
    let before = client.inbox().unwrap().len();
    client
        .answer(
            &RequestId::from("req-perm"),
            Answer::Allow(PermissionScope::Once).into(),
        )
        .unwrap();
    assert_eq!(client.inbox().unwrap().len(), before - 1);
    let card = client
        .kanban()
        .unwrap()
        .into_iter()
        .find(|t| t.id.as_str() == "t-dates")
        .unwrap();
    assert_eq!(card.status, Some(ExecutionStatus::Running));
}

#[test]
fn messages_and_chats_grow_their_transcripts() {
    let client = MockClient::new();
    let exec = exec_id(LIVE_TASK);
    let sessions = client.sessions(&exec).unwrap();
    assert!(sessions.iter().any(|s| s.agent == "dev-1"), "{sessions:?}");
    let before = client.transcript(&exec, "dev-1").unwrap().entries.len();
    let message = OutgoingMessage {
        text: "Use the tokens".into(),
        ..OutgoingMessage::default()
    };
    client
        .send_message(&exec, "dev-1", message.clone())
        .unwrap();
    assert_eq!(
        client.transcript(&exec, "dev-1").unwrap().entries.len(),
        before + 3
    );
    assert!(
        client
            .send_message(&exec, "nobody", message.clone())
            .is_err()
    );

    let chat = client
        .create_chat(&ProjectId::from("honeypot"), NewChat::default())
        .unwrap();
    client.send_chat(&chat, message).unwrap();
    let detail = client.chat(&chat).unwrap();
    assert_eq!(detail.summary.title, "Use the tokens");
    assert_eq!(detail.entries.len(), 3);
}

#[test]
fn every_task_in_a_waiting_column_has_a_pending_decision() {
    let client = MockClient::new();
    let inbox = client.inbox().unwrap();
    for card in client.kanban().unwrap() {
        if matches!(
            KanbanColumn::from_execution(card.status),
            KanbanColumn::WaitingAnswer | KanbanColumn::ToReview
        ) {
            assert!(
                inbox.iter().any(|d| d.task == card.id),
                "{} has no decision",
                card.title
            );
        }
    }
}

#[test]
fn the_last_review_is_approved_and_its_task_closed_in_one_go() {
    let client = MockClient::new();
    let review = client
        .inbox()
        .unwrap()
        .into_iter()
        .find(|d| {
            matches!(
                d.body,
                DecisionBody::DiffReview {
                    last_step: true,
                    ..
                }
            )
        })
        .expect("a review that ends its run");
    let done = client
        .approve_task(&review.task, &review.id, &ReviewDecision::default())
        .unwrap();
    assert!(!done.decided.goes_on() && !done.resources.is_empty());
    assert_eq!(client.closed_tasks().unwrap()[0].id, review.task);
    assert!(client.inbox().unwrap().iter().all(|d| d.id != review.id));
}

#[test]
fn a_recipe_that_waits_for_the_ci_is_refused_and_the_task_does_not_move() {
    let client = MockClient::new();
    let before = client.kanban().unwrap();
    let task = before.iter().find(|t| t.status.is_none()).unwrap();
    let options = LaunchOptions {
        orchestration: "watch-ci".into(),
        ..Default::default()
    };
    let refused = client.start_execution(&task.id, options);
    assert!(matches!(refused, Err(ClientError::CannotFinish(_))));
    let after = client.kanban().unwrap();
    let same = after.iter().find(|t| t.id == task.id).unwrap();
    assert_eq!(same.status, None);
}
