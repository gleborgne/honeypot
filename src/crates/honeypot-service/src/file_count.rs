//! How many files each task changed, counted with Git.
//!
//! Never on a request: a count takes seconds in a large repository. It is made in the
//! background once the agents are quiet, and kept in memory. Without one, a task shows what its
//! agents said they wrote.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use honeypot_core::projection::{Activity, ExecutionState, FileCount, TaskRecord};
use honeypot_core::{ExecutionEvent, ExecutionId, ExecutionStatus, TaskId, WorkMode};
use honeypot_git::Repo;
use honeypot_workspace::WorkspaceError;
use honeypot_workspace::marks::start_ref;
use tokio::time::Instant;

use crate::core::{Core, Frame, lock};

/// The agents must be still for this long: they often write several files in a row.
const QUIET: Duration = Duration::from_secs(2);
/// Agents that never stop are counted all the same.
const LONGEST_WAIT: Duration = Duration::from_secs(30);
/// Longest time for one Git command, even in a very large repository.
pub(crate) const GIT_LIMIT: Duration = Duration::from_secs(120);

#[derive(Default)]
pub(crate) struct FileCounts {
    tasks: Mutex<HashMap<TaskId, Counted>>,
    /// Held during the count of a folder: two tasks may work in the same one.
    folders: Mutex<HashMap<PathBuf, Arc<Mutex<()>>>>,
}

struct Counted {
    /// The runs that did something since the last count.
    touched: BTreeSet<ExecutionId>,
    first_touch: Instant,
    last_touch: Instant,
    /// Its background task runs: one for each task.
    working: bool,
    places: BTreeMap<PlaceKey, HashSet<u64>>,
    total: Option<FileCount>,
    /// The main branch that has all of it ([`crate::landed`]).
    landed: Option<String>,
}

/// The run is part of it: two runs on the same branch of the human each have their start.
pub(crate) type PlaceKey = (ExecutionId, PathBuf);

/// A folder where a run works.
pub(crate) struct Place {
    pub repo: String,
    pub base: Base,
    /// The changes in it are those of the run, whenever they are counted.
    pub own: bool,
}

pub(crate) enum Base {
    /// The code before the first step; the first checkpoint for an old run.
    Start(Option<String>),
    Commit(String),
}

impl FileCounts {
    pub fn of(&self, task: &TaskId) -> Option<FileCount> {
        lock(&self.tasks).get(task)?.total
    }

    pub fn landed(&self, task: &TaskId) -> Option<String> {
        lock(&self.tasks).get(task)?.landed.clone()
    }

    pub fn forget(&self, task: &TaskId) {
        lock(&self.tasks).remove(task);
    }

    /// Whether the caller must start the background task.
    fn touch(&self, task: &TaskId, runs: impl IntoIterator<Item = ExecutionId>) -> bool {
        let now = Instant::now();
        let mut tasks = lock(&self.tasks);
        let counted = tasks.entry(task.clone()).or_insert_with(|| Counted {
            touched: BTreeSet::new(),
            first_touch: now,
            last_touch: now,
            working: false,
            places: BTreeMap::new(),
            total: None,
            landed: None,
        });
        if counted.touched.is_empty() {
            counted.first_touch = now;
        }
        counted.last_touch = now;
        counted.touched.extend(runs);
        !std::mem::replace(&mut counted.working, true)
    }

    /// The runs to count, or how long to wait before; `None` when the task is gone or has
    /// nothing left to count.
    fn next(&self, task: &TaskId) -> Option<Result<BTreeSet<ExecutionId>, Instant>> {
        let mut tasks = lock(&self.tasks);
        let counted = tasks.get_mut(task)?;
        if counted.touched.is_empty() {
            counted.working = false;
            return None;
        }
        let due = (counted.last_touch + QUIET).min(counted.first_touch + LONGEST_WAIT);
        Some(if due > Instant::now() {
            Err(due)
        } else {
            Ok(std::mem::take(&mut counted.touched))
        })
    }

    /// To hold while Git reads this folder.
    pub fn folder(&self, folder: &Path) -> Arc<Mutex<()>> {
        let mut folders = lock(&self.folders);
        folders.retain(|_, held| Arc::strong_count(held) > 1);
        Arc::clone(folders.entry(folder.to_owned()).or_default())
    }
}

/// An action ended, or a run stopped.
pub(crate) fn on_execution_event(
    core: &Arc<Core>,
    execution: &ExecutionId,
    event: &ExecutionEvent,
) {
    let changes = match event {
        ExecutionEvent::ToolResult { agent, call_id, .. } => {
            !only_looked(core, execution, agent, call_id)
        }
        ExecutionEvent::BackgroundCommandChanged(_) => true,
        ExecutionEvent::StatusChanged { status, .. } => *status != ExecutionStatus::Running,
        _ => false,
    };
    if !changes {
        return;
    }
    let Some(exec) = core.exec_ref(execution) else {
        return;
    };
    if core.files.touch(&exec.task, [execution.clone()]) {
        tokio::spawn(keep_counting(Arc::clone(core), exec.task));
    }
}

/// The human did something with Git in a folder of the task.
pub(crate) fn recount(core: &Arc<Core>, task: &TaskId) {
    let board = core.board();
    let Some(record) = board.tasks.get(task) else {
        return;
    };
    let runs = record.executions.iter().map(|run| run.execution.clone());
    if core.files.touch(task, runs) {
        tokio::spawn(keep_counting(Arc::clone(core), task.clone()));
    }
}

/// The call changed no file. The state may be ahead of the event: what is not known counts.
fn only_looked(core: &Core, execution: &ExecutionId, agent: &str, call: &str) -> bool {
    let last = core.read_exec(execution, |state| {
        let last = state.agents.get(agent)?.pulse.last_action.as_ref()?;
        (last.call == call).then_some(last.activity)
    });
    matches!(
        last.flatten(),
        Some(Activity::Exploring | Activity::Waiting)
    )
}

/// At startup: the counts were in memory. One task after the other.
pub(crate) async fn count_open_tasks(core: Arc<Core>) {
    let board = core.board();
    for (task, record) in board.tasks.iter().filter(|(_, r)| !r.is_closed()) {
        let mut runs = BTreeSet::new();
        for ((run, folder), place) in places(&core, record) {
            let unfinished = || core.read_exec(&run, |state| !state.is_finished()) == Some(true);
            // On the branch of the human, what changed since the end of a run is not all from it.
            if folder.is_dir() && (place.own || unfinished()) {
                runs.insert(run);
            }
        }
        if !runs.is_empty() && core.files.touch(task, runs) {
            keep_counting(Arc::clone(&core), task.clone()).await;
        }
        if core.is_stopping() {
            return;
        }
    }
}

async fn keep_counting(core: Arc<Core>, task: TaskId) {
    let mut stop = core.subscribe_shutdown();
    while let Some(next) = core.files.next(&task) {
        match next {
            Err(due) => tokio::select! {
                _ = stop.changed() => return,
                () = tokio::time::sleep_until(due) => {}
            },
            Ok(runs) => count(&core, &task, runs).await,
        }
    }
}

async fn count(core: &Arc<Core>, task: &TaskId, runs: BTreeSet<ExecutionId>) {
    let counting = {
        let (core, task) = (Arc::clone(core), task.clone());
        tokio::task::spawn_blocking(move || count_now(&core, &task, &runs))
    };
    if let Err(e) = counting.await {
        tracing::warn!(task = %task, error = %e, "counting the files of a task");
    }
}

fn count_now(core: &Core, task: &TaskId, runs: &BTreeSet<ExecutionId>) {
    let board = core.board();
    // The worktrees of a closed task are gone, those of a deleted one are leaving: what was
    // counted stays true.
    let Some(record) = board.tasks.get(task).filter(|r| !r.is_closed()) else {
        return;
    };
    let mut known = match lock(&core.files.tasks).get(task) {
        Some(counted) => counted.places.clone(),
        None => return,
    };
    let places = places(core, record);
    let own = own_folders(&places);
    known.retain(|key, _| places.contains_key(key));
    let mut complete = !places.is_empty();
    for (key, place) in places {
        let (run, folder) = &key;
        let due = runs.contains(run) || (place.own && !known.contains_key(&key));
        if core.is_stopping() {
            return;
        }
        if due && folder.is_dir() {
            let held = core.files.folder(folder);
            let _one_at_a_time = lock(&held);
            match changed(run, folder, &place) {
                Ok(Some(files)) => {
                    known.insert(key, files);
                    continue;
                }
                Ok(None) => {}
                Err(e) => {
                    tracing::debug!(folder = %folder.display(), error = %e, "counting files");
                }
            }
            known.remove(&key);
            complete = false;
        } else if !known.contains_key(&key) {
            complete = false;
        }
    }
    let files: HashSet<u64> = known.values().flatten().copied().collect();
    let total = complete.then(|| FileCount {
        count: files.len() as u32,
        exact: true,
        at: core.now(),
    });
    let changed = with_changes(&known, &own);
    let landed = total.and_then(|_| crate::landed::branch(&changed));
    let before = {
        let mut tasks = lock(&core.files.tasks);
        let Some(counted) = tasks.get_mut(task) else {
            return;
        };
        counted.places = known;
        let moved = counted.landed != landed;
        counted.landed.clone_from(&landed);
        (std::mem::replace(&mut counted.total, total), moved)
    };
    let (before, moved) = before;
    // Without an earlier count, it may have been merged long ago.
    if let Some(main) = landed.filter(|_| moved && before.is_some()) {
        crate::delivered::seen(core, task, &folders_of(changed), &main);
    }
    if moved || before.map(|b| b.count) != total.map(|t| t.count) {
        core.publish(Frame::TaskGlanceChanged { task: task.clone() });
    }
}

fn own_folders(places: &BTreeMap<PlaceKey, Place>) -> HashSet<PlaceKey> {
    let own = places.iter().filter(|(_, place)| place.own);
    own.map(|(key, _)| key.clone()).collect()
}

/// The folders where something changed, and whether they are of the task alone.
fn with_changes(
    known: &BTreeMap<PlaceKey, HashSet<u64>>,
    own: &HashSet<PlaceKey>,
) -> BTreeMap<PathBuf, bool> {
    let changed = known.iter().filter(|(_, files)| !files.is_empty());
    changed
        .map(|(key, _)| (key.1.clone(), own.contains(key)))
        .collect()
}

fn folders_of(changed: BTreeMap<PathBuf, bool>) -> Vec<PathBuf> {
    changed.into_keys().collect()
}

/// Only whether the counted work is in the main branch: the human may have merged it.
pub(crate) fn look_landed(core: &Core, task: &TaskId) {
    let board = core.board();
    let Some(record) = board.tasks.get(task) else {
        return;
    };
    let known = match lock(&core.files.tasks).get(task) {
        Some(counted) if counted.total.is_some() && !counted.working => counted.places.clone(),
        _ => return,
    };
    let own = own_folders(&places(core, record));
    let changed = with_changes(&known, &own);
    let landed = crate::landed::branch(&changed);
    let moved = match lock(&core.files.tasks).get_mut(task) {
        // Counted meanwhile: that is newer.
        Some(counted) if !counted.working && counted.landed != landed => {
            counted.landed.clone_from(&landed);
            true
        }
        _ => false,
    };
    if moved {
        if let Some(main) = landed {
            crate::delivered::seen(core, task, &folders_of(changed), &main);
        }
        core.publish(Frame::TaskGlanceChanged { task: task.clone() });
    }
}

/// The folders where the runs of a task work, each with what it is compared with.
pub(crate) fn places(core: &Core, record: &TaskRecord) -> BTreeMap<PlaceKey, Place> {
    let mut found = BTreeMap::new();
    for run in &record.executions {
        let read = core.read_exec(&run.execution, |state| {
            // A run started by an agent works in the worktree of that agent.
            places_of(&run.execution, state, run.origin.is_some())
        });
        found.extend(read.into_iter().flatten());
    }
    found
}

fn places_of(run: &ExecutionId, state: &ExecutionState, below: bool) -> Vec<(PlaceKey, Place)> {
    let mut found = Vec::new();
    if let Some(workspace) = &state.workspace {
        let own = workspace.mode == WorkMode::Worktree;
        for repo in workspace.repos.iter().filter(|_| !(own && below)) {
            let first = state.checkpoints.iter().find(|c| c.repo == repo.name);
            let place = Place {
                repo: repo.name.clone(),
                base: Base::Start(first.map(|c| c.git_ref.clone())),
                own,
            };
            found.push(((run.clone(), repo.workdir.clone()), place));
        }
    }
    // Once merged, its changes are in the worktree it came from.
    for repo in (state.worktrees.iter().filter(|w| !w.integrated)).flat_map(|w| &w.repos) {
        let place = Place {
            repo: repo.name.clone(),
            base: Base::Commit(repo.base.clone()),
            own: true,
        };
        found.push(((run.clone(), repo.workdir.clone()), place));
    }
    found
}

/// The files that differ from the base; the same file in two worktrees is one file. `None`
/// when nothing is left to compare with.
fn changed(
    run: &ExecutionId,
    folder: &Path,
    place: &Place,
) -> Result<Option<HashSet<u64>>, WorkspaceError> {
    let base = match &place.base {
        Base::Start(first) => start_ref(folder, run.as_str(), first.as_deref())?,
        Base::Commit(commit) => Some(commit.clone()),
    };
    let git = Repo::open(folder)?.within(GIT_LIMIT);
    let Some(base) = base else {
        return Ok(None);
    };
    if git.resolve(&base)?.is_none() {
        return Ok(None);
    }
    let files = git.changes_between(&base, &git.working_tree_id()?)?;
    let mark = |path: &str| {
        let mut hasher = DefaultHasher::new();
        (&place.repo, path).hash(&mut hasher);
        hasher.finish()
    };
    Ok(Some(files.iter().map(|f| mark(&f.path)).collect()))
}
