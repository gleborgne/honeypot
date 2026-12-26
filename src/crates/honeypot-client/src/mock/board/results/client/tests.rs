use super::*;

fn target(task: &str) -> ResultTarget {
    ResultTarget {
        task: task.into(),
        execution: None,
        version: None,
    }
}

fn code<T: std::fmt::Debug>(answer: ClientResult<T>) -> String {
    match answer.unwrap_err() {
        ClientError::Api { code, .. } => code,
        other => panic!("{other:?}"),
    }
}

#[test]
fn every_kind_of_work_has_its_task() {
    let client = MockClient::new();
    let work = |task: &str| client.result(&target(task)).unwrap().facts.work;
    assert_eq!(work(BIG_TASK), Some(WorkKind::Audit));
    assert_eq!(work("t-schema"), Some(WorkKind::Plan));
    assert_eq!(work("t-theme"), Some(WorkKind::Screen));
    assert_eq!(work("t-docs"), Some(WorkKind::Analysis));
    assert_eq!(work("t-webhook"), Some(WorkKind::Correction));
    assert_eq!(work("t-perf"), Some(WorkKind::Failure));
    let said = client.result(&target("t-azure")).unwrap().facts;
    assert!(said.document.is_none() && said.stale.is_none() && said.said.is_some());
}

#[test]
fn a_run_and_a_version_keep_their_own_result() {
    let client = MockClient::new();
    let last = client.result(&target(BIG_TASK)).unwrap().facts;
    assert_eq!(last.stale, Some(3));
    assert_eq!((last.questions.open, last.questions.answered), (1, 2));
    let first = ResultTarget {
        version: Some(1),
        ..target(BIG_TASK)
    };
    let shown = client.result(&first).unwrap().facts.document.unwrap();
    assert_eq!((shown.version, shown.last_version), (1, 2));

    let older = ResultTarget {
        execution: Some(OLDER_EXEC.into()),
        ..target("t-journal")
    };
    let older = client.result(&older).unwrap().facts;
    assert_eq!(older.work, Some(WorkKind::Failure));
    assert!(older.document.is_none(), "the document of the other run");
    let unknown = ResultTarget {
        execution: Some("exec-none".into()),
        ..target("t-journal")
    };
    assert_eq!(code(client.result(&unknown)), "unknown_execution");
}

#[test]
fn an_old_version_shows_what_it_said_and_where_it_stands() {
    let client = MockClient::new();
    let task = TaskId::from(BIG_TASK);
    let versions = client
        .document_versions(&task, "audit-performance")
        .unwrap();
    let numbers: Vec<_> = versions.iter().map(|v| v.version).collect();
    assert_eq!(numbers, [2, 1]);
    let old = client.document_at(&task, "audit-performance", 1).unwrap();
    assert_eq!((old.shown_version, old.summary.version), (1, 2));
    assert_eq!(old.items.len(), 7);
    assert_eq!(old.summary.counts.todo, 7);
    assert_eq!(old.questions.len(), 1);
    assert_eq!(old.tracking.unwrap().items.len(), 9);

    assert_eq!(
        code(client.mark_read(&task, "audit-performance", 3)),
        "unknown_document_version"
    );
    client.mark_read(&task, "audit-performance", 2).unwrap();
    let read = client.document(&task, "audit-performance").unwrap().summary;
    assert_eq!(read.read_version, Some(2));
}

#[test]
fn an_edit_makes_a_version_and_refuses_an_old_base() {
    let client = MockClient::new();
    let task = TaskId::from("t-webhook");
    let edit = |based_on| DocumentEdit {
        content: "# Corrigé\n".into(),
        based_on,
        ..DocumentEdit::default()
    };
    let new = client
        .write_document(&task, "summary", &edit(Some(1)))
        .unwrap();
    assert_eq!(new.summary.version, 2);
    assert_eq!(new.text, "# Corrigé\n");
    assert_eq!(
        code(client.write_document(&task, "summary", &edit(Some(1)))),
        "document_changed"
    );
    let first = client.document_at(&task, "summary", 1).unwrap();
    assert!(first.text.starts_with("# Résumé"));
    let mine = client
        .write_document(&task, "mes-notes", &edit(None))
        .unwrap();
    assert_eq!(mine.summary.version, 1);
}

#[test]
fn an_answer_changes_until_an_agent_read_it() {
    let client = MockClient::new();
    let task = TaskId::from(BIG_TASK);
    let reply = |id: &str| QuestionReply::Option(id.into());
    let answer = |document: &str, id: &str, reply: &QuestionReply| {
        client.answer_question(&task, document, id, reply)
    };
    answer("audit-performance", "q2", &reply("2-5")).unwrap();
    let changed = answer("audit-performance", "q2", &reply("2")).unwrap();
    let given = changed.questions[1].answer.clone().unwrap();
    assert_eq!(given.option.as_deref(), Some("2"));
    assert_eq!(given.state, AnswerState::Waiting);
    assert_eq!(changed.summary.open_questions, 0);
    assert_eq!(
        code(answer("audit-performance", "q2", &reply("3"))),
        "invalid_answer"
    );
    assert_eq!(
        code(answer("plan-lots", "q1", &reply("fin"))),
        "answer_delivered"
    );
}

/// The demo answers as the service: no test may count on two calls.
#[test]
fn a_question_asked_twice_has_one_answer() {
    let task = TaskId::from("t-csv");
    let twice = || MockClient::new().with_a_question_asked_twice();
    let waits = |client: &MockClient| {
        let inbox = client.inbox().unwrap();
        inbox.iter().any(|d| d.id.as_str() == "req-question")
    };
    let given = |client: &MockClient| {
        let asked = client.document(&task, "plan").unwrap().questions.remove(0);
        asked
            .answer
            .map(|a| (a.option.or(a.text).unwrap(), a.state))
    };
    let request = RequestId::from("req-question");
    let say = |client: &MockClient, words: &str| {
        client.answer(&request, Answer::Reply(words.into()).into())
    };
    let write = |client: &MockClient, reply: QuestionReply| {
        client.answer_question(&task, "plan", "q1", &reply)
    };

    let client = twice();
    write(&client, QuestionReply::Option("o1".into())).unwrap();
    assert!(!waits(&client));
    let had = |words: &str| Some((words.to_owned(), AnswerState::Delivered));
    assert_eq!(given(&client), had("o1"));

    let client = twice();
    say(&client, "Both").unwrap();
    assert_eq!(given(&client), had("Both"));
    assert_eq!(
        code(write(&client, QuestionReply::Text("UTC".into()))),
        "answer_delivered"
    );

    let client = twice();
    let long = "é".repeat(4_001);
    assert_eq!(code(say(&client, &long)), "invalid_answer");
    assert_eq!(
        code(write(&client, QuestionReply::Text(long))),
        "invalid_answer"
    );
    assert!(waits(&client) && given(&client).is_none());
}

#[test]
fn every_reaction_can_be_taken_back() {
    let client = MockClient::new();
    let task = TaskId::from(BIG_TASK);
    let threads = client.thread(&task).unwrap().entries.len();
    let points = client.board_task(&task).unwrap().points.len();
    let notes = client.private_notes(&task).unwrap().len();
    let react = |kind, text: Option<&str>| {
        let reaction = Reaction {
            kind,
            version: 2,
            quote: "Les images".into(),
            text: text.map(Into::into),
        };
        client.react(&task, "audit-performance", &reaction)
    };
    assert_eq!(code(react(ReactionKind::Ask, None)), "invalid_reaction");
    let made: Vec<Made> = [
        react(ReactionKind::Note, None),
        react(ReactionKind::Ask, Some("Lesquelles ?")),
        react(ReactionKind::Review, Some("À revoir")),
        react(ReactionKind::Point, None),
    ]
    .into_iter()
    .map(|r| r.unwrap().made)
    .collect();
    assert_eq!(client.private_notes(&task).unwrap().len(), notes + 1);
    assert_eq!(client.thread(&task).unwrap().entries.len(), threads + 1);
    assert_eq!(client.board_task(&task).unwrap().points.len(), points + 2);
    for made in made.iter().rev() {
        client.undo_reaction(&task, made).unwrap();
    }
    assert_eq!(client.private_notes(&task).unwrap().len(), notes);
    assert_eq!(client.thread(&task).unwrap().entries.len(), threads);
    assert_eq!(client.board_task(&task).unwrap().points.len(), points);
}

#[test]
fn an_unpublished_file_is_published_or_ignored_once() {
    let client = MockClient::new();
    let task = TaskId::from("t-webhook");
    let files = client.orphans(&task, None).unwrap();
    assert_eq!(files.len(), 2);
    let made = client.publish_orphan(&task, None, &files[0]).unwrap();
    assert!(client.document(&task, &made.name).is_ok());
    client.ignore_orphan(&task, None, &files[1]).unwrap();
    assert!(client.orphans(&task, None).unwrap().is_empty());
    assert_eq!(
        code(client.ignore_orphan(&task, None, &files[1])),
        "unknown_orphan"
    );
    let result = client.result(&target("t-webhook")).unwrap().facts;
    assert_eq!(result.document.unwrap().name, "summary");
}
