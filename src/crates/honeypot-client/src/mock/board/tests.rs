use super::*;

#[test]
fn the_big_task_counts_its_lots_and_its_agents() {
    let client = MockClient::new();
    let task = client.board_task(&TaskId::from(BIG_TASK)).unwrap();
    let progress = task.progress.unwrap();
    assert_eq!((progress.done, progress.total), (4, 7));
    assert_eq!(task.agents, 4);
    assert_eq!(task.projects.len(), 2);
    assert_eq!(task.executions.len(), 1);
    let audit = client.document(&task.id, "audit-performance").unwrap();
    assert_eq!(audit.summary.counts.handled(), 6);
    assert_eq!(audit.summary.counts.verified, 3);
}

#[test]
fn a_decision_reads_as_a_question_of_the_thread_then_as_answered() {
    let client = MockClient::new();
    let task = TaskId::from(BIG_TASK);
    let waiting = |client: &MockClient| {
        client
            .thread(&task)
            .unwrap()
            .entries
            .iter()
            .filter(|e| matches!(&e.item, ThreadItem::Question { answer: None, .. }))
            .count()
    };
    assert_eq!(waiting(&client), 1);
    client
        .answer(
            &RequestId::from("req-lot6"),
            AnswerRequest {
                answer: Answer::Reply("Oui, 5 minutes".into()),
                comment: None,
            },
        )
        .unwrap();
    assert_eq!(waiting(&client), 0);
    assert!(client.thread(&task).unwrap().entries.iter().any(|e| {
        matches!(&e.item, ThreadItem::Question { answer: Some(a), .. }
            if a.answer == HumanAnswer::Reply { text: "Oui, 5 minutes".into() })
    }));
}

#[test]
fn a_verified_item_changes_the_counts() {
    let client = MockClient::new();
    let task = TaskId::from(BIG_TASK);
    client
        .set_item(&task, "audit-performance", "P2", ItemStatus::Verified, None)
        .unwrap();
    let docs = client.documents(&task).unwrap();
    assert_eq!(docs[0].counts.verified, 4);
}

#[test]
fn every_demo_task_has_a_thread_and_a_deleted_one_is_gone() {
    let client = MockClient::new();
    for task in client.board().unwrap() {
        assert!(!client.thread(&task.id).unwrap().entries.is_empty());
    }
    let task = TaskId::from(BIG_TASK);
    let preview = client.deletion_preview(&task).unwrap();
    assert!(preview.needs_confirmation);
    client.delete_task(&task, &preview.token).unwrap();
    assert!(client.board_task(&task).is_err());
}
