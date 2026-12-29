//! Where a new point can go.

use honeypot_client::{board::BoardClient, mock::MockClient};
use honeypot_core::{ExecutionStatus, KanbanColumn};

use crate::points::destinations;

#[test]
fn the_finished_tasks_are_listed_only_when_asked_and_last() {
    let mut tasks = MockClient::new().board().unwrap();
    tasks.truncate(3);
    for (i, t) in tasks.iter_mut().enumerate() {
        t.title = format!("UX {i}");
        t.project_name = Some("Desktop".into());
        t.closed_at = (i == 2).then_some(t.updated_at);
        t.status = (i != 0).then_some(ExecutionStatus::Succeeded);
        t.column = KanbanColumn::from_execution(t.status);
    }
    let found = |with_finished| {
        destinations(
            &tasks,
            "desktop UX",
            Some(&tasks[1].id),
            Some(tasks[0].id.as_str()),
            with_finished,
            |_, p| p.to_string(),
        )
    };
    assert_eq!(found(false).tasks, vec![&tasks[0]]);
    // The closed one is listed with the finished tasks.
    assert_eq!(found(false).finished, 2);
    // Even the last one used comes after the open ones.
    assert_eq!(found(true).tasks, vec![&tasks[0], &tasks[1], &tasks[2]]);
}
