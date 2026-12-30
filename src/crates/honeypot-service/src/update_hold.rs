//! An update of HoneyPot stops the service: the agents end their turn first
//! ([`honeypot_engine::Engine::hold_work`]), and their runs go on by themselves afterwards.
//!
//! What stopped is written in `<data>/update.json` when the service stops while it holds the
//! work. The next start takes it from there. Any other stop leaves the runs interrupted, with
//! their Resume button.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use honeypot_core::{ExecutionEvent, ExecutionId, ExecutionStatus, TaskId};
use honeypot_engine::{HeldAgentState, HeldRun};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use tokio::task::JoinSet;

use crate::core::{Core, lock};

/// A run relaunched this many times in a row without ending one turn waits for the human.
const MAX_RESUMES: u32 = 3;

/// What the service knows of the update to come and of the last one.
#[derive(Default)]
pub(crate) struct UpdateDesk {
    /// The human wants the runs to go on by themselves.
    resume: bool,
    last: Option<LastUpdate>,
}

#[derive(Serialize)]
pub(crate) struct HoldView {
    held: bool,
    /// Nothing is lost if the service stops now.
    ready: bool,
    runs: Vec<HeldRunView>,
    /// How many chats are answering.
    chats: usize,
    /// The concierge is writing.
    concierge: bool,
    /// What the update before this start did; absent when it was an ordinary start.
    #[serde(skip_serializing_if = "Option::is_none")]
    last: Option<LastUpdate>,
}

#[derive(Serialize)]
struct HeldRunView {
    execution: ExecutionId,
    #[serde(skip_serializing_if = "Option::is_none")]
    task: Option<TaskId>,
    /// The title of its task.
    title: String,
    at_rest: bool,
    waits_for_human: bool,
    /// Cut now, it plays its step again from the beginning.
    starts_step_again: bool,
    agents: Vec<HeldAgentView>,
}

#[derive(Serialize)]
struct HeldAgentView {
    id: String,
    name: String,
    /// `working`, `waits_for_human` or `at_rest`.
    state: &'static str,
    /// Since when it does what it does.
    #[serde(skip_serializing_if = "Option::is_none")]
    since: Option<Timestamp>,
}

/// What became of the runs an update stopped.
#[derive(Debug, Clone, Default, Serialize)]
pub(crate) struct LastUpdate {
    /// The version that stopped.
    from: String,
    /// How many agents went on with their work.
    resumed: usize,
    /// The tasks that still wait for the human.
    waiting: Vec<TaskName>,
    /// The tasks whose run did not go on.
    stopped: Vec<TaskName>,
}

#[derive(Debug, Clone, Serialize)]
struct TaskName {
    task: TaskId,
    title: String,
}

/// `<data>/update.json`.
#[derive(Debug, Default, Serialize, Deserialize)]
struct UpdateFile {
    /// The version that wrote it.
    #[serde(default)]
    from: String,
    /// The runs to look at. Empty once a start took them.
    #[serde(default)]
    runs: Vec<StoppedRun>,
    /// How often each run was relaunched without ending a turn.
    #[serde(default)]
    relaunched: BTreeMap<ExecutionId, Relaunched>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct StoppedRun {
    execution: ExecutionId,
    task: TaskId,
    /// It goes on by itself.
    goes_on: bool,
    waits_for_human: bool,
    /// Its agents that had something left to do.
    agents: usize,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
struct Relaunched {
    times: u32,
    /// The first event of its journal after the last time.
    seq: u64,
}

impl UpdateFile {
    /// A file that cannot be read counts for nothing: the runs keep their Resume button.
    fn load(path: &Path) -> Self {
        let read = honeypot_store::read_json(path).unwrap_or_else(|e| {
            tracing::warn!(error = %e, "the file of the last update cannot be read");
            None
        });
        read.unwrap_or_default()
    }
}

pub(crate) fn hold(core: &Core, resume: bool) {
    lock(&core.update).resume = resume;
    core.engine.hold_work(true);
}

pub(crate) fn release(core: &Core) {
    core.engine.hold_work(false);
}

pub(crate) fn view(core: &Core) -> HoldView {
    let runs = core.engine.held_runs();
    let chats = core.engine.chats_at_work().len();
    let concierge = core.engine.concierge_at_work();
    HoldView {
        held: core.engine.is_work_held(),
        ready: runs.iter().all(|r| r.at_rest) && chats == 0 && !concierge,
        runs: runs.into_iter().map(|run| run_view(core, run)).collect(),
        chats,
        concierge,
        last: lock(&core.update).last.clone(),
    }
}

fn run_view(core: &Core, run: HeldRun) -> HeldRunView {
    let task = core.exec_ref(&run.execution).map(|exec| exec.task);
    let since: BTreeMap<String, Option<Timestamp>> = core
        .read_exec(&run.execution, |st| {
            (st.agents.iter())
                .map(|(id, track)| {
                    let action = track.pulse.actions.first().map(|a| a.started_at);
                    (id.clone(), action.or(track.pulse.status_since))
                })
                .collect()
        })
        .unwrap_or_default();
    HeldRunView {
        title: task.as_ref().map(|t| title_of(core, t)).unwrap_or_default(),
        task,
        at_rest: run.at_rest,
        waits_for_human: run.waits_for_human,
        starts_step_again: run.starts_step_again,
        agents: (run.agents.into_iter())
            .map(|agent| HeldAgentView {
                since: since.get(agent.id.as_str()).copied().flatten(),
                id: agent.id.to_string(),
                name: agent.name,
                state: match agent.state {
                    HeldAgentState::Working => "working",
                    HeldAgentState::WaitsForHuman => "waits_for_human",
                    HeldAgentState::AtRest => "at_rest",
                },
            })
            .collect(),
        execution: run.execution,
    }
}

fn title_of(core: &Core, task: &TaskId) -> String {
    let board = core.board();
    board
        .tasks
        .get(task)
        .map(|record| record.title.clone())
        .unwrap_or_default()
}

/// The service stops: writes what goes on afterwards, when the stop is for an update.
pub(crate) async fn keep(core: &Arc<Core>) {
    if !core.engine.is_work_held() {
        return;
    }
    let core = Arc::clone(core);
    let kept = tokio::task::spawn_blocking(move || {
        let path = core.layout.update_file();
        let mut file = UpdateFile::load(&path);
        file.from = env!("CARGO_PKG_VERSION").to_owned();
        file.runs = stopped_runs(&core);
        // The others are over, or went on in the hands of the human.
        let runs = &file.runs;
        file.relaunched
            .retain(|id, _| runs.iter().any(|r| r.execution == *id));
        file.relaunched
            .retain(|id, past| !ended_a_turn(&core, id, past.seq));
        honeypot_store::write_json(&path, &file)
    })
    .await;
    match kept {
        Ok(Ok(())) => {}
        Ok(Err(e)) => tracing::error!(error = %e, "the runs will not go on by themselves"),
        Err(e) => tracing::error!(error = %e, "the runs will not go on by themselves"),
    }
}

/// The live runs of the human. One an agent started comes back with that agent.
fn stopped_runs(core: &Core) -> Vec<StoppedRun> {
    let resume = lock(&core.update).resume;
    let board = core.board();
    (core.engine.held_runs().into_iter())
        .filter_map(|run| {
            let exec = core.exec_ref(&run.execution)?;
            let record = board.tasks.get(&exec.task)?;
            if exec.reviews || !record.human_executions().any(|id| *id == run.execution) {
                return None;
            }
            let busy = (run.agents.iter())
                .filter(|a| a.state != HeldAgentState::WaitsForHuman)
                .count();
            Some(StoppedRun {
                goes_on: run.goes_on && resume,
                waits_for_human: run.waits_for_human,
                // Between two steps, the next agent is not there yet.
                agents: if run.waits_for_human {
                    busy
                } else {
                    busy.max(1)
                },
                task: exec.task,
                execution: run.execution,
            })
        })
        .collect()
}

/// Whether an agent of the run ended a turn from event `seq` on.
fn ended_a_turn(core: &Core, id: &ExecutionId, seq: u64) -> bool {
    let Some(exec) = core.exec_ref(id) else {
        return false;
    };
    honeypot_store::read_from::<ExecutionEvent>(&exec.folder.run_events(id), seq).is_ok_and(
        |events| {
            (events.iter()).any(|e| matches!(e.event, ExecutionEvent::AgentTurnCompleted { .. }))
        },
    )
}

/// At service start: the runs the update stopped go on.
pub(crate) async fn go_on(core: &Arc<Core>) {
    let path = core.layout.update_file();
    let mut file = UpdateFile::load(&path);
    if file.from.is_empty() {
        return;
    }
    let runs = std::mem::take(&mut file.runs);
    let from = std::mem::take(&mut file.from);
    let mut chosen = Vec::new();
    for run in runs {
        // A run that only waits for the human spends nothing.
        let spends = run.agents > 0;
        let past = file.relaunched.get(&run.execution);
        let goes_on = run.goes_on && (!spends || past.is_none_or(|p| p.times < MAX_RESUMES));
        if goes_on && spends {
            let seq = core.read_exec(&run.execution, |st| st.last_seq + 1);
            let times = past.map_or(0, |p| p.times) + 1;
            let seq = seq.unwrap_or_default();
            file.relaunched
                .insert(run.execution.clone(), Relaunched { times, seq });
        }
        if !goes_on {
            // The human decides: once they start it again, the count does too.
            file.relaunched.remove(&run.execution);
        }
        chosen.push((run, goes_on));
    }
    // Before anything starts: a start that fails half-way does not do it all again.
    if let Err(e) = honeypot_store::write_json(&path, &file) {
        tracing::error!(error = %e, "the runs of the last update are left interrupted");
        return;
    }
    let mut starts = JoinSet::new();
    for (place, (run, goes_on)) in chosen.into_iter().enumerate() {
        let core = Arc::clone(core);
        starts.spawn(async move {
            let live = goes_on && relaunch(&core, &run).await;
            (place, run, live)
        });
    }
    let mut ends = starts.join_all().await;
    ends.sort_by_key(|(place, ..)| *place);
    let mut last = LastUpdate {
        from,
        ..LastUpdate::default()
    };
    for (_, run, live) in ends {
        let name = TaskName {
            title: title_of(core, &run.task),
            task: run.task,
        };
        if !live {
            last.stopped.push(name);
            continue;
        }
        last.resumed += run.agents;
        if run.waits_for_human {
            last.waiting.push(name);
        }
    }
    tracing::info!(resumed = last.resumed, stopped = last.stopped.len(), from = %last.from, "HoneyPot is up to date");
    lock(&core.update).last = Some(last);
}

/// Whether the run is live again.
async fn relaunch(core: &Arc<Core>, run: &StoppedRun) -> bool {
    let id = &run.execution;
    if core.deleting_tasks().contains(&run.task) {
        return false;
    }
    match core.exec_status(id) {
        Some(ExecutionStatus::Interrupted) => {}
        // Asked again already: it was at a gate.
        _ => return core.engine.live_executions().contains(id),
    }
    let Some(exec) = core.exec_ref(id) else {
        return false;
    };
    match crate::api::resume_interrupted(core, id, &exec).await {
        Ok(()) => true,
        // It stays interrupted, with its Resume button.
        Err(e) => {
            tracing::warn!(execution = %id, error = %e.message, "a run does not go on after the update");
            false
        }
    }
}
