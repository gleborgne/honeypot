//! Only the execution fields used by task cards. No transcripts, artifacts,
//! frozen configurations, permission inputs or review files.

use honeypot_core::projection::{PendingKind, StepRecord};
use honeypot_core::{ExecutionId, ExecutionStatus, RequestId, StepId, TaskId};
use jiff::Timestamp;
use serde::Serialize;
use std::collections::BTreeMap;

use super::super::{
    executions::{QueuedView, queued_agents},
    inbox::snake,
};
use crate::core::Core;

#[derive(Serialize)]
pub(super) struct Activity {
    id: ExecutionId,
    task: TaskId,
    orchestration: String,
    status: ExecutionStatus,
    reason: Option<String>,
    steps: BTreeMap<StepId, StepRecord>,
    pending: Vec<Pending>,
    queue: Vec<QueuedView>,
    started_at: Option<Timestamp>,
    updated_at: Option<Timestamp>,
}

#[derive(Serialize)]
struct Pending {
    request: RequestId,
    step: StepId,
    kind: String,
    requested_at: Timestamp,
}

pub(super) fn cards(core: &Core, board: &super::Kanban) -> Vec<Activity> {
    let mut queues: BTreeMap<_, Vec<_>> = BTreeMap::new();
    for (run, agent) in queued_agents(core) {
        queues.entry(run).or_default().push(agent);
    }
    board
        .columns
        .iter()
        .flat_map(|column| &column.tasks)
        .filter_map(|task| task.latest_execution.as_ref())
        .filter_map(|id| read(core, id, queues.get(id).map_or(&[], Vec::as_slice)))
        .collect()
}

fn read(core: &Core, id: &ExecutionId, queue: &[QueuedView]) -> Option<Activity> {
    let exec = core.exec_ref(id)?;
    core.read_exec(id, |state| {
        let mut requests: Vec<_> = state.pending.iter().collect();
        requests.sort_by_key(|(_, p)| p.seq);
        let pending = requests
            .into_iter()
            .map(|(request, p)| Pending {
                request: request.clone(),
                step: p.step.clone(),
                kind: match &p.kind {
                    PendingKind::Human { kind, .. } => snake(kind),
                    PendingKind::Permission { .. } => "permission".to_owned(),
                },
                requested_at: p.requested_at,
            })
            .collect();
        Activity {
            id: id.clone(),
            task: exec.task.clone(),
            orchestration: exec.orchestration.clone(),
            status: state.status(),
            reason: state.status_reason.clone(),
            steps: state.steps.clone(),
            pending,
            queue: queue.to_vec(),
            started_at: state.started_at,
            updated_at: state.updated_at,
        }
    })
}
