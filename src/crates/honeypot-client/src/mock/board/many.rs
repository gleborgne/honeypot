//! The demo tasks again and again, up to a number of them (`--screen board-list-120`…): does the
//! Board stay fluid?

use super::*;
use crate::mock::MockClient;

impl MockClient {
    pub fn with_many_tasks(self, count: usize) -> Self {
        let mut state = self.lock();
        let (tasks, decisions) = (state.tasks.clone(), state.decisions.clone());
        let mut missing = count.saturating_sub(tasks.len() + state.closed.len());
        for round in 2.. {
            if missing == 0 || tasks.is_empty() {
                break;
            }
            for card in tasks.iter().take(missing) {
                let id = TaskId::from(format!("{}~{round}", card.id));
                let mut copy = card.clone();
                copy.id = id.clone();
                copy.title = format!("{} ({round})", card.title);
                copy.depends_on.clear();
                if copy.activity.execution.is_some() {
                    copy.activity.execution = Some(exec_id(id.as_str()));
                }
                if let Some(points) = state.points.get(&card.id).cloned() {
                    state.points.insert(id.clone(), points);
                }
                if let Some(links) = state.board.links.get(&card.id).cloned() {
                    state.board.links.insert(id.clone(), links);
                }
                for decision in decisions.iter().filter(|d| d.task == card.id) {
                    let mut decision = decision.clone();
                    decision.id = format!("{}~{round}", decision.id).into();
                    decision.execution = exec_id(id.as_str());
                    decision.task = id.clone();
                    decision.task_title.clone_from(&copy.title);
                    state.decisions.push(decision);
                }
                state.tasks.push(copy);
            }
            missing = missing.saturating_sub(tasks.len());
        }
        drop(state);
        self
    }
}

#[test]
fn the_demo_has_as_many_tasks_as_asked() {
    use crate::board::BoardClient;
    for count in [40, 120] {
        let board = MockClient::new().with_many_tasks(count).board().unwrap();
        assert_eq!(board.len(), count);
        let ids: std::collections::BTreeSet<_> = board.iter().map(|t| &t.id).collect();
        assert_eq!(ids.len(), count);
    }
}
