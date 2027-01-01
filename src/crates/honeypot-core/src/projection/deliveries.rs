//! What became of the work of a task: the merges, and the pull requests.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use super::TaskRecord;
use crate::event::WorkDelivered;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Delivered {
    pub at: Timestamp,
    pub work: WorkDelivered,
}

impl TaskRecord {
    /// Whether this very delivery is already written.
    pub fn is_delivered(&self, work: &WorkDelivered) -> bool {
        self.deliveries.iter().any(|known| {
            let known = &known.work;
            (&known.place, &known.branch, &known.how) == (&work.place, &work.branch, &work.how)
        })
    }

    /// The pull request that carries the work of a branch. One merged since then is over.
    pub fn pull_request_of(&self, place: &str, branch: &str) -> Option<&str> {
        let of_branch =
            |known: &&Delivered| known.work.place == place && known.work.branch == branch;
        let last = self.deliveries.iter().rfind(of_branch)?;
        last.work.pull_request()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::{Delivery, TaskEvent};
    use crate::projection::test_util::envelopes;
    use crate::projection::{Projection, TaskState};

    fn work(how: Delivery) -> WorkDelivered {
        WorkDelivered {
            place: "app".into(),
            branch: "hp/a".into(),
            how,
            by: None,
        }
    }

    fn merged(commit: &str) -> WorkDelivered {
        work(Delivery::Merged {
            into: "main".into(),
            commit: commit.into(),
        })
    }

    #[test]
    fn a_pull_request_counts_until_its_branch_is_merged() {
        let url = "https://github.com/acme/shop/pull/7";
        let proposed = work(Delivery::PullRequest { url: url.into() });
        let mut events = vec![
            TaskEvent::TaskCreated {
                task: "t".into(),
                title: "Task".into(),
                projects: vec![],
                groups: vec![],
                description: String::new(),
                success_criteria: vec![],
                ticket_url: None,
                external_content: false,
            },
            TaskEvent::WorkDelivered(proposed.clone()),
        ];
        let record = |events: &[TaskEvent]| {
            let state = TaskState::replay(&envelopes(events.to_vec()));
            state.record.unwrap()
        };
        let open = record(&events);
        assert_eq!(open.pull_request_of("app", "hp/a"), Some(url));
        assert_eq!(open.pull_request_of("app", "hp/b"), None);
        assert!(open.is_delivered(&proposed) && !open.is_delivered(&merged("1")));

        events.push(TaskEvent::WorkDelivered(merged("1")));
        let over = record(&events);
        assert_eq!(over.pull_request_of("app", "hp/a"), None);
        // The same commits are merged once; later ones are another delivery.
        assert!(over.is_delivered(&merged("1")) && !over.is_delivered(&merged("2")));
    }
}
