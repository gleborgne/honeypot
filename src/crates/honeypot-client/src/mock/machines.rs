//! The demo shared between several machines: each one holds some of the sample tasks, so that no
//! task is on two of them.

use honeypot_core::TaskId;

use super::MockClient;

impl MockClient {
    /// The machine that holds these tasks, and nothing else.
    pub fn holding(self, tasks: &[&str]) -> Self {
        self.keep(|id| tasks.contains(&id.as_str()))
    }

    /// The machine that holds everything but these tasks.
    pub fn without_tasks(self, tasks: &[&str]) -> Self {
        self.keep(|id| !tasks.contains(&id.as_str()))
    }

    fn keep(self, holds: impl Fn(&TaskId) -> bool) -> Self {
        {
            let mut state = self.lock();
            state.tasks.retain(|task| holds(&task.id));
            state.decisions.retain(|asked| holds(&asked.task));
        }
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ServiceClient;

    #[test]
    fn no_task_is_on_two_machines() {
        let ids = |client: &MockClient| -> Vec<TaskId> {
            let cards = client.kanban().unwrap().into_iter().map(|t| t.id);
            cards.collect()
        };
        let all = ids(&MockClient::new());
        let there = ids(&MockClient::new().holding(&["t-azure", "t-csv"]));
        let here = ids(&MockClient::new().without_tasks(&["t-azure", "t-csv"]));
        assert_eq!(there.len(), 2);
        assert_eq!(here.len() + there.len(), all.len());
        assert!(here.iter().all(|id| !there.contains(id)));
        let inbox = MockClient::new().holding(&["t-csv"]).inbox().unwrap();
        assert!(inbox.iter().all(|asked| asked.task.as_str() == "t-csv"));
        assert!(!inbox.is_empty());
    }
}
