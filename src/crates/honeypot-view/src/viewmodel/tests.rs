use super::*;
use honeypot_core::{ExecutionStatus, StepState};
use honeypot_core::{ProjectId, TaskId};

pub(super) fn card(id: &str, status: Option<ExecutionStatus>) -> TaskCard {
    TaskCard {
        id: TaskId::from(id),
        project: ProjectId::from("honeypot"),
        project_name: String::new(),
        title: format!("Task {id}"),
        orchestration: "feature-standard".into(),
        status,
        steps_total: 7,
        steps_done: 0,
        human_step: None,
        current_step: None,
        minutes: None,
        badges: vec![],
        ticket: None,
        depends_on: vec![],
        depends_on_title: None,
        activity: Default::default(),
    }
}

pub(super) fn fact_entry(step: &str, agent: &str, kind: LogKind, fact: LogFact) -> LogEntry {
    LogEntry {
        time: "14:00".into(),
        kind,
        text: String::new(),
        step: Some(step.into()),
        agent: (!agent.is_empty()).then(|| agent.to_owned()),
        fact,
    }
}

pub(super) fn calm_step(id: &str, state: StepState) -> StepView {
    StepView {
        id: id.into(),
        kind: StepKind::Agent,
        state,
        detail: String::new(),
        started_at: None,
        ended_at: None,
    }
}

#[test]
fn meta_lines_drop_empty_parts() {
    assert_eq!(join_meta(["honeypot", ""]), "honeypot");
    assert_eq!(join_meta(["a", " ", "b"]), "a \u{b7} b");
    assert_eq!(join_meta(Vec::<String>::new()), "");
}

#[test]
fn running_executions_count_only_live_ones_of_the_project() {
    let mut other = card("z", Some(ExecutionStatus::Running));
    other.project = ProjectId::from("other");
    let tasks = vec![
        card("a", None),
        card("b", Some(ExecutionStatus::Running)),
        card("c", Some(ExecutionStatus::WaitingReview)),
        card("d", Some(ExecutionStatus::Paused)),
        card("e", Some(ExecutionStatus::Succeeded)),
        card("f", Some(ExecutionStatus::Interrupted)),
        card("g", Some(ExecutionStatus::Failed)),
        other,
    ];
    assert_eq!(running_executions(&tasks, &ProjectId::from("honeypot")), 3);
    assert_eq!(running_executions(&tasks, &ProjectId::from("other")), 1);
    assert_eq!(running_executions(&tasks, &ProjectId::from("none")), 0);
}

#[test]
fn paths_are_shown_with_one_separator_style_and_the_user_home_as_tilde() {
    assert_eq!(
        display_path(r"C:\Users\me\HoneyPot/projects\demo", Some(r"c:\Users\me")),
        "~/HoneyPot/projects/demo"
    );
    assert_eq!(display_path(r"\\?\C:\data\demo\", None), "C:/data/demo");
    assert_eq!(display_path("/srv/demo", Some("/home/me")), "/srv/demo");
    assert_eq!(display_path("/home/me", Some("/home/me")), "~");
}
