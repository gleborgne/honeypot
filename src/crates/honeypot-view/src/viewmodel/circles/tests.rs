use honeypot_core::StallAttempt;
use jiff::Timestamp;

use super::*;

fn tried(text: &str, files: &[&str]) -> StallAttempt {
    StallAttempt {
        at: Timestamp::UNIX_EPOCH,
        text: text.into(),
        files: files.iter().map(|f| f.to_string()).collect(),
    }
}

#[test]
fn each_try_says_what_changed_and_whether_the_failure_is_the_same() {
    let details = StallDetails {
        attempts: vec![
            tried("expected field `title`", &[]),
            tried("expected field `title`", &["a.rs"]),
            tried("missing `;`", &["a.rs", "b.rs"]),
            tried("missing `;`", &["a.rs", "b.rs", "c.rs"]),
        ],
        ..StallDetails::default()
    };
    let _fr = honeypot_i18n::use_locale_here("fr");
    let lines = |details| attempts(details).into_iter().map(|a| a.line);
    // Latest first.
    assert_eq!(
        lines(&details).collect::<Vec<_>>(),
        [
            "Même échec, après a.rs et 2 autres",
            "missing `;`, après a.rs et b.rs",
            "Même échec, après a.rs",
            "expected field `title`",
        ]
    );
    let first = attempts(&details).remove(3);
    assert_eq!(first.changed, None);
    let _en = honeypot_i18n::use_locale_here("en");
    let last = attempts(&details).remove(0);
    assert_eq!(last.what, "Same failure");
    assert_eq!(
        last.changed.as_deref(),
        Some("Changed just before: a.rs and 2 others")
    );
}

#[test]
fn without_a_cause_nothing_is_claimed() {
    let _en = honeypot_i18n::use_locale_here("en");
    let details = StallDetails {
        count: Some(4),
        ..StallDetails::default()
    };
    let reason = circles_reason(&details, true);
    assert_eq!(reason, "the agent works with no new result.");
}
