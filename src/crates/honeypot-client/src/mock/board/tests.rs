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
            Answer::Reply("Oui, 5 minutes".into()).into(),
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

/// Every situation the screens tell apart is in the demo.
#[test]
fn the_glances_show_one_task_per_situation() {
    use honeypot_core::projection::{PlanKind, WaitReason};
    let client = MockClient::new();
    let glance = |id: &str| client.board_task(&TaskId::from(id)).unwrap().glance;
    let waits = |id: &str| -> Vec<_> { glance(id).agents.iter().filter_map(|a| a.wait).collect() };

    let big = glance(BIG_TASK);
    let kinds: Vec<_> = big.plans.iter().map(|p| p.kind).collect();
    assert_eq!(kinds, [PlanKind::Plan, PlanKind::Agent, PlanKind::Audit]);
    assert_eq!((big.plans[0].done, big.plans[0].total), (4, 7));
    assert_eq!(big.points.todo, 1);
    assert_eq!(big.points.next[0].number, 4);
    assert_eq!(big.lead.unwrap().id, "lot-5");
    assert_eq!(waits(BIG_TASK), [WaitReason::Children, WaitReason::Human]);

    assert_eq!(waits("t-dates"), [WaitReason::Permission]);
    assert_eq!(waits("t-docs"), [WaitReason::Quota]);
    assert_eq!(glance("t-quota").tests.unwrap().changes_since, 3);
    assert_eq!(glance("t-quota").plans[0].added, 3);
    assert!(glance("t-mails").plans.is_empty() && glance("t-mails").action.is_some());
    assert_eq!(glance("t-theme").points.to_check, 5);
    assert_eq!(glance("t-sync").points.todo, 2);
    assert!(glance("t-sync").agents.is_empty());
    assert_eq!(glance("t-journal").files.unwrap().count, 5);
}

#[test]
fn an_answer_puts_the_agent_back_to_work_in_its_glance() {
    let client = MockClient::new();
    let task = TaskId::from("t-csv");
    let wait = |client: &MockClient| client.board_task(&task).unwrap().glance.agents[0].wait;
    assert!(wait(&client).is_some());
    client
        .answer(
            &RequestId::from("req-question"),
            Answer::Reply("UTC".into()).into(),
        )
        .unwrap();
    assert_eq!(wait(&client), None);
}

/// The glance counts what only a document asks; its answer takes it away.
#[test]
fn the_questions_of_the_documents_are_in_the_glance() {
    use crate::results::{QuestionReply, ResultsClient};
    let client = MockClient::new();
    let task = TaskId::from(BIG_TASK);
    let asked = || client.board_task(&task).unwrap().glance.questions;
    assert_eq!(asked().count, 1);
    assert_eq!(
        asked().first.as_deref(),
        Some("Viser quel temps d'affichage ?")
    );
    let open = client.task_questions(&task).unwrap();
    let open = open.iter().find(|q| q.asked.answer.is_none()).unwrap();
    let reply = QuestionReply::Text("1 seconde".into());
    client
        .answer_question(&task, &open.document, &open.asked.question.id, &reply)
        .unwrap();
    assert_eq!(asked(), Default::default());
}
