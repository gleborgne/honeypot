use std::sync::Barrier;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use super::results::{ResultsKey, ResultsValue};
use super::*;
use crate::board::BoardClient;
use crate::mock::MockClient;

mod reads;

fn wait_changed(rx: &Receiver<ServiceEvent>) {
    loop {
        match rx.recv_timeout(Duration::from_secs(10)) {
            Ok(ServiceEvent::Changed | ServiceEvent::Ready) => return,
            Ok(_) => {}
            Err(e) => panic!("no Changed event: {e}"),
        }
    }
}

#[test]
fn first_read_loads_in_the_background_then_answers_from_the_snapshot() {
    let mock = Arc::new(MockClient::new());
    let expected = mock.kanban().unwrap();
    let cached = CachedClient::new(mock);
    let events = cached.subscribe();

    assert_eq!(cached.kanban(), Err(ClientError::Loading));
    wait_changed(&events);
    assert_eq!(cached.kanban().unwrap(), expected);
}

#[test]
fn the_record_of_a_run_does_not_wait_for_its_details() {
    let cached = CachedClient::new(Arc::new(MockClient::new()));
    let events = cached.subscribe();
    let task = TaskId::from("t-theme");
    assert_eq!(cached.execution_record(&task), Err(ClientError::Loading));
    wait_changed(&events);
    assert!(cached.execution_record(&task).unwrap().is_some());
    // The details are another read, that nobody asked for.
    let state = cached.shared.state();
    assert!(!state.entries.contains_key(&Key::Execution(task.clone())));
    assert!(!state.queued.contains(&Key::Execution(task)));
}

#[test]
fn copying_a_snapshot_leaves_the_cache_unlocked() {
    let cached = CachedClient {
        inner: Arc::new(MockClient::new()),
        shared: Arc::default(),
    };
    cached.shared.state().entries.insert(
        Key::Kanban,
        Entry {
            generation: 0,
            stale: false,
            asked: 0,
            used: Instant::now(),
            fetched: Instant::now(),
            value: Arc::new(Ok(Value::Kanban(Vec::new()))),
        },
    );
    cached
        .read(Key::Kanban, |_| {
            assert!(cached.shared.state.try_lock().is_ok());
            Some(())
        })
        .unwrap();
}

#[test]
fn places_ignore_event_bursts_but_refresh_after_explicit_writes() {
    let cached = CachedClient {
        inner: Arc::new(MockClient::new()),
        shared: Arc::default(),
    };
    let task = TaskId::new();
    let key = Key::Places(task.clone());
    cached.shared.state().entries.insert(
        key.clone(),
        Entry {
            generation: 0,
            stale: false,
            asked: 0,
            used: Instant::now(),
            fetched: Instant::now(),
            value: Arc::new(Ok(Value::Places(Vec::new()))),
        },
    );
    cached.shared.state().generation += 10;
    cached.places(&task).unwrap();
    assert!(cached.shared.state().queue.is_empty());
    cached.wrote(Ok(())).unwrap();
    cached.places(&task).unwrap();
    assert_eq!(cached.shared.state().queue.front(), Some(&key));
}

#[test]
fn concurrent_board_reads_share_one_result_until_invalidation() {
    let shared = Shared::default();
    let calls = AtomicU32::new(0);
    std::thread::scope(|scope| {
        for _ in 0..3 {
            scope.spawn(|| {
                let batch = shared.board_reads(0);
                let _ = batch.tasks.get_or_init(|| {
                    calls.fetch_add(1, Ordering::Relaxed);
                    Err(ClientError::Loading)
                });
            });
        }
    });
    assert_eq!(calls.load(Ordering::Relaxed), 1);
    shared.invalidate();
    let next = shared.board_reads(shared.state().generation);
    assert!(next.tasks.get().is_none());
    assert!(!Arc::ptr_eq(&next, &shared.board_reads(0)));
}

#[test]
fn writes_go_through_and_invalidate() {
    let mock = Arc::new(MockClient::new());
    let cached = CachedClient::new(Arc::clone(&mock) as Arc<dyn ServiceClient>);
    let events = cached.subscribe();
    let _ = cached.inbox();
    wait_changed(&events);
    let before = cached.inbox().unwrap();
    let first = before.first().expect("the mock has decisions").id.clone();

    cached.answer(&first, Answer::Deny.into()).unwrap();
    // The stale value is shown until the refetch lands, then `Changed` announces the new one.
    let after = mock.inbox().unwrap();
    assert_ne!(after, before);
    while cached.inbox().unwrap() != after {
        wait_changed(&events);
    }
}

#[test]
fn a_review_read_now_is_the_one_the_next_readers_get() {
    let mock = Arc::new(MockClient::new());
    let cached = CachedClient::new(Arc::clone(&mock) as Arc<dyn ServiceClient>);
    let task = TaskId::from("t-theme");
    assert_eq!(cached.review(&task), Err(ClientError::Loading));
    let now = cached.review_now(&task).unwrap();
    assert_eq!(now, mock.review(&task).unwrap());
    assert_eq!(cached.review(&task).unwrap(), now);
}

#[test]
fn errors_are_kept_and_retried() {
    let cached = CachedClient::new(Arc::new(MockDown::new(true)));
    let events = cached.subscribe();
    assert_eq!(cached.projects(), Err(ClientError::Loading));
    wait_changed(&events);
    assert_eq!(
        cached.projects(),
        Err(ClientError::Unavailable("down".into()))
    );
}

#[test]
fn what_was_read_stays_while_the_service_is_away() {
    let service = Arc::new(MockDown::new(false));
    let cached = CachedClient::new(Arc::clone(&service) as Arc<dyn ServiceClient>);
    let events = cached.subscribe();
    let _ = cached.projects();
    wait_changed(&events);
    assert_eq!(cached.projects(), Ok(Vec::new()));

    service.down.store(true, Ordering::Relaxed);
    cached.read_again();
    let _ = cached.projects();
    let read = || cached.shared.state().queued.is_empty();
    while !read() {
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(cached.projects(), Ok(Vec::new()));
}

#[test]
fn what_is_written_while_it_is_read_is_read_again() {
    let service = Arc::new(MockDown {
        down: false.into(),
        hold: Some(Barrier::new(2)),
        ..MockDown::new(false)
    });
    let cached = CachedClient::new(Arc::clone(&service) as Arc<dyn ServiceClient>);
    let events = cached.subscribe();
    let _ = cached.projects();
    let hold = service.hold.as_ref().unwrap();
    // The worker is inside the first read: the write lands after what it saw.
    hold.wait();
    cached.wrote_only(Key::Projects, Ok(())).unwrap();
    hold.wait();
    wait_changed(&events);
    assert_eq!(service.asked.load(Ordering::Relaxed), 2);
}

/// The review is asked for now, then again in the background before that ends. `first`: which of
/// the two ends first.
fn two_reads_of_a_review(first: usize) -> (ReviewView, ReviewView) {
    let service = Arc::new(MockDown::new(false));
    let cached = CachedClient::new(Arc::clone(&service) as Arc<dyn ServiceClient>);
    let cached = &cached;
    let events = cached.subscribe();
    let task = TaskId::from("t-theme");
    let of = &task;
    let now = thread::scope(|scope| {
        let now = scope.spawn(move || cached.review_now(of).unwrap());
        service.gates[0].wait();
        assert_eq!(cached.review(of), Err(ClientError::Loading));
        service.gates[1].wait();
        service.gates[first].wait();
        match first {
            0 => {
                let now = now.join().unwrap();
                service.gates[1].wait();
                wait_changed(&events);
                now
            }
            _ => {
                wait_changed(&events);
                service.gates[0].wait();
                now.join().unwrap()
            }
        }
    });
    (now, cached.review(&task).unwrap())
}

#[test]
fn the_read_that_started_last_wins_whichever_ends_first() {
    let titles = |first| {
        let (now, kept) = two_reads_of_a_review(first);
        (now.title, kept.title)
    };
    assert_eq!(titles(0), ("now".into(), "later".into()));
    // Nobody is given the older one once the newer one is known.
    assert_eq!(titles(1), ("later".into(), "later".into()));
}

#[test]
fn the_past_versions_of_documents_do_not_pile_up() {
    let mock = MockClient::new();
    let (task, name) = (mock.board().unwrap().into_iter())
        .find_map(|task| {
            let documents = mock.documents(&task.id).ok()?;
            Some((task.id, documents.first()?.name.clone()))
        })
        .unwrap();
    let mut document = mock.document_at(&task, &name, 1).unwrap();
    document.text = "a".repeat(worker::OLD_VERSIONS / 4);
    let key = |version| Key::Results(ResultsKey::DocumentAt(task.clone(), "plan".into(), version));
    let mut state = State::default();
    let start = Instant::now();
    for version in 1..=10 {
        let value = ResultsValue::DocumentAt(Box::new(document.clone()));
        let entry = Entry {
            generation: 0,
            stale: false,
            asked: 0,
            used: Instant::now(),
            fetched: start + Duration::from_secs(u64::from(version)),
            value: Arc::new(Ok(Value::Results(value))),
        };
        state.entries.insert(key(version), entry);
        state.forget_old_versions();
    }
    let kept = (1..=10).filter(|v| state.entries.contains_key(&key(*v)));
    assert_eq!(kept.collect::<Vec<_>>(), [7, 8, 9, 10]);
}

/// Answers its projects, or nothing at all when it is down.
struct MockDown {
    down: AtomicBool,
    /// The first read waits there twice: once it began, and before it answers.
    hold: Option<Barrier>,
    asked: AtomicU32,
    /// The reads of a review, "now" then "later": each waits at its gate like `hold`.
    gates: [Barrier; 2],
}

impl MockDown {
    /// The review of the demo under a title that says which read brought it.
    fn review_called(&self, gate: usize) -> ClientResult<ReviewView> {
        self.gates[gate].wait();
        self.gates[gate].wait();
        let mut review = MockClient::new().review(&TaskId::from("t-theme"))?;
        review.title = ["now", "later"][gate].into();
        Ok(review)
    }

    fn new(down: bool) -> Self {
        Self {
            down: down.into(),
            hold: None,
            asked: 0.into(),
            gates: [Barrier::new(2), Barrier::new(2)],
        }
    }
}
crate::config::unavailable_config_client!(MockDown);
impl LifecycleClient for MockDown {
    fn task_info(&self, _: &TaskId) -> ClientResult<TaskInfo> {
        unimplemented!()
    }
    fn execution_by_id(&self, _: &TaskId, _: &ExecutionId) -> ClientResult<ExecutionView> {
        unimplemented!()
    }
    fn quotas(&self) -> ClientResult<Vec<QuotaState>> {
        unimplemented!()
    }
    fn cancel_execution(&self, _: &ExecutionId) -> ClientResult<()> {
        unimplemented!()
    }
    fn rewind(&self, _: &ExecutionId, _: &str, _: bool) -> ClientResult<()> {
        unimplemented!()
    }
    fn retry_quota(&self, _: &str) -> ClientResult<()> {
        unimplemented!()
    }
}
impl TaskAttachmentClient for MockDown {}
impl PlacesClient for MockDown {}
impl crate::ProjectSheetClient for MockDown {}
impl crate::PhonesClient for MockDown {}
impl ReviewClient for MockDown {
    fn review_now(&self, _: &TaskId) -> ClientResult<ReviewView> {
        self.review_called(0)
    }
}
impl LaunchPreviewClient for MockDown {}
impl CodeClient for MockDown {}
impl ConversationClient for MockDown {}
impl SignInClient for MockDown {}
impl crate::board::BoardClient for MockDown {}
impl GroupsClient for MockDown {}
impl crate::UpdateClient for MockDown {}
impl TriesClient for MockDown {}
impl VisitClient for MockDown {}
impl ResultsClient for MockDown {}
impl crate::PointsClient for MockDown {}
impl crate::GuideClient for MockDown {}
impl crate::TeamClient for MockDown {}
impl LogbookClient for MockDown {}
impl crate::AgentReviewClient for MockDown {}
impl crate::RolesClient for MockDown {}
impl crate::TicketsClient for MockDown {}
impl crate::accounts::AccountsClient for MockDown {}
impl ServiceClient for MockDown {
    fn projects(&self) -> ClientResult<Vec<ProjectSummary>> {
        let first = self.asked.fetch_add(1, Ordering::Relaxed) == 0;
        if let Some(hold) = self.hold.as_ref().filter(|_| first) {
            hold.wait();
            hold.wait();
        }
        if self.down.load(Ordering::Relaxed) {
            return Err(ClientError::Unavailable("down".into()));
        }
        Ok(Vec::new())
    }
    fn addable_projects(&self) -> ClientResult<Vec<ProjectId>> {
        unimplemented!()
    }
    fn add_project(&self, _: &ProjectId) -> ClientResult<()> {
        unimplemented!()
    }
    fn remove_project(&self, _: &ProjectId) -> ClientResult<()> {
        unimplemented!()
    }
    fn counters(&self) -> ClientResult<Counters> {
        unimplemented!()
    }
    fn kanban(&self) -> ClientResult<Vec<TaskCard>> {
        unimplemented!()
    }
    fn closed_tasks(&self) -> ClientResult<Vec<ClosedTask>> {
        unimplemented!()
    }
    fn close_task(&self, _: &ProjectId, _: &TaskId) -> ClientResult<Vec<ReleasedLine>> {
        unimplemented!()
    }
    fn reopen_task(&self, _: &ProjectId, _: &TaskId) -> ClientResult<()> {
        unimplemented!()
    }
    fn snooze_task(&self, _: &TaskId, _: u32) -> ClientResult<()> {
        unimplemented!()
    }
    fn unsnooze_task(&self, _: &TaskId) -> ClientResult<()> {
        unimplemented!()
    }
    fn pin_task(&self, _: &TaskId, _: bool) -> ClientResult<()> {
        unimplemented!()
    }
    fn task_fields(&self, _: &TaskId) -> ClientResult<TaskFields> {
        unimplemented!()
    }
    fn start_execution(&self, _: &TaskId, _: LaunchOptions) -> ClientResult<ExecutionId> {
        unimplemented!()
    }
    fn execution(&self, _: &TaskId) -> ClientResult<Option<ExecutionView>> {
        unimplemented!()
    }
    fn control(&self, _: &ExecutionId, _: ControlAction) -> ClientResult<()> {
        unimplemented!()
    }
    fn send_message(
        &self,
        _: &ExecutionId,
        _: &str,
        _: OutgoingMessage,
    ) -> ClientResult<MessageDelivery> {
        unimplemented!()
    }
    fn sessions(&self, _: &ExecutionId) -> ClientResult<Vec<AgentSession>> {
        unimplemented!()
    }
    fn transcript(&self, _: &ExecutionId, _: &str) -> ClientResult<AgentTranscript> {
        unimplemented!()
    }
    fn log(&self, _: &ExecutionId) -> ClientResult<Vec<LogEntry>> {
        unimplemented!()
    }
    fn diff(&self, _: &ExecutionId) -> ClientResult<DiffData> {
        unimplemented!()
    }
    fn artifact(&self, _: &ExecutionId, _: &str) -> ClientResult<String> {
        unimplemented!()
    }
    fn inbox(&self) -> ClientResult<Vec<Decision>> {
        unimplemented!()
    }
    fn answer(&self, _: &RequestId, _: AnswerRequest) -> ClientResult<()> {
        unimplemented!()
    }
    fn review(&self, _: &TaskId) -> ClientResult<ReviewView> {
        self.review_called(1)
    }
    fn orchestrations(&self) -> ClientResult<Vec<OrchestrationSummary>> {
        unimplemented!()
    }
    fn agents(&self, _: Option<&ProjectId>) -> ClientResult<Vec<AgentDetail>> {
        unimplemented!()
    }
    fn reload_catalog(&self) -> ClientResult<()> {
        unimplemented!()
    }
    fn project_settings(&self, _: &ProjectId) -> ClientResult<ProjectSettings> {
        unimplemented!()
    }
    fn chats(&self, _: &ProjectId) -> ClientResult<Vec<ChatSummary>> {
        unimplemented!()
    }
    fn chat(&self, _: &ChatId) -> ClientResult<ChatDetail> {
        unimplemented!()
    }
    fn create_chat(&self, _: &ProjectId, _: NewChat) -> ClientResult<ChatId> {
        unimplemented!()
    }
    fn stop_chat(&self, _: &ChatId) -> ClientResult<()> {
        unimplemented!()
    }
    fn delete_chat(&self, _: &ChatId) -> ClientResult<()> {
        unimplemented!()
    }
    fn attachment(&self, _: &AttachmentSource, _: &str) -> ClientResult<Vec<u8>> {
        unimplemented!()
    }
    fn send_chat(&self, _: &ChatId, _: OutgoingMessage) -> ClientResult<MessageDelivery> {
        unimplemented!()
    }
    fn answer_chat(&self, _: &ChatId, _: &RequestId, _: bool) -> ClientResult<()> {
        unimplemented!()
    }
    fn subscribe(&self) -> Receiver<ServiceEvent> {
        channel().1
    }
}

#[test]
fn the_agent_tab_shares_the_cached_transcript() {
    let cached = CachedClient {
        inner: Arc::new(MockClient::new()),
        shared: Arc::default(),
    };
    let id = ExecutionId::from("run");
    let saved = Arc::new(AgentTranscript {
        has_older: false,
        agent: "dev".into(),
        live: None,
        conversation: Default::default(),
        entries: Vec::new(),
    });
    cached.shared.state().entries.insert(
        Key::Transcript(id.clone(), "dev".into()),
        Entry {
            generation: 0,
            stale: false,
            asked: 0,
            used: Instant::now(),
            fetched: Instant::now(),
            value: Arc::new(Ok(Value::Transcript(saved.clone()))),
        },
    );
    let shared = cached.shared_transcript(&id, "dev").unwrap();
    assert!(Arc::ptr_eq(&saved, &shared));
    assert_eq!(cached.transcript(&id, "dev").unwrap(), *saved);
}

#[test]
fn the_detail_budget_preserves_global_snapshots_and_pending_reads() {
    let mut state = State::default();
    let pending = Key::Log("pending".into());
    state.queued.insert(pending.clone());
    let keys = [Key::Kanban, pending.clone()]
        .into_iter()
        .chain((0..110).map(|i| Key::Log(format!("run-{i}").into())));
    for key in keys {
        state.entries.insert(
            key,
            Entry {
                generation: 0,
                stale: false,
                asked: 0,
                fetched: Instant::now(),
                used: Instant::now() - Duration::from_secs(3),
                value: Arc::new(Err(ClientError::Loading)),
            },
        );
        state.trim_details();
    }
    assert_eq!(state.entries.len(), 97);
    assert!(state.entries.contains_key(&pending));
    assert!(state.entries.contains_key(&Key::Kanban));
    assert!(!state.entries.contains_key(&Key::Log("run-0".into())));
}

#[test]
fn a_sent_message_is_in_the_conversation_as_soon_as_the_call_returns() {
    let cached = CachedClient::new(Arc::new(MockClient::new()));
    let events = cached.subscribe();
    let task = TaskId::from("t-mails");
    let read = |cached: &CachedClient| loop {
        match cached.thread(&task) {
            Err(ClientError::Loading) => wait_changed(&events),
            thread => return thread.unwrap(),
        }
    };
    let before = read(&cached).entries.len();
    let message = OutgoingMessage {
        text: "One more thing".into(),
        ..Default::default()
    };
    cached.write_to_task(&task, message, None).unwrap();
    assert!(cached.thread(&task).unwrap().entries.len() > before);
}

#[test]
fn a_conversation_does_not_wait_for_the_slow_reads() {
    let mut state = State::default();
    let talk = Key::Recent(ExecutionId::from("run"), "a".into(), 30);
    state
        .queue
        .extend([Key::Projects, talk.clone(), Key::Board]);
    assert_eq!(state.next(Lane::Talks), Some(talk));
    assert_eq!(state.next(Lane::Talks), None, "the rest is for the others");
    assert_eq!(state.next(Lane::Rest), Some(Key::Projects));
}

#[test]
fn active_suffix_overtakes_background_reads_without_duplicating_work() {
    let cached = CachedClient {
        inner: Arc::new(MockClient::new()),
        shared: Arc::default(),
    };
    let id = ExecutionId::from("run");
    let read = |agent| {
        assert!(matches!(
            cached.shared_recent_transcript(&id, agent, 30),
            Err(ClientError::Loading)
        ));
    };
    let _ = cached.projects();
    read("a");
    read("b");
    read("a");
    with_thread_priority(false, None, || read("b"));
    let key = Key::Recent(id.clone(), "a".into(), 30);
    assert_eq!(cached.shared.state().queue.pop_front(), Some(key));
    read("a");
    assert_eq!(cached.shared.state().queue.len(), 2);
    assert_eq!(
        cached.shared.state().queue.front(),
        Some(&Key::Recent(id, "b".into(), 30))
    );
}
