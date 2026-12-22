#![allow(clippy::unwrap_used)]

use super::*;

#[test]
fn excerpts_cut_on_characters() {
    assert_eq!(excerpt("  héllo  ", 10), "héllo");
    assert_eq!(excerpt("éééé", 2), "éé…");
    let (head, cut) = head_bytes("aéb", 2);
    assert_eq!((head, cut), ("a", true));
    assert_eq!(head_bytes("ab", 2), ("ab", false));
}

#[test]
fn artifact_names_stay_inside_the_folder() {
    assert!(safe_relative("plan.md").is_some());
    assert!(safe_relative("sub/plan.md").is_some());
    assert!(safe_relative("../x").is_none());
    assert!(safe_relative("").is_none());
    assert!(safe_relative("/etc/passwd").is_none());
    assert!(safe_relative("a/./b").is_some_and(|p| p == Path::new("a/b")));
}

#[test]
fn unfinished_wakes_are_found() {
    let env = |seq, event| EventEnvelope {
        v: 1,
        seq,
        ts: Timestamp::UNIX_EPOCH,
        event,
    };
    let started = |w: &str| ConciergeEvent::WakeStarted {
        wake: w.into(),
        trigger: WakeTrigger::Manual,
        harness: HarnessKind::Fake,
        model: None,
    };
    let events = vec![
        env(1, started("a")),
        env(
            2,
            ConciergeEvent::WakeFailed {
                wake: "a".into(),
                reason: WakeFailure::Timeout,
            },
        ),
        env(3, started("b")),
    ];
    assert_eq!(unfinished(&events), vec!["b".to_owned()]);
    assert!(!published(&events, "b"));
}

#[test]
fn the_wake_prompt_names_the_language() {
    let p = wake_prompt(
        WakeTrigger::CatchUp,
        Timestamp::UNIX_EPOCH,
        Timestamp::UNIX_EPOCH,
        "fr",
    );
    assert!(p.contains("French"));
    assert!(p.contains("late"));
}
