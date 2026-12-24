use honeypot_client::mock::MockClient;
use honeypot_client::{AccountsClient, LifecycleClient, ServiceClient};
use honeypot_core::limits::AccountLimits;

use super::*;

fn at(minutes: i64) -> Timestamp {
    // A day at midnight UTC.
    Timestamp::from_second(1_900_022_400 + minutes * 60).unwrap()
}

fn window(minutes: Option<u32>, scope: Option<&str>, used: Option<u8>) -> LimitReading {
    LimitReading {
        window: LimitWindow {
            id: format!("{minutes:?}{scope:?}"),
            minutes,
            scope: scope.map(str::to_owned),
            used,
            resets_at: Some(at(600)),
        },
        read_at: at(0),
    }
}

fn account(quota: &str, windows: Vec<LimitReading>) -> AccountView {
    AccountView {
        quota: quota.into(),
        name: quota.split_once('/').map(|(_, name)| name.to_owned()),
        is_default: !quota.contains('/'),
        signed_in: None,
        gauge: GaugeState::Read,
        limits: AccountLimits { windows },
        seen: Vec::new(),
        paused: false,
    }
}

fn view(accounts: Vec<AccountView>) -> AccountsView {
    AccountsView {
        harnesses: vec![HarnessAccounts {
            harness: HarnessKind::Claude,
            accounts,
            several: true,
            auto_switch: false,
            external: None,
        }],
        ..AccountsView::default()
    }
}

#[test]
fn a_window_says_its_level_its_reset_and_its_age() {
    honeypot_i18n::set_locale("en");
    let account = account("claude", vec![window(Some(300), None, Some(73))]);
    let fresh = &rows(&account, 80, at(5), &TimeZone::UTC)[0];
    assert_eq!((fresh.name.as_str(), fresh.share.as_str()), ("5 h", "73%"));
    assert_eq!(fresh.reset, "resets today 10:00");
    assert_eq!((fresh.read.as_str(), fresh.old), ("read 5 min ago", false));
    let old = &rows(&account, 80, at(120), &TimeZone::UTC)[0];
    assert_eq!(old.read, "old reading, 2 h ago");
    // The window started again: what was read says nothing any more.
    let after = &rows(&account, 80, at(601), &TimeZone::UTC)[0];
    assert_eq!((after.used, after.share.as_str()), (None, "unknown"));
    assert_eq!((after.level, after.reset.as_str()), (Level::Unknown, ""));
}

#[test]
fn windows_have_short_names() {
    honeypot_i18n::set_locale("en");
    let name = |minutes, scope| window_name(&window(minutes, scope, None).window);
    assert_eq!(name(Some(10_080), Some("Opus")), "1 week · Opus");
    assert_eq!(name(Some(1_440), None), "1 day");
    assert_eq!(name(Some(90), None), "90 min");
    assert_eq!(name(None, Some("Gemini")), "Gemini");
    assert_eq!(name(None, None), "limit");
}

#[test]
fn the_bar_shows_the_tightest_window_of_the_default_account() {
    honeypot_i18n::set_locale("en");
    let main = account(
        "claude",
        vec![
            window(Some(300), None, Some(20)),
            window(Some(10_080), None, Some(85)),
        ],
    );
    let work = account("claude/work", vec![window(Some(300), None, Some(100))]);
    let items = bar_items(&view(vec![main, work]), at(1), &TimeZone::UTC);
    assert_eq!(items.len(), 1);
    assert_eq!(
        (items[0].share.as_str(), items[0].level),
        ("85%", Level::High)
    );
    assert_eq!(items[0].label, "Claude: 85% of 1 week used");
}

#[test]
fn the_bar_leaves_out_a_harness_that_says_nothing_but_not_an_unknown_level() {
    honeypot_i18n::set_locale("en");
    let mut account = account("claude", vec![]);
    account.gauge = GaugeState::Unsupported;
    assert!(bar_items(&view(vec![account.clone()]), at(0), &TimeZone::UTC).is_empty());
    account.gauge = GaugeState::Unavailable;
    let items = bar_items(&view(vec![account.clone()]), at(0), &TimeZone::UTC);
    assert_eq!(
        (items[0].share.as_str(), items[0].level),
        ("unknown", Level::Unknown)
    );
    // An agent was refused: nothing is left, whatever the gauge says.
    account.gauge = GaugeState::Unsupported;
    account.paused = true;
    assert_eq!(
        bar_items(&view(vec![account]), at(0), &TimeZone::UTC)[0].level,
        Level::Full
    );
}

#[test]
fn a_warning_says_when_it_is_over_and_what_it_closes() {
    honeypot_i18n::set_locale("en");
    let mut later = window(Some(10_080), None, Some(82));
    later.window.resets_at = Some(at(3 * 1_440));
    let main = account("claude", vec![window(Some(300), None, Some(100)), later]);
    let warnings = board_warnings(&view(vec![main]), &[], &[], at(1), &TimeZone::UTC);
    assert_eq!(warnings.len(), 1);
    let warning = &warnings[0];
    assert_eq!(warning.level, Level::Full);
    assert_eq!(
        warning.text,
        "Claude has no credit left for 5 h: back today 10:00."
    );
    assert_eq!(warning.periods.len(), 2);
    assert_eq!(warning.over_at, Some(at(3 * 1_440)));
}

#[test]
fn a_calm_or_closed_account_warns_of_nothing() {
    let mut main = account("claude", vec![window(Some(300), None, Some(79))]);
    let of = |a: &AccountView| {
        board_warnings(&view(vec![a.clone()]), &[], &[], at(1), &TimeZone::UTC).len()
    };
    assert_eq!(of(&main), 0);
    main.limits.windows[0].window.used = Some(80);
    assert_eq!(of(&main), 1);
    main.seen = vec![main.limits.windows[0].period()];
    assert_eq!(of(&main), 0);
    // The launch says it all the same.
    let quotas = [LaunchQuota {
        quota: "claude".into(),
        agents: vec!["dev".into(), "reviewer".into()],
    }];
    honeypot_i18n::set_locale("en");
    let launch = launch_warnings(&view(vec![main]), &quotas, at(1), &TimeZone::UTC);
    assert_eq!(launch[0].concerns, "Agents: dev, reviewer.");
}

#[test]
fn a_warning_names_the_agents_and_the_recipes() {
    honeypot_i18n::set_locale("en");
    let demo = MockClient::new();
    let now = Timestamp::now();
    let (agents, recipes) = (demo.agents(None).unwrap(), demo.orchestrations().unwrap());
    let warnings = board_warnings(
        &demo.accounts().unwrap(),
        &agents,
        &recipes,
        now,
        &TimeZone::UTC,
    );
    assert_eq!(warnings.len(), 1);
    let concerns = &warnings[0].concerns;
    assert!(
        concerns.starts_with("Agents: ") && concerns.contains("Recipes: "),
        "{concerns}"
    );
    // The demo gets its credit back.
    demo.retry_quota("claude").unwrap();
    let view = demo.accounts().unwrap();
    assert!(board_warnings(&view, &agents, &recipes, now, &TimeZone::UTC).is_empty());
    let shares: Vec<String> = bar_items(&view, now, &TimeZone::UTC)
        .into_iter()
        .map(|i| i.share)
        .collect();
    assert_eq!(shares, ["73%", "11%", "46%"]);
}

#[test]
fn a_launch_is_planned_a_little_after_the_reset() {
    assert_eq!(after(at(600), &TimeZone::UTC), "2030-03-18 10:01");
}
