//! Destinations and batches of human additions. Independent of the selected task and board filter.
use honeypot_client::board::BoardTask;
use honeypot_core::{ExecutionStatus, TaskId};

pub fn destinations<'a>(
    tasks: &'a [BoardTask],
    query: &str,
    last: Option<&TaskId>,
    pin: Option<&str>,
    project: impl Fn(&honeypot_core::ProjectId) -> String,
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
                    .map(&project)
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
    t.points.iter().filter(|p| p.submitted.is_none()).count()
}
pub fn review(t: &BoardTask) -> bool {
    matches!(t.status, Some(ExecutionStatus::WaitingReview))
}
pub fn selected(t: &BoardTask, excluded: &std::collections::HashSet<u64>) -> Vec<u64> {
    t.points
        .iter()
        .filter(|p| p.submitted.is_none() && !excluded.contains(&p.id))
        .map(|p| p.id)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use honeypot_client::{board::BoardClient, mock::MockClient};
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
            |p| p.to_string(),
        );
        assert_eq!(found, vec![&tasks[1], &tasks[0]]);
    }
}
