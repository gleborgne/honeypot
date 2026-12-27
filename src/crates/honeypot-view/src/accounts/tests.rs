use honeypot_client::board::BoardClient;
use honeypot_client::mock::MockClient;
use honeypot_client::{AccountsClient, ServiceClient, SignInFlow};
use honeypot_core::{ChatId, StepId, TaskId};

use super::*;

const UTC: TimeZone = TimeZone::UTC;

fn claude(client: &MockClient) -> HarnessAccounts {
    client.accounts().unwrap().harnesses.remove(0)
}

fn started(account: Option<&str>, handover: bool) -> TranscriptEntry {
    TranscriptEntry {
        seq: 1,
        ts: Timestamp::UNIX_EPOCH,
        item: TranscriptItem::SessionStarted {
            step: StepId::from("s"),
            name: "dev".into(),
            harness: HarnessKind::Claude,
            model: None,
            account: account.map(|name| AccountRef {
                id: name.to_lowercase(),
                name: name.into(),
            }),
            handover,
        },
    }
}

#[test]
fn an_account_offers_what_can_be_done_with_it() {
    let client = MockClient::new();
    let rows = account_rows(&claude(&client));
    assert!(rows[0].machine && rows[0].is_default && rows[0].sign_out);
    assert_eq!((rows[0].up, rows[0].down), (false, true));
    assert!(!rows[1].machine && rows[1].up && !rows[1].down);
    client.sign_out_account("claude/pro").unwrap();
    let mut harness = claude(&client);
    assert!(account_rows(&harness)[1].sign_in);
    assert_eq!(harness_note(&harness), None);
    // A key counts for all of them: signing in would change nothing.
    harness.external = Some("api_key".into());
    assert!(
        account_rows(&harness)
            .iter()
            .all(|r| !r.sign_in && !r.sign_out)
    );
    assert!(harness_note(&harness).is_some());
    let antigravity = client.accounts().unwrap().harnesses.pop().unwrap();
    assert_eq!(harness_note(&antigravity), Some(tr("ui.accounts.single")));
}

#[test]
fn a_name_is_short_and_free() {
    let harness = claude(&MockClient::new());
    assert_eq!(name_problem(&harness, "Work", None), None);
    assert!(name_problem(&harness, "  ", None).is_some());
    assert!(name_problem(&harness, &"a".repeat(33), None).is_some());
    assert!(name_problem(&harness, "pro", None).is_some());
    // Its own name, written another way.
    assert_eq!(name_problem(&harness, "PRO", Some("claude/pro")), None);
}

#[test]
fn a_run_without_credit_offers_the_other_accounts() {
    honeypot_i18n::set_locale("en");
    let client = MockClient::new();
    let now = Timestamp::now();
    let run = |client: &MockClient| {
        let task = TaskId::from("t-docs");
        client.task_agents(&task).unwrap().remove(0)
    };
    let found = |client: &MockClient| {
        run_out_of_credit(&client.accounts().unwrap(), &run(client), now, &UTC)
    };
    let out = found(&client);
    assert_eq!(out.len(), 1);
    assert!(
        out[0]
            .title
            .starts_with("Claude · Account of this machine has no credit left"),
        "{}",
        out[0].title
    );
    assert_eq!(out[0].others.len(), 1);
    let other = &out[0].others[0];
    assert_eq!((other.name.as_str(), other.ready), ("Pro", true));
    assert_eq!(other.level, "28% used");

    // Signed out, it is still there, but nothing can go on with it.
    client.sign_out_account("claude/pro").unwrap();
    let out = found(&client);
    assert!(!out[0].others[0].ready);
    assert_eq!(out[0].help, tr("ui.accounts.out.all"));
    client.remove_account("claude/pro").unwrap();
    let out = found(&client);
    assert_eq!(out[0].help, tr("ui.accounts.out.wait"));
    assert!(out[0].title.starts_with("Claude has no credit left"));
}

#[test]
fn a_run_that_changed_its_account_says_nothing_any_more() {
    let client = MockClient::new();
    let run = client.task_agents(&TaskId::from("t-docs")).unwrap();
    let execution = run[0].execution.clone();
    client.switch_run_account(&execution, "claude/pro").unwrap();
    let run = client.task_agents(&TaskId::from("t-docs")).unwrap();
    let view = client.accounts().unwrap();
    let now = Timestamp::now();
    assert!(run_out_of_credit(&view, &run[0], now, &UTC).is_empty());
    assert_eq!(
        run_quota(&view, &run[0], "claude").as_deref(),
        Some("claude/pro")
    );
    // Not started yet: the account of new work.
    assert_eq!(run_quota(&view, &run[0], "codex").as_deref(), Some("codex"));
}

#[test]
fn only_a_run_that_waits_for_credit_is_said_to_be_stopped() {
    let client = MockClient::new();
    let mut tasks = client.board().unwrap();
    let docs = tasks.iter_mut().find(|t| t.id.as_str() == "t-docs");
    let docs = docs.unwrap();
    let run = docs.latest_execution.clone().unwrap();
    assert!(stopped_by_credit(docs, &run));
    assert!(!stopped_by_credit(docs, &"another-run".into()));
    // Its account is empty, but the agent has what it needs and works.
    docs.status = Some(ExecutionStatus::Running);
    docs.glance.agents.clear();
    assert!(!stopped_by_credit(docs, &run));
}

#[test]
fn a_chat_without_credit_says_it() {
    let client = MockClient::new();
    let view = client.accounts().unwrap();
    let out = |chat: &str| {
        let detail = client.chat(&ChatId::from(chat)).unwrap();
        let quota = detail.conversation.quota.as_deref();
        chat_out_of_credit(&view, quota, detail.live.as_ref(), Timestamp::now(), &UTC)
    };
    assert_eq!(out("chat-mobile").unwrap().quota, "claude");
    assert_eq!(out("chat-quotas"), None);
}

#[test]
fn the_bar_speaks_of_the_sign_in_that_matters_most() {
    let client = MockClient::new();
    let asks = || sign_in_asks(&client.accounts().unwrap(), true);
    let quotas =
        |asks: Vec<SignInAsk>| -> Vec<String> { asks.into_iter().map(|ask| ask.quota).collect() };
    assert_eq!(quotas(asks()), ["claude"]);
    client.sign_out_account("claude/pro").unwrap();
    assert_eq!(quotas(asks()), ["claude", "claude/pro"]);

    let ask = |quota: &str, usual| SignInAsk {
        quota: quota.into(),
        name: quota.into(),
        usual,
    };
    let status = |signed_in, waiting_agents, state| SignInStatus {
        signed_in: Some(signed_in),
        can_sign_in: true,
        waiting_agents,
        flow: SignInFlow {
            state,
            ..SignInFlow::default()
        },
        ..SignInStatus::default()
    };
    let shown = |seen: Vec<(SignInAsk, SignInStatus)>, hidden| {
        sign_in_bar(seen, hidden).map(|(ask, _)| ask.quota)
    };
    let usual = || (ask("claude", true), status(false, 0, SignInState::Idle));
    // An account nobody waits for keeps quiet; the one of new work says it once.
    let other = (
        ask("claude/pro", false),
        status(false, 0, SignInState::Idle),
    );
    assert_eq!(shown(vec![other], None), None);
    assert_eq!(shown(vec![usual()], None).as_deref(), Some("claude"));
    assert_eq!(shown(vec![usual()], Some("claude")), None);
    let failed = (
        ask("claude/pro", false),
        status(false, 0, SignInState::Failed),
    );
    let waited = (ask("codex", false), status(false, 2, SignInState::Idle));
    let runs = (
        ask("claude/x", false),
        status(false, 0, SignInState::Running),
    );
    let mut seen = vec![usual(), failed];
    assert_eq!(shown(seen.clone(), None).as_deref(), Some("claude/pro"));
    seen.push(waited);
    assert_eq!(shown(seen.clone(), Some("codex")).as_deref(), Some("codex"));
    seen.push(runs);
    assert_eq!(shown(seen, None).as_deref(), Some("claude/x"));
}

#[test]
fn one_account_leaves_nothing_to_choose() {
    let client = MockClient::new();
    let view = client.accounts().unwrap();
    let now = Timestamp::now();
    assert_eq!(choices(&view, "claude", now, &UTC).len(), 2);
    assert!(choices(&view, "claude", now, &UTC)[0].current);
    assert!(choices(&view, "codex", now, &UTC).is_empty());
    assert!(choices(&view, "nothing", now, &UTC).is_empty());
    assert_eq!(quota_name(&view, "claude/pro"), "Claude · Pro");
    assert_eq!(quota_name(&view, "claude/gone"), "Claude");
}

#[test]
fn a_conversation_says_when_its_account_changes() {
    honeypot_i18n::set_locale("en");
    let mut changes = Changes::default();
    assert_eq!(changes.note(&started(None, false)), None);
    assert_eq!(changes.note(&started(None, false)), None);
    let followed = changes.note(&started(Some("Pro"), false)).unwrap();
    assert!(followed.contains("Claude · Pro"), "{followed}");
    assert_eq!(changes.note(&started(Some("Pro"), false)), None);
    let afresh = changes.note(&started(None, true)).unwrap();
    assert!(afresh.contains("new conversation"), "{afresh}");
}
