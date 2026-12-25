use std::sync::atomic::{AtomicBool, Ordering};

use super::*;
use crate::mock::MockClient;

fn wait_changed(rx: &Receiver<ServiceEvent>) {
    loop {
        match rx.recv_timeout(Duration::from_secs(10)) {
            Ok(ServiceEvent::Changed) => return,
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
    let cached = CachedClient::new(Arc::new(MockDown(true.into())));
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
    let service = Arc::new(MockDown(false.into()));
    let cached = CachedClient::new(Arc::clone(&service) as Arc<dyn ServiceClient>);
    let events = cached.subscribe();
    let _ = cached.projects();
    wait_changed(&events);
    assert_eq!(cached.projects(), Ok(Vec::new()));

    service.0.store(true, Ordering::Relaxed);
    cached.read_again();
    let _ = cached.projects();
    let read = || cached.shared.state().queued.is_empty();
    while !read() {
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(cached.projects(), Ok(Vec::new()));
}

/// Answers its projects, or nothing at all when it is down.
struct MockDown(AtomicBool);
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
impl crate::PhonesClient for MockDown {}
impl ReviewClient for MockDown {}
impl LaunchPreviewClient for MockDown {}
impl CodeClient for MockDown {}
impl ConversationClient for MockDown {}
impl SignInClient for MockDown {}
impl crate::board::BoardClient for MockDown {}
impl GroupsClient for MockDown {}
impl VisitClient for MockDown {}
impl ResultsClient for MockDown {}
impl crate::PointsClient for MockDown {}
impl crate::GuideClient for MockDown {}
impl crate::TeamClient for MockDown {}
impl LogbookClient for MockDown {}
impl crate::AgentReviewClient for MockDown {}
impl crate::RolesClient for MockDown {}
impl crate::accounts::AccountsClient for MockDown {}
impl ServiceClient for MockDown {
    fn projects(&self) -> ClientResult<Vec<ProjectSummary>> {
        if self.0.load(Ordering::Relaxed) {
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
    fn approve_and_close(
        &self,
        _: &TaskId,
        _: &RequestId,
        _: Option<String>,
    ) -> ClientResult<Vec<ReleasedLine>> {
        unimplemented!()
    }
    fn reopen_task(&self, _: &ProjectId, _: &TaskId) -> ClientResult<()> {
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
        unimplemented!()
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
