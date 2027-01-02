//! Several accounts on one harness: which one works, and what follows when nothing is left of
//! it.

mod traces;

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::common::*;
use crate::engine::{DEV_SUMMARY, SOLO};
use honeypot_core::projection::{TranscriptItem, transcript};
use honeypot_core::{
    ChatId, ExecutionEvent, ExecutionId, ExecutionStatus, HarnessKind, LimitReport, SwitchCause,
};
use honeypot_engine::chat::{CHAT_AGENT, ChatSpec, default_chat_agent};
use honeypot_engine::scheduler::QuotaKey;
use honeypot_engine::{AccountHost, AccountUse, AccountUser, EngineError, WorkspaceMode};
use jiff::Timestamp;

const AGENT: &str = "dev-1";

/// Nothing is left in the middle of the work.
const EMPTY: &str = r#"
turns:
  - events:
      - { type: message, text: "Starting." }
      - { type: quota_exhausted }
"#;

const DONE: &str = "turns: [{ events: [{ type: message, text: Done. }] }]";

const WORK_STEP: &str = "
name: work
steps:
  - id: work
    type: agent
    agent: dev
";

/// The machine, `work` and `home`.
struct Accounts {
    known: Mutex<Vec<&'static str>>,
    default: Mutex<Option<&'static str>>,
    auto: AtomicBool,
    follows: AtomicBool,
    carried: Mutex<Vec<(String, String)>>,
}

impl Default for Accounts {
    fn default() -> Self {
        Self {
            known: Mutex::new(vec!["work", "home"]),
            default: Mutex::default(),
            auto: AtomicBool::new(false),
            follows: AtomicBool::new(true),
            carried: Mutex::default(),
        }
    }
}

fn account(id: &str) -> QuotaKey {
    QuotaKey::account(HarnessKind::Fake, id)
}

impl AccountHost for Accounts {
    fn limits_read(&self, _account: &QuotaKey, _report: LimitReport) {}

    fn default_account(&self, harness: HarnessKind) -> QuotaKey {
        match *self.default.lock().unwrap() {
            Some(id) => account(id),
            None => QuotaKey::harness(harness),
        }
    }

    fn account(&self, key: &QuotaKey) -> Option<AccountUse> {
        let Some(id) = &key.account else {
            return Some(AccountUse::default());
        };
        self.known
            .lock()
            .unwrap()
            .contains(&id.as_str())
            .then(|| AccountUse {
                name: Some(id.to_uppercase()),
                env: BTreeMap::from([("ACCOUNT".to_owned(), id.clone())]),
            })
    }

    fn next_account(&self, _: &QuotaKey, paused: &[(QuotaKey, Timestamp)]) -> Option<QuotaKey> {
        if !self.auto.load(Ordering::SeqCst) {
            return None;
        }
        let known = self.known.lock().unwrap();
        std::iter::once(QuotaKey::harness(HarnessKind::Fake))
            .chain(known.iter().map(|id| account(id)))
            .find(|key| !paused.iter().any(|(p, _)| p == key))
    }

    fn carry(&self, _session: &str, from: &QuotaKey, to: &QuotaKey) -> std::io::Result<bool> {
        self.carried
            .lock()
            .unwrap()
            .push((from.to_string(), to.to_string()));
        Ok(self.follows.load(Ordering::SeqCst))
    }
}

fn fixture(scripts: &[&str]) -> (Fixture, Arc<Accounts>) {
    let f = Fixture::no_repos(&[("dev", "")], &[("work", WORK_STEP), ("solo", SOLO)], None);
    for script in scripts {
        f.router.script("dev", script);
    }
    let host = Arc::new(Accounts::default());
    f.engine.set_account_host(host.clone());
    (f, host)
}

fn worked_under(f: &Fixture, agent: &str) -> Vec<Option<String>> {
    f.router
        .sessions_of(agent)
        .iter()
        .map(|s| s.env.get("ACCOUNT").cloned())
        .collect()
}

fn switches(f: &Fixture, id: &ExecutionId) -> Vec<(Option<String>, SwitchCause)> {
    f.journal(id)
        .iter()
        .filter_map(|e| match &e.event {
            ExecutionEvent::AccountSwitched(s) => {
                Some((s.to.as_ref().map(|to| to.name.clone()), s.cause))
            }
            _ => None,
        })
        .collect()
}

async fn until(what: &str, probe: impl Fn() -> bool) {
    let deadline = std::time::Instant::now() + TIMEOUT;
    while !probe() {
        assert!(std::time::Instant::now() < deadline, "never: {what}");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

async fn paused(f: &Fixture, id: &ExecutionId) {
    until("the pause", || {
        f.replay(id).status() == ExecutionStatus::PausedQuota
    })
    .await;
}

fn some(id: &str) -> Option<String> {
    Some(id.to_owned())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_next_account_goes_on_with_the_conversation() {
    let (f, host) = fixture(&[EMPTY, DONE]);
    host.auto.store(true, Ordering::SeqCst);
    let handle = f.start("work", WorkspaceMode::Worktree);
    let id = handle.id().clone();
    let state = finish(handle).await;
    assert_finished(&state, ExecutionStatus::Succeeded);

    let sessions = f.router.sessions_of("dev");
    assert_eq!(worked_under(&f, "dev"), [None, some("work")]);
    assert!(sessions[1].spec.resume.is_some());
    assert!(sessions[1].spec.other_account);
    let said = &sessions[1].prompts[0];
    assert!(said.contains("go on where you stopped"), "{said}");
    assert!(!said.contains(&sessions[0].prompts[0]), "it knows them");
    assert_eq!(
        *host.carried.lock().unwrap(),
        [("fake".to_owned(), "fake/work".to_owned())]
    );
    assert_eq!(switches(&f, &id), [(some("WORK"), SwitchCause::Exhausted)]);
    assert!(state.restores.is_empty(), "nothing of the work is lost");
    assert!(
        !f.journal(&id).iter().any(|e| matches!(
            e.event,
            ExecutionEvent::StatusChanged {
                status: ExecutionStatus::PausedQuota,
                ..
            }
        )),
        "no pause"
    );
    let items: Vec<_> = transcript(&f.journal(&id), AGENT)
        .into_iter()
        .map(|e| e.item)
        .collect();
    assert!(
        items
            .iter()
            .any(|i| matches!(i, TranscriptItem::OutOfCredit { account: None, .. }))
    );
    assert!(items.iter().any(|i| matches!(
        i,
        TranscriptItem::SessionStarted { account: Some(a), handover: false, .. } if a.name == "WORK"
    )));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn without_the_setting_the_run_waits_for_the_choice_of_the_human() {
    let (f, _) = fixture(&[EMPTY, DONE]);
    let handle = f.start("work", WorkspaceMode::Worktree);
    let id = handle.id().clone();
    paused(&f, &id).await;
    let session = f.engine.agent_session(&id, AGENT).unwrap();
    assert!(session.out_of_credit);
    assert_eq!(session.account, None);
    f.engine
        .send_message(&id, AGENT, "Mind the tests.".into(), false)
        .unwrap();

    let folder = f.folder_of(&id);
    assert!(matches!(
        f.engine.switch_account(&id, &folder, &account("nobody")),
        Err(EngineError::UnknownAccount(_))
    ));
    let machine = QuotaKey::harness(HarnessKind::Fake);
    assert!(!f.engine.switch_account(&id, &folder, &machine).unwrap());
    assert_eq!(f.router.sessions_of("dev").len(), 1);

    assert!(
        f.engine
            .switch_account(&id, &folder, &account("home"))
            .unwrap()
    );
    assert_finished(&finish(handle).await, ExecutionStatus::Succeeded);
    let sessions = f.router.sessions_of("dev");
    assert_eq!(worked_under(&f, "dev"), [None, some("home")]);
    assert!(sessions[1].spec.resume.is_some());
    assert!(sessions[1].prompts[0].ends_with("Mind the tests."));
    assert_eq!(switches(&f, &id), [(some("HOME"), SwitchCause::Human)]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn empty_accounts_are_tried_once_each() {
    let (f, host) = fixture(&[EMPTY, EMPTY, EMPTY, DONE]);
    host.auto.store(true, Ordering::SeqCst);
    let handle = f.start("work", WorkspaceMode::Worktree);
    let id = handle.id().clone();
    paused(&f, &id).await;
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert_eq!(
        worked_under(&f, "dev"),
        [None, some("work"), some("home")],
        "it stops there"
    );
    assert_eq!(f.engine.exhausted_accounts().len(), 3);

    f.engine.restore_quota(HarnessKind::Fake);
    assert_finished(&finish(handle).await, ExecutionStatus::Succeeded);
    assert_eq!(worked_under(&f, "dev").len(), 4);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn allowing_the_next_account_during_the_pause_is_enough() {
    let (f, host) = fixture(&[EMPTY, DONE]);
    let handle = f.start("work", WorkspaceMode::Worktree);
    paused(&f, handle.id()).await;
    host.auto.store(true, Ordering::SeqCst);
    f.engine.accounts_changed();
    assert_finished(&finish(handle).await, ExecutionStatus::Succeeded);
    assert_eq!(worked_under(&f, "dev"), [None, some("work")]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_conversation_that_cannot_follow_is_told_to_a_new_one() {
    let lost =
        "{ turns: [{ events: [{ type: message, text: Done. }] }], lost_sessions: true }".to_owned();
    for (follows, second) in [(false, DONE), (true, lost.as_str())] {
        let (f, host) = fixture(&[EMPTY, second]);
        host.auto.store(true, Ordering::SeqCst);
        host.follows.store(follows, Ordering::SeqCst);
        let handle = f.start("work", WorkspaceMode::Worktree);
        let id = handle.id().clone();
        assert_finished(&finish(handle).await, ExecutionStatus::Succeeded);
        let sessions = f.router.sessions_of("dev");
        let last = sessions.last().unwrap();
        assert_eq!(last.env["ACCOUNT"], "work");
        assert!(last.spec.resume.is_none());
        let said = &last.prompts[0];
        assert!(said.contains("You work under another account"), "{said}");
        assert!(said.contains("**You:**\n\nStarting."), "{said}");
        let first = sessions[0].prompts[0].trim_end();
        assert_eq!(said.matches(first).count(), 1, "{said}");
        assert!(transcript(&f.journal(&id), AGENT).iter().any(|e| matches!(
            &e.item,
            TranscriptItem::SessionStarted { handover: true, .. }
        )));
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_human_changes_the_account_before_the_limit() {
    let script = "
turns:
  - events:
      - { type: message, text: Working. }
      - { type: permission_requested, request_id: p1, tool: Bash, input: { command: npm test } }
  - events: [{ type: message, text: Again. }]
";
    let (f, _) = fixture(&[script, DONE]);
    let mut rx = f.engine.subscribe();
    let handle = f.start("work", WorkspaceMode::Worktree);
    let id = handle.id().clone();
    let request = next_journal(&mut rx, &id, |e| match e {
        ExecutionEvent::PermissionRequested { request, .. } => Some(request.clone()),
        _ => None,
    })
    .await;
    assert!(matches!(
        f.engine
            .account_users(&QuotaKey::harness(HarnessKind::Fake))[..],
        [AccountUser::Execution { .. }]
    ));
    let work = account("work");
    let folder = f.folder_of(&id);
    assert!(f.engine.switch_account(&id, &folder, &work).unwrap());
    assert_eq!(f.engine.account_users(&work).len(), 1);
    assert_eq!(f.router.sessions_of("dev").len(), 1, "the turn goes on");
    f.engine
        .send_message(&id, AGENT, "Then the docs.".into(), true)
        .unwrap();
    f.engine
        .answer_permission(&id, &request, honeypot_core::PermissionDecision::AllowOnce)
        .unwrap();
    assert_finished(&finish(handle).await, ExecutionStatus::Succeeded);
    assert_eq!(worked_under(&f, "dev"), [None, some("work")]);
    assert_eq!(
        f.router.sessions_of("dev")[1].prompts,
        ["Then the docs."],
        "the same conversation"
    );
    assert_eq!(f.engine.account_users(&work), []);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn new_work_starts_under_the_default_account_or_the_next() {
    let (f, host) = fixture(&[DONE]);
    *host.default.lock().unwrap() = Some("home");
    let handle = f.start("work", WorkspaceMode::Worktree);
    assert_finished(&finish(handle).await, ExecutionStatus::Succeeded);
    assert_eq!(worked_under(&f, "dev"), [some("home")]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_allowed_account_goes_before_the_fallback_agent() {
    let f = Fixture::new(
        &[
            ("dev", "fallback: dev-codex"),
            ("dev-codex", "harness: codex"),
        ],
        &[("solo", SOLO)],
        None,
    );
    f.router.script("dev", EMPTY);
    f.router.script("dev-codex", DEV_SUMMARY);
    let host = Arc::new(Accounts::default());
    host.auto.store(true, Ordering::SeqCst);
    f.engine.set_account_host(host);
    let handle = f.start("solo", WorkspaceMode::Worktree);
    let state = finish(handle).await;
    assert_finished(&state, ExecutionStatus::Succeeded);
    assert_eq!(
        worked_under(&f, "dev"),
        [None, some("work"), some("home")],
        "every account first"
    );
    assert_eq!(f.router.sessions_of("dev-codex").len(), 1);
}

// ---------------------------------------------------------------------------
// Chats
// ---------------------------------------------------------------------------

fn chat_spec(f: &Fixture, chat: &ChatId) -> ChatSpec {
    ChatSpec {
        read_only: false,
        project: f.project(),
        chat: chat.clone(),
        home: f.config_root.join("projects").join(PROJECT),
        repos: vec![f.repo.clone()],
        agent: default_chat_agent(HarnessKind::Fake, None),
    }
}

async fn said(f: &Fixture, chat: &ChatId, text: &str) {
    until(text, || times_said(f, chat, text) > 0).await;
}

fn times_said(f: &Fixture, chat: &ChatId, text: &str) -> usize {
    let path = f.layout.chat_events(&f.project(), chat);
    let events = honeypot_store::read_from::<ExecutionEvent>(&path, 1).unwrap();
    let said =
        |e: &ExecutionEvent| matches!(e, ExecutionEvent::AgentMessage { text: t, .. } if t == text);
    events.iter().filter(|e| said(&e.event)).count()
}

async fn chat_out_of_credit(f: &Fixture, chat: &ChatId) {
    until("the chat without credit", || {
        f.engine.chat_session(chat).is_some_and(|s| s.out_of_credit)
    })
    .await;
}

fn chats(scripts: &[&str]) -> (Fixture, Arc<Accounts>, ChatId) {
    let (f, host) = fixture(&[]);
    for script in scripts {
        f.router.script(CHAT_AGENT, script);
    }
    (f, host, ChatId::new())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_chat_waits_then_goes_on_under_the_chosen_account() {
    let (f, _, chat) = chats(&[EMPTY, DONE]);
    let spec = chat_spec(&f, &chat);
    f.engine
        .send_chat_message(spec.clone(), "Hi".into(), false)
        .await
        .unwrap();
    chat_out_of_credit(&f, &chat).await;
    let work = account("work");
    assert!(f.engine.switch_chat_account(spec, &work).await.unwrap());
    said(&f, &chat, "Done.").await;
    assert_eq!(worked_under(&f, CHAT_AGENT), [None, some("work")]);
    let sessions = f.router.sessions_of(CHAT_AGENT);
    assert!(sessions[1].spec.resume.is_some() && sessions[1].spec.other_account);
    let info = f.engine.chat_session(&chat).unwrap();
    assert!(!info.out_of_credit);
    assert_eq!(info.account.unwrap().name, "WORK");
    assert_eq!(f.engine.account_users(&work).len(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn writing_to_a_chat_without_credit_tries_again() {
    let (f, _, chat) = chats(&[EMPTY, DONE]);
    let spec = chat_spec(&f, &chat);
    f.engine
        .send_chat_message(spec.clone(), "Hi".into(), false)
        .await
        .unwrap();
    chat_out_of_credit(&f, &chat).await;
    f.engine
        .send_chat_message(spec, "Try again".into(), false)
        .await
        .unwrap();
    said(&f, &chat, "Done.").await;
    assert_eq!(worked_under(&f, CHAT_AGENT), [None, None]);
    let sessions = f.router.sessions_of(CHAT_AGENT);
    assert!(sessions[1].prompts[0].ends_with("Try again"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_chat_takes_the_next_account_and_tells_a_new_conversation() {
    let lost = "{ turns: [{ events: [{ type: message, text: Done. }] }], lost_sessions: true }";
    for (follows, second) in [(false, DONE), (true, lost)] {
        let (f, host, chat) = chats(&[EMPTY, second]);
        host.auto.store(true, Ordering::SeqCst);
        host.follows.store(follows, Ordering::SeqCst);
        f.engine
            .send_chat_message(chat_spec(&f, &chat), "Hi".into(), false)
            .await
            .unwrap();
        said(&f, &chat, "Done.").await;
        let sessions = f.router.sessions_of(CHAT_AGENT);
        let last = sessions.last().unwrap();
        assert_eq!(last.env["ACCOUNT"], "work");
        assert!(last.spec.resume.is_none());
        assert!(last.prompts[0].contains("You work under another account"));
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_idle_chat_changes_account_and_comes_back_when_it_is_removed() {
    let (f, host, chat) = chats(&[DONE]);
    let spec = chat_spec(&f, &chat);
    let send = |text: &str| f.engine.send_chat_message(spec.clone(), text.into(), false);
    let sessions = |n: usize| {
        let f = &f;
        async move {
            until("another session", || {
                let all = f.router.sessions_of(CHAT_AGENT);
                all.len() == n && all[n - 1].prompts.len() == 1
            })
            .await;
            // The agent has the message just before the chat is busy: its answer comes after.
            until("the end of the turn", || {
                let chat = chat_id(f);
                times_said(f, &chat, "Done.") == n
                    && f.engine.chat_session(&chat).is_none_or(|s| !s.busy)
            })
            .await;
        }
    };
    // The chat before its first message.
    let work = account("work");
    assert!(
        f.engine
            .switch_chat_account(spec.clone(), &work)
            .await
            .unwrap()
    );
    send("One").await.unwrap();
    sessions(1).await;
    assert!(
        f.engine
            .switch_chat_account(spec.clone(), &account("home"))
            .await
            .unwrap()
    );
    send("Two").await.unwrap();
    sessions(2).await;
    f.engine.stop_chat(&chat);
    until("the end of the chat", || {
        f.engine.chat_session(&chat).is_none()
    })
    .await;
    host.known.lock().unwrap().retain(|id| *id != "home");
    send("Three").await.unwrap();
    sessions(3).await;
    assert_eq!(
        worked_under(&f, CHAT_AGENT),
        [some("work"), some("home"), None]
    );
}

/// The only chat of the fixture.
fn chat_id(f: &Fixture) -> ChatId {
    let dir = f
        .layout
        .chat_events(&f.project(), &ChatId::from("x".to_owned()));
    let chats = dir.parent().unwrap().parent().unwrap();
    let entry = std::fs::read_dir(chats).unwrap().next().unwrap().unwrap();
    ChatId::from(entry.file_name().into_string().unwrap())
}
