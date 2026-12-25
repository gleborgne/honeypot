//! Where a new point can go.

use honeypot_client::{board::BoardClient, mock::MockClient};
use honeypot_core::ExecutionStatus;

use crate::points::destinations;

#[test]
fn search_includes_unstarted_and_finished_tasks_beyond_the_active_list() {
    let mut tasks = MockClient::new().board().unwrap();
    tasks.truncate(3);
    for (i, t) in tasks.iter_mut().enumerate() {
        t.title = format!("UX {i}");
        t.project_name = Some("Desktop".into());
        t.closed_at = (i == 2).then_some(t.updated_at);
        t.status = (i != 0).then_some(ExecutionStatus::Succeeded);
    }
    let found = destinations(
        &tasks,
        "desktop UX",
        Some(&tasks[1].id),
        Some(tasks[0].id.as_str()),
        |_, p| p.to_string(),
    );
    assert_eq!(found, vec![&tasks[1], &tasks[0]]);
}
