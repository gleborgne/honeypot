use super::*;
use crate::viewmodel::tests::{calm_step, fact_entry};

#[test]
fn rewind_counts_the_steps_and_files_it_undoes() {
    let mut started = calm_step("build", StepState::Succeeded);
    started.started_at = Some(jiff::Timestamp::UNIX_EPOCH);
    let steps = [
        calm_step("spec", StepState::Succeeded),
        started,
        calm_step("review", StepState::Running),
        calm_step("ship", StepState::Queued),
    ];
    let entries = vec![
        fact_entry(
            "spec",
            "a",
            LogKind::Write,
            LogFact::Wrote("plan.md".into()),
        ),
        fact_entry("build", "a", LogKind::Write, LogFact::Wrote("x.rs".into())),
        fact_entry("build", "b", LogKind::Write, LogFact::Wrote("x.rs".into())),
        fact_entry("review", "a", LogKind::Write, LogFact::Wrote("y.rs".into())),
    ];
    let before_build = CheckpointLabel::BeforeStep("build".into());
    assert_eq!(
        rewind_cost(&before_build, &steps, &entries),
        (Some(2), Some(2))
    );
    let after_spec = CheckpointLabel::AfterStep("spec".into());
    assert_eq!(
        rewind_cost(&after_spec, &steps, &entries),
        (Some(2), Some(2))
    );
    // Without steps on the log lines, the files cannot be known.
    let bare: Vec<LogEntry> = entries
        .iter()
        .cloned()
        .map(|e| LogEntry { step: None, ..e })
        .collect();
    assert_eq!(rewind_cost(&before_build, &steps, &bare), (Some(2), None));
    assert_eq!(
        rewind_cost(&CheckpointLabel::TestsGreen, &steps, &entries),
        (None, None)
    );
}

#[test]
fn rewind_text_leaves_out_what_is_unknown() {
    honeypot_i18n::set_locale("en");
    assert_eq!(
        rewind_text(Some(3), Some(7)),
        "Go back here · undoes 3 steps, 7 files"
    );
    assert_eq!(rewind_text(Some(1), None), "Go back here · undoes 1 step");
    assert_eq!(rewind_text(None, None), "Go back here");
    assert_eq!(rewind_text(Some(0), Some(0)), "Go back here");
    assert_eq!(rewind_undoes(None, Some(1)).as_deref(), Some("1 file"));
}
