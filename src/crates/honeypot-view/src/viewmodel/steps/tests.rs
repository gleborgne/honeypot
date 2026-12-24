use super::*;
use crate::viewmodel::*;

#[test]
fn human_gate_kinds_go_through_the_catalog() {
    honeypot_i18n::set_locale("en");
    let gate = |detail: &str| StepView {
        id: "g".into(),
        kind: StepKind::HumanGate,
        state: StepState::Queued,
        detail: detail.into(),
        started_at: None,
        ended_at: None,
    };
    assert_eq!(step_meta(&gate("review")), "your turn \u{b7} review");
    assert_eq!(step_meta(&gate("signoff")), "your turn \u{b7} signoff");
    assert_eq!(step_meta(&gate("")), "your turn");
    assert_eq!(
        honeypot_i18n::translate_in("fr", "ui.step.gate.review", &[]),
        "relecture"
    );
}

#[test]
fn step_visuals() {
    let step = |kind, state| StepView {
        id: "s".into(),
        kind,
        state,
        detail: String::new(),
        started_at: None,
        ended_at: None,
    };
    assert_eq!(
        step_visual(&step(StepKind::Agent, StepState::Succeeded)),
        StepVisual::Done
    );
    assert_eq!(
        step_visual(&step(StepKind::Supervised, StepState::Running)),
        StepVisual::Running
    );
    assert_eq!(
        step_visual(&step(StepKind::HumanGate, StepState::Queued)),
        StepVisual::Human
    );
    assert_eq!(
        step_visual(&step(StepKind::Action, StepState::Queued)),
        StepVisual::Todo
    );
    assert_eq!(
        step_visual(&step(StepKind::Agent, StepState::Failed)),
        StepVisual::Failed
    );
}

#[test]
fn steps_say_who_works_on_them_and_why_they_wait() {
    let agent = |name: &str, model: Option<&str>, role| StepAgent {
        name: name.into(),
        harness: "claude".into(),
        model: model.map(Into::into),
        role,
    };
    let (main, calls) = step_agents_text(&[
        agent("sup", Some("opus"), AgentRole::Supervisor),
        agent("dev", None, AgentRole::SubAgent),
    ]);
    assert_eq!(main.as_deref(), Some("sup · claude · opus"));
    assert!(calls.unwrap().contains("dev"));
    assert_eq!(step_agents_text(&[]), (None, None));
    let text = queue_text(
        &QueuedStep {
            step: None,
            quota: "codex".into(),
            reason: QueueReason::HarnessLimit(3),
        },
        &honeypot_core::accounts::AccountsView::default(),
    );
    assert!(text.contains("Codex") && text.contains('3'), "{text}");
    assert!(format_duration(130).contains('2'));
}
