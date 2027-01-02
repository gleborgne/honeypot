//! The logbook of the tasks: when a batch of work is over, it is written down with what HoneyPot
//! observed (`honeypot_core::batch` says where it begins and ends).
//!
//! Each event of a run is only a reason to look again, once nothing moved for a while. What is
//! written comes from the journals alone: a missed event, a stop or a crash changes nothing, and
//! the same end is never written twice. Git adds the files that commands wrote
//! ([`crate::folder_marks`]). The note of a batch is asked for afterwards
//! ([`crate::task_concierge::batch_closed`]); nothing here waits for it.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use honeypot_core::batch::{ASKED_CHARS, Family, Move, at_rest, cut, moves};
use honeypot_core::projection::{BatchEntry, TaskState};
use honeypot_core::{
    BatchClosed, BatchId, EventEnvelope, ExecutionEvent, ExecutionId, TaskEvent, TaskId, WorkMode,
};
use jiff::{SignedDuration, Timestamp};
use tokio::time::Instant;

use crate::core::{Core, TaskRuntime, lock};
use crate::error::{ApiError, ApiResult};
use crate::folder_marks::{self, Folders};

/// Runs older than this are not looked at when the service starts.
const LOOK_BACK: SignedDuration = SignedDuration::from_hours(7 * 24);
/// A batch found when the service starts gets a note only if it is that recent.
const NOTE_BACK: SignedDuration = SignedDuration::from_hours(24);

pub(crate) struct Batches {
    /// Work that goes on again within this time belongs to the same batch.
    group: Duration,
    /// The runs of the human where something happened, with the time of the last sign.
    watched: Mutex<HashMap<ExecutionId, Watched>>,
    /// Held to write in a logbook: what is written depends on what is there.
    writing: Mutex<()>,
    /// The batches whose note is being written.
    noting: Mutex<BTreeSet<BatchId>>,
}

struct Watched {
    task: TaskId,
    last: Instant,
}

/// What a batch is read from: the journal of the task, the run of the human and those below it.
pub(crate) struct Journals {
    pub state: TaskState,
    task: Vec<EventEnvelope<TaskEvent>>,
    pub runs: Vec<(ExecutionId, Vec<EventEnvelope<ExecutionEvent>>)>,
}

impl Batches {
    pub fn new(group: Duration) -> Self {
        Self {
            group,
            watched: Mutex::default(),
            writing: Mutex::default(),
            noting: Mutex::default(),
        }
    }

    pub fn forget(&self, task: &TaskId) {
        lock(&self.watched).retain(|_, w| w.task != *task);
    }

    /// One writer at a time in the logbooks. Never held across an `.await`.
    pub fn write(&self) -> MutexGuard<'_, ()> {
        lock(&self.writing)
    }

    /// `false`: its note is already being written.
    pub fn start_note(&self, batch: &BatchId) -> bool {
        lock(&self.noting).insert(batch.clone())
    }

    pub fn end_note(&self, batch: &BatchId) {
        lock(&self.noting).remove(batch);
    }

    pub fn noting(&self, among: &[BatchEntry]) -> Vec<BatchId> {
        let noting = lock(&self.noting);
        let ids = among.iter().map(|e| &e.batch);
        ids.filter(|id| noting.contains(id)).cloned().collect()
    }

    /// Whether the caller must start the background task of this run.
    fn touch(&self, task: &TaskId, main: ExecutionId) -> bool {
        let now = Instant::now();
        let watched = Watched {
            task: task.clone(),
            last: now,
        };
        lock(&self.watched).insert(main, watched).is_none()
    }

    /// When to look at the run; `None` when it is time, and it is not watched any more.
    fn next(&self, main: &ExecutionId) -> Option<Instant> {
        let mut watched = lock(&self.watched);
        let due = watched.get(main)?.last + self.group;
        if due > Instant::now() {
            return Some(due);
        }
        watched.remove(main);
        None
    }

    pub fn grouped(&self) -> SignedDuration {
        SignedDuration::try_from(self.group).unwrap_or(SignedDuration::MAX)
    }
}

/// Something happened in a run.
pub(crate) fn on_execution_event(core: &Arc<Core>, execution: &ExecutionId) {
    let Some(exec) = core.exec_ref(execution) else {
        return;
    };
    let Ok(runtime) = core.task(&exec.task) else {
        return;
    };
    if exec.reviews {
        // Not work of the task.
        return;
    }
    let main = runtime.read(|s| s.main_run(execution));
    let family = family_of(&runtime, &main);
    let quiet = |run| core.read_exec(run, |state| at_rest([state])) != Some(false);
    let at_rest = family.iter().all(quiet);
    folder_marks::on_execution_event(core, &exec.task, &main, family, at_rest);
    watch(core, &exec.task, main);
}

/// Events were lost on the way: any run may have ended a batch.
pub(crate) fn on_lost_events(core: &Arc<Core>) {
    for execution in core.engine.open_executions() {
        on_execution_event(core, &execution);
    }
    let core = Arc::clone(core);
    tokio::spawn(async move {
        tokio::time::sleep(core.batches.group).await;
        close_forgotten(core).await;
    });
}

fn watch(core: &Arc<Core>, task: &TaskId, main: ExecutionId) {
    if !core.batches.touch(task, main.clone()) {
        return;
    }
    let (core, task) = (Arc::clone(core), task.clone());
    tokio::spawn(async move {
        let mut stop = core.subscribe_shutdown();
        while let Some(due) = core.batches.next(&main) {
            tokio::select! {
                _ = stop.changed() => return,
                () = tokio::time::sleep_until(due) => {}
            }
        }
        let at = Arc::clone(&core);
        let closing = tokio::task::spawn_blocking(move || {
            if let Some(batch) = close(&at, &task, &main, true) {
                crate::task_concierge::batch_closed(&at, &task, batch);
            }
        });
        if let Err(e) = closing.await {
            tracing::warn!(error = %e, "closing the batches of a run");
        }
    });
}

/// Writes down the batches of this run that are over. Returns the last one, to be noted.
/// `look`: Git may read the folders, which takes seconds in a large repository.
fn close(core: &Core, task: &TaskId, main: &ExecutionId, look: bool) -> Option<BatchId> {
    let written = try_close(core, task, main, look);
    written.unwrap_or_else(|e| {
        tracing::warn!(%task, execution = %main, error = %e.message, "cannot close a batch");
        None
    })
}

fn try_close(
    core: &Core,
    task: &TaskId,
    main: &ExecutionId,
    look: bool,
) -> ApiResult<Option<BatchId>> {
    let began = std::time::Instant::now();
    let runtime = core.task(task)?;
    // Not worth reading the journals while an agent works: its end makes another event.
    let family = family_of(&runtime, main);
    let states = family.iter().filter_map(|run| core.exec_state(run));
    let states = states.collect::<Vec<_>>();
    if states.is_empty() || !at_rest(&states) {
        return Ok(None);
    }
    let mut journals = Journals::read(&runtime, main)?;
    let Some(record) = &journals.state.record else {
        return Ok(None);
    };
    let after = journals.state.batches_until.get(main).copied();
    let folders = Folders::of(core, record, &family);
    let mut moves = journals.moves();
    let new = moves.last().is_some_and(|m| after.is_none_or(|a| m.at > a));
    let read = look && new && folder_marks::wanted(core, &runtime, main, &folders, &moves);
    if read {
        folder_marks::read_now(core, &runtime, main, &folders);
        // The agents may have gone on meanwhile.
        journals = Journals::read(&runtime, main)?;
        moves = journals.moves();
    }
    let mut found = journals.cut(core.batches.grouped(), after, ASKED_CHARS);
    if read {
        still_grouping(&mut found, core.batches.grouped(), Timestamp::now());
    }
    if let [only] = found.as_mut_slice() {
        count_exactly(core, task, &journals.state, only);
    }
    for batch in found.iter_mut().filter(|_| look) {
        if !batch.facts.files.is_some_and(|f| f.exact) {
            folder_marks::complete(core, &runtime, &folders, &journals.runs, &moves, batch);
        }
    }
    if !look {
        // Commands may have changed files in this one: it is for the next look, and those
        // after it too, or it would never be written.
        let unsure = |b: &BatchClosed| b.facts.is_empty() && moved(&moves, b);
        let sure = found.iter().position(unsure).unwrap_or(found.len());
        found.truncate(sure);
    }
    found.retain(|batch| !batch.facts.is_empty());
    if look && !found.is_empty() {
        add_orphans(core, task, main, &mut found);
    }
    let _one_writer = core.batches.write();
    let until = runtime.read(|state| state.batches_until.get(main).copied());
    // Written by somebody else meanwhile.
    if until != after {
        return Ok(None);
    }
    let mut last = None;
    let mut took = Some(began.elapsed());
    for mut batch in found {
        batch.number = runtime.read(TaskState::next_batch_number);
        last = Some(batch.batch.clone());
        let traced = core.tracer.is_on().then(|| batch.clone());
        core.append_task(task, TaskEvent::BatchClosed(Box::new(batch)))?;
        if let Some(batch) = traced {
            crate::traced::batch(&core.tracer, task, &batch, took.take());
        }
    }
    Ok(last)
}

/// Git took its time, and a batch may have ended meanwhile: what comes next within `group` still
/// belongs to it. Its own events bring the next look.
fn still_grouping(found: &mut Vec<BatchClosed>, group: SignedDuration, now: Timestamp) {
    found.pop_if(|last| now.duration_since(last.ended_at) < group);
}

/// The files nobody published, each in the batch that last wrote it. A folder that cannot be read
/// takes nothing from the entry.
fn add_orphans(core: &Core, task: &TaskId, main: &ExecutionId, found: &mut [BatchClosed]) {
    let files = match crate::orphans::find_dated(core, task, main) {
        Ok(files) => files,
        Err(e) => {
            tracing::warn!(%task, execution = %main, error = %e.message, "unpublished files");
            return;
        }
    };
    for (path, at) in files {
        let mut batches = found.iter_mut();
        if let Some(batch) = batches.find(|b| b.started_at <= at && at <= b.ended_at) {
            batch.facts.orphans.push(path);
        }
    }
}

/// What the repositories of `main` held before its last batch, by name. `None` when it is not
/// known. Reads the journals and Git.
pub(crate) fn before_last(
    core: &Core,
    task: &TaskId,
    main: &ExecutionId,
) -> Option<BTreeMap<String, String>> {
    let runtime = core.task(task).ok()?;
    let journals = Journals::read(&runtime, main)
        .inspect_err(|e| tracing::warn!(%task, error = %e.message, "reading the last batch"))
        .ok()?;
    let state = &journals.state;
    let after = state.batches_until.get(main).copied();
    let open = journals.cut(core.batches.grouped(), after, 0).pop();
    let started = open.map(|b| b.started_at).or_else(|| {
        let mut closed = state.logbook.iter().rev();
        closed
            .find(|e| e.batch.execution() == *main)
            .map(|e| e.started_at)
    })?;
    let folders = Folders::of(core, state.record.as_ref()?, &family_of(&runtime, main));
    let moves = journals.moves();
    let of_main = (main, &folders);
    folder_marks::before(core, &runtime, of_main, &journals.runs, &moves, started)
}

fn moved(moves: &[Move], batch: &BatchClosed) -> bool {
    let mut at = moves.iter().map(|m| m.at);
    at.any(|at| batch.started_at <= at && at <= batch.ended_at)
}

/// The run of the human, then those its agents started.
fn family_of(runtime: &TaskRuntime, main: &ExecutionId) -> Vec<ExecutionId> {
    runtime.read(|state| {
        let below = state.record.iter().flat_map(|r| r.runs_below(main));
        let below = below.map(|run| run.execution.clone());
        std::iter::once(main.clone()).chain(below).collect()
    })
}

/// Git counts every file, those a command wrote too, but for the whole task: this is the count
/// of the batch only when there is no other, in a worktree of its own.
fn count_exactly(core: &Core, task: &TaskId, state: &TaskState, batch: &mut BatchClosed) {
    let Some(record) = state.record.as_ref().filter(|_| state.logbook.is_empty()) else {
        return;
    };
    let alone = state.logbook_more == 0 && record.human_executions().count() == 1;
    let own = core.read_exec(&batch.batch.execution(), |run| {
        let place = run.workspace.as_ref();
        place.is_some_and(|w| w.mode == WorkMode::Worktree)
    });
    if !alone || own != Some(true) {
        return;
    }
    if let Some(count) = core.files.of(task).filter(|c| c.at >= batch.ended_at) {
        batch.facts.files = Some(count);
    }
}

impl Journals {
    pub fn read(runtime: &TaskRuntime, main: &ExecutionId) -> ApiResult<Self> {
        let folder = &runtime.folder;
        let runs = family_of(runtime, main).into_iter().map(|run| {
            let events = honeypot_store::read_from(folder.run_events(&run), 1)?;
            Ok((run, events))
        });
        Ok(Self {
            runs: runs.collect::<ApiResult<_>>()?,
            // After the runs: what an agent changed in the task before an event of its run is there.
            task: honeypot_store::read_from(folder.events(), 1)?,
            state: runtime.state(),
        })
    }

    fn cut(
        &self,
        group: SignedDuration,
        after: Option<Timestamp>,
        asked_chars: usize,
    ) -> Vec<BatchClosed> {
        let family = self.family(asked_chars);
        family.map_or_else(Vec::new, |family| cut(&family, group, after))
    }

    fn moves(&self) -> Vec<Move> {
        let family = self.family(0);
        family.map_or_else(Vec::new, |family| moves(&family))
    }

    fn family(&self, asked_chars: usize) -> Option<Family<'_>> {
        Some(Family {
            record: self.state.record.as_ref()?,
            task: &self.task,
            runs: &self.runs,
            asked_chars,
        })
    }

    /// The requests of a batch already in the logbook, longer than it keeps them.
    pub fn asked(&self, core: &Core, entry: &BatchEntry, chars: usize) -> Vec<String> {
        let state = &self.state;
        let main = state.main_run(&entry.batch.execution());
        let before = state
            .logbook
            .iter()
            .rev()
            .find(|e| e.number < entry.number && state.main_run(&e.batch.execution()) == main);
        let found = self.cut(core.batches.grouped(), before.map(|e| e.ended_at), chars);
        let same = found.into_iter().find(|b| b.batch == entry.batch);
        same.map_or_else(|| entry.asked.clone(), |b| b.asked)
    }
}

/// At startup, before anything can launch or resume a run: the stop of the service ended the
/// batches of the runs it cut. Without Git, everything waits for this one: [`close_forgotten`]
/// writes, a moment later, those where only commands may have changed files.
pub(crate) async fn close_interrupted(core: &Arc<Core>) {
    let core = Arc::clone(core);
    let closing = tokio::task::spawn_blocking(move || {
        let mut mains = BTreeSet::new();
        for execution in &core.startup.interrupted {
            let execution = ExecutionId::from(execution.as_str());
            if let Some(exec) = core.exec_ref(&execution)
                && let Ok(runtime) = core.task(&exec.task)
            {
                mains.insert((exec.task, runtime.read(|s| s.main_run(&execution))));
            }
        }
        for (task, main) in mains {
            close_late(&core, &task, &main, false);
        }
    });
    if let Err(e) = closing.await {
        tracing::warn!(error = %e, "closing the batches of the last start");
    }
}

/// The batches nobody saw end: at startup, those that ended just before the last stop.
pub(crate) async fn close_forgotten(core: Arc<Core>) {
    let looking = tokio::task::spawn_blocking(move || {
        let now = Timestamp::now();
        let board = core.board();
        for (task, record) in &board.tasks {
            for main in record.human_executions() {
                if core.is_stopping() {
                    return;
                }
                let ended = core.read_exec(main, |state| state.updated_at).flatten();
                let Ok(runtime) = core.task(task) else { break };
                let until = runtime.read(|state| state.batches_until.get(main).copied());
                let recent = ended.is_some_and(|at| now.duration_since(at) < LOOK_BACK);
                if recent && until.is_none_or(|until| ended > Some(until)) {
                    close_late(&core, task, main, true);
                }
            }
        }
    });
    if let Err(e) = looking.await {
        tracing::warn!(error = %e, "looking for the batches nobody saw end");
    }
}

fn close_late(core: &Arc<Core>, task: &TaskId, main: &ExecutionId, look: bool) {
    let Some(batch) = close(core, task, main, look) else {
        return;
    };
    let ended = core
        .task(task)
        .ok()
        .and_then(|t| t.read(|s| s.batch(&batch).map(|e| e.ended_at)));
    if ended.is_some_and(|at| Timestamp::now().duration_since(at) < NOTE_BACK) {
        crate::task_concierge::batch_closed(core, task, batch);
    }
}

pub(crate) fn unknown_batch(batch: &BatchId) -> ApiError {
    ApiError::not_found("unknown_batch", format!("no batch {batch} in the logbook"))
}

#[cfg(test)]
mod tests {
    use honeypot_core::batch::{BatchFacts, BatchOutcome};

    use super::*;

    #[test]
    fn a_batch_that_ended_while_git_was_read_waits_for_what_comes_next() {
        let start: Timestamp = "2026-01-05T10:00:00Z".parse().unwrap();
        let at = |seconds| start + SignedDuration::from_secs(seconds);
        let batch = |seq, end| BatchClosed {
            batch: BatchId::new(&"20260105-100000-run0".into(), seq),
            number: 0,
            asked: Vec::new(),
            started_at: start,
            ended_at: at(end),
            outcome: BatchOutcome::Ended,
            facts: BatchFacts::default(),
            last_words: None,
            upto: Default::default(),
        };
        let group = SignedDuration::from_secs(60);
        let mut found = vec![batch(1, 10), batch(9, 100)];
        still_grouping(&mut found, group, at(130));
        assert_eq!(found, [batch(1, 10)]);

        let mut over = vec![batch(1, 10), batch(9, 100)];
        still_grouping(&mut over, group, at(160));
        assert_eq!(over.len(), 2);
    }
}
