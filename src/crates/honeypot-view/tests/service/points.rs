//! Follow a draft through a partial launch and a review using only the fake harness.
use super::*;
use honeypot_core::projection::PointState;

#[test]
fn human_points_remain_on_the_task_until_selected() {
    let tmp = tempfile::tempdir().unwrap();
    let (root, layout) = prepare(tmp.path());
    std::fs::write(
        root.join("orchestrations/fake-flow.yaml"),
        format!("{FAKE_FLOW}    on_reject: {{ goto: spec }}\n"),
    )
    .unwrap();
    let service = Running::start(&root, layout.clone());
    let client = HttpClient::new(ServiceAddress {
        base_url: format!("http://{}", service.addr),
        token: None,
        token_file: Some(layout.api_token_file()),
    });
    let project = ProjectId::from(PROJECT);
    client.add_project(&project).unwrap();
    let task = new_task(&client, &project, "Collect", "Original");
    client
        .add_point(&task, "First version", false, None)
        .unwrap();
    let read = || client.board_task(&task).unwrap();
    let old = read().points[0].id;
    client
        .add_point(&task, "**First**", false, Some(old))
        .unwrap();
    client
        .upload_task_attachment(
            &project,
            &task,
            "hp-point-other.png",
            "image/png",
            PNG.to_vec(),
        )
        .unwrap();
    client
        .add_point(
            &task,
            "Later ![](attachments/hp-point-other.png)",
            false,
            None,
        )
        .unwrap();
    assert!(
        client
            .delete_task_attachment(&project, &task, "hp-point-other.png")
            .is_err()
    );
    let draft = read();
    assert_eq!(draft.points.len(), 2);
    assert_eq!(draft.status, None);
    assert_eq!(draft.description, "Original");
    let start = |points| {
        client.start_execution(
            &task,
            LaunchOptions {
                points,
                ..fake_flow()
            },
        )
    };
    let first = draft.points[0].id;
    // A new text keeps the id of the point.
    assert_eq!(first, old);
    assert!(start(vec![first, first]).is_err());
    assert!(read().latest_execution.is_none());
    let run = start(vec![first]).unwrap();
    let review = poll("review", || client.inbox().unwrap().into_iter().next());
    let artifacts = layout.task_folders().unwrap()[0].run_artifacts(&run);
    let text = std::fs::read_to_string(artifacts.join("task.md")).unwrap();
    assert!(
        text.contains("**First**") && !text.contains("Later"),
        "{text}"
    );
    assert_eq!(read().description, "Original");
    assert_eq!(read().points[0].submitted.as_ref(), Some(&run));
    assert!(
        client
            .add_point(&task, "Overwrite sent", false, Some(first))
            .is_err()
    );
    client
        .upload_task_attachment(
            &project,
            &task,
            "hp-point-capture.png",
            "image/png",
            PNG.to_vec(),
        )
        .unwrap();
    client
        .add_point(
            &task,
            "Fix ![](attachments/hp-point-capture.png)",
            true,
            None,
        )
        .unwrap();
    let during = read();
    assert_eq!(during.status, Some(ExecutionStatus::WaitingReview));
    // Its agent stopped without a word about it: the human decides where it goes next.
    assert_eq!(during.points[0].state, PointState::ToResume);
    let feedback = during.points[2].id;
    client
        .review_points(
            &task,
            &review.id,
            &[feedback],
            "Line comment",
            ReviewWords::default(),
        )
        .unwrap();
    poll("next review", || {
        client
            .inbox()
            .unwrap()
            .into_iter()
            .find(|d| d.id != review.id)
    });
    let message = std::fs::read_to_string(artifacts.join("human_feedback.md")).unwrap();
    assert!(
        message.contains("Line comment")
            && message.contains("hp-point-capture.png")
            && !message.contains("Later"),
        "{message}"
    );
    assert!(artifacts.join("attachments/hp-point-capture.png").is_file());
    assert!(!artifacts.join("attachments/hp-point-other.png").exists());
    assert!(read().points[1].submitted.is_none());
    assert_eq!(read().points[2].submitted.as_ref(), Some(&run));
    assert!(
        client
            .review_points(&task, &review.id, &[feedback], "", ReviewWords::default())
            .is_err()
    );
}

#[test]
fn sending_points_cannot_abort_a_review_without_a_correction_step() {
    let tmp = tempfile::tempdir().unwrap();
    let (root, layout) = prepare(tmp.path());
    let service = Running::start(&root, layout.clone());
    let client = HttpClient::new(ServiceAddress {
        base_url: format!("http://{}", service.addr),
        token: None,
        token_file: Some(layout.api_token_file()),
    });
    let project = ProjectId::from(PROJECT);
    client.add_project(&project).unwrap();
    let task = new_task(&client, &project, "Review", "Original");
    client.start_execution(&task, fake_flow()).unwrap();
    let review = poll("review", || client.inbox().unwrap().into_iter().next());
    client.add_point(&task, "Keep this", true, None).unwrap();
    let point = client.board_task(&task).unwrap().points[0].id;
    let result = client.review_points(&task, &review.id, &[point], "", ReviewWords::default());
    assert!(
        matches!(result, Err(honeypot_client::ClientError::Api { code, .. }) if code == "review_stops")
    );
    assert_eq!(client.inbox().unwrap()[0].id, review.id);
    let after = client.board_task(&task).unwrap();
    assert_eq!(after.status, Some(ExecutionStatus::WaitingReview));
    assert!(after.points[0].submitted.is_none());
}
