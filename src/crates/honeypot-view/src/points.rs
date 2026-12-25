//! Destinations and batches of human additions. Independent of the selected task and board filter.
use honeypot_client::board::BoardTask;
use honeypot_core::projection::TaskPoint;
use honeypot_core::{ExecutionStatus, ItemStatus, TaskId};

pub fn destinations<'a>(
    tasks: &'a [BoardTask],
    query: &str,
    last: Option<&TaskId>,
    pin: Option<&str>,
    project: impl Fn(&TaskId, &honeypot_core::ProjectId) -> String,
) -> Vec<&'a BoardTask> {
    let q = query.to_lowercase();
    let mut matches: Vec<_> = tasks
        .iter()
        .filter(|t| t.closed_at.is_none())
        .filter(|t| {
            if q.trim().is_empty() {
                return true;
            }
            let names = format!(
                "{} {} {} {}",
                t.title,
                t.projects
                    .iter()
                    .map(|p| project(&t.id, p))
                    .collect::<Vec<_>>()
                    .join(" "),
                t.group_names.join(" "),
                t.project_name.as_deref().unwrap_or_default()
            )
            .to_lowercase();
            q.split_whitespace().all(|word| names.contains(word))
        })
        .collect();
    matches.sort_by_key(|t| {
        (
            Some(&t.id) != last,
            Some(t.id.as_str()) != pin,
            std::cmp::Reverse(t.updated_at),
        )
    });
    matches
}
pub fn pending(t: &BoardTask) -> usize {
    t.points.iter().filter(|p| p.is_waiting()).count()
}
/// How many points are handled, and how many there are.
pub fn handled(t: &BoardTask) -> (usize, usize) {
    let done = t.points.iter().filter(|p| p.item.status.is_handled());
    (done.count(), t.points.len())
}
/// Where a point is, in a word.
pub fn state_key(p: &TaskPoint) -> &'static str {
    match p.item.status {
        ItemStatus::Todo if p.submitted.is_some() => "ui.points.sent",
        ItemStatus::Todo => "ui.thread.item.todo",
        ItemStatus::Doing => "ui.thread.item.doing",
        ItemStatus::Done => "ui.thread.item.done",
        ItemStatus::Verified => "ui.thread.item.verified",
        ItemStatus::Dropped => "ui.thread.item.dropped",
    }
}
/// What the agent said with the last change: its proof, or why it left the point out.
pub fn note(p: &TaskPoint) -> Option<&str> {
    let last = p.item.log.iter().rfind(|e| e.status.is_some())?;
    last.text.as_deref()
}
pub fn review(t: &BoardTask) -> bool {
    matches!(t.status, Some(ExecutionStatus::WaitingReview))
}
pub fn selected(t: &BoardTask, excluded: &std::collections::HashSet<u64>) -> Vec<u64> {
    t.points
        .iter()
        .filter(|p| p.is_waiting() && !excluded.contains(&p.id))
        .map(|p| p.id)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use honeypot_client::{board::BoardClient, mock::MockClient};
    #[test]
    fn a_point_an_agent_works_on_does_not_wait_any_more() {
        let tasks = MockClient::new().board().unwrap();
        let task = tasks.iter().find(|t| !t.points.is_empty()).unwrap();
        assert_eq!(handled(task), (2, 4));
        // One is being handled: a launch would do it twice.
        assert_eq!(pending(task), 1);
        assert_eq!(selected(task, &Default::default()), [task.points[3].id]);
        let keys: Vec<_> = task.points.iter().map(|p| state_key(p)).collect();
        assert_eq!(keys[2..], ["ui.thread.item.doing", "ui.thread.item.todo"]);
        assert!(note(&task.points[0]).is_some() && note(&task.points[3]).is_none());
    }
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
}
