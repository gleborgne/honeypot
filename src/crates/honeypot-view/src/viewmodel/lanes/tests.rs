use super::*;
use crate::viewmodel::*;
use honeypot_core::StepState;
use honeypot_i18n::tr;

#[test]
fn step_times_and_lane_activity() {
    honeypot_i18n::set_locale("en");
    let t = |s: &str| s.parse::<jiff::Timestamp>().unwrap();
    let now = t("2026-12-02T10:00:00Z");
    assert_eq!(format_age_seconds(3), "just now");
    assert_eq!(format_age_seconds(12), "12 s ago");
    assert_eq!(format_age_seconds(300), "5 min ago");
    assert_eq!(format_span(40), "40 s");

    let mut step = StepView {
        id: "build".into(),
        kind: StepKind::Agent,
        state: StepState::Running,
        detail: String::new(),
        started_at: Some(t("2026-12-02T09:55:00Z")),
        ended_at: None,
    };
    assert_eq!(
        step_started_text(&step, now).as_deref(),
        Some("started 5 min ago")
    );
    assert_eq!(step_duration(&step), None);
    step.state = StepState::Succeeded;
    step.ended_at = Some(t("2026-12-02T09:59:00Z"));
    assert_eq!(step_started_text(&step, now), None);
    assert_eq!(step_duration(&step).as_deref(), Some("4 min"));

    let mut lane = LaneView {
        name: "dev-1".into(),
        harness: "codex".into(),
        blocks: Vec::new(),
        status: LaneStatus::Writing,
        last_activity: Some(t("2026-12-02T09:59:48Z")),
    };
    let recent = lane_activity(&lane, now).unwrap();
    assert_eq!(recent.text, "12 s ago");
    assert!(!recent.idle);
    // Working but silent for 7 min: idle.
    lane.last_activity = Some(t("2026-12-02T09:53:00Z"));
    let idle = lane_activity(&lane, now).unwrap();
    assert!(idle.idle);
    assert!(idle.text.contains("7 min"), "{}", idle.text);
    // Finished agents are silent on purpose.
    lane.status = LaneStatus::Finished;
    assert!(!lane_activity(&lane, now).unwrap().idle);
    lane.last_activity = None;
    assert_eq!(lane_activity(&lane, now), None);
}

fn calm_exec(status: ExecutionStatus) -> ExecutionView {
    ExecutionView {
        id: "e".into(),
        task: "t".into(),
        orchestration: "o".into(),
        status,
        mode: WorkMode::Worktree,
        branch: None,
        repos: vec![],
        minutes: 0,
        steps: vec![],
        current_step: 0,
        lanes: vec![],
        checkpoints: vec![],
        artifacts: vec![],
        next_decision: None,
        diff_stats: DiffStats::default(),
        reason: None,
        workdirs: vec![],
        status_minutes: None,
        step_agents: Default::default(),
        queue: vec![],
    }
}

#[test]
fn idle_reason_says_why_no_agent_works() {
    honeypot_i18n::set_locale("en");
    assert_eq!(idle_reason(&calm_exec(ExecutionStatus::Running), 0), None);
    assert_eq!(idle_reason(&calm_exec(ExecutionStatus::Succeeded), 0), None);
    assert_eq!(
        idle_reason(&calm_exec(ExecutionStatus::Running), 2),
        Some(tr("ui.calm.idle.decision"))
    );
    assert_eq!(
        idle_reason(&calm_exec(ExecutionStatus::Paused), 0),
        Some(tr("ui.calm.idle.paused"))
    );
    assert_eq!(
        idle_reason(&calm_exec(ExecutionStatus::Interrupted), 0),
        Some(tr("ui.calm.idle.interrupted"))
    );
}
