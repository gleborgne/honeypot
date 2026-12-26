//! A second team of the task: a run that was left while one of its agents waits for the human.

use super::*;
use crate::Decision;

const RUN: &str = "exec-t-intervenants-1";

impl Demo {
    pub(super) fn is_earlier(&self, run: &ExecutionId) -> bool {
        self.earlier.as_ref().is_some_and(|t| t.execution == *run)
    }

    pub(super) fn of_run(&mut self, run: &ExecutionId) -> ClientResult<&mut TeamView> {
        let teams = self.view.iter_mut().chain(&mut self.earlier);
        let mut teams = teams.filter(|team| team.execution == *run);
        let found = teams.next();
        found.ok_or_else(|| ClientError::NotFound(run.to_string()))
    }

    /// The team these versions are of.
    pub(super) fn that_shows(&mut self, which: &WhichVersions) -> ClientResult<&TeamView> {
        if let WhichVersions::Shared { execution, .. } = which {
            return Ok(self.of_run(execution)?);
        }
        self.view.as_ref().ok_or_else(|| refused("no_team"))
    }

    pub(super) fn asks_of_the_earlier(&self) -> Vec<Decision> {
        let Some(earlier) = &self.earlier else {
            return Vec::new();
        };
        let alone = Self {
            view: Some(earlier.clone()),
            ..Self::of(MockTeam::NoTeam)
        };
        let asks = alone.asks().into_iter().map(|decision| Decision {
            execution: RUN.into(),
            ..decision
        });
        asks.collect()
    }
}

impl MockClient {
    /// With [`Self::with_team`]: an agent of the run before failed too, and nobody chose yet.
    pub fn with_earlier_team(self) -> Self {
        let mut state = self.lock();
        let status = state.tasks.iter().find(|card| is_story(&card.id));
        let status = status.and_then(|card| card.status);
        if let (Some(team), Some(status)) = (&mut state.team, status) {
            let mut earlier = view(MockTeam::Failed);
            earlier.execution = RUN.into();
            for down in earlier.agents.iter_mut().filter_map(|m| m.down.as_mut()) {
                down.request = down.request.take().map(|id| format!("{id}-1").into());
            }
            team.earlier = Some(earlier);
            state.team_task_is(status);
        }
        drop(state);
        self
    }
}
