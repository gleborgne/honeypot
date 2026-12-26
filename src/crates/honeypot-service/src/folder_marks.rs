//! The files a batch changed by commands, which no agent tells: Git reads what the folders of a
//! run hold when a batch begins and when it ends, and the difference is the work of the batch
//! (`honeypot_core::batch::around` says when that is sure).
//!
//! Never on a request, and nothing here is needed: without a mark, a batch shows what its agents
//! said they wrote. The marks are live state, in the folder of the run.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use honeypot_core::batch::{FolderMark, Move, around};
use honeypot_core::projection::FileCount;
use honeypot_core::{
    BatchClosed, EventEnvelope, ExecutionEvent, ExecutionId, TaskId, projection::TaskRecord,
};
use honeypot_git::Repo;
use honeypot_store::{read_json, write_json};
use honeypot_workspace::WorkspaceError;
use honeypot_workspace::marks::start_ref;
use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};

use crate::core::{Core, TaskRuntime, lock};
use crate::file_count::{Base, GIT_LIMIT, Place, places};

/// Most marks kept for one folder, the latest ones.
const KEPT: usize = 32;
/// In a folder the human works in too, a mark says what a batch did only this close to it.
const SOON: SignedDuration = SignedDuration::from_secs(60);

#[derive(Default)]
pub(crate) struct FolderMarks {
    /// Held to read or change a file of marks: Windows does not replace a file that is open.
    file: Mutex<()>,
    /// The runs of the human whose agents are at work.
    working: Mutex<HashSet<ExecutionId>>,
    /// Those whose folders are being read because a batch begins.
    reading: Mutex<HashSet<ExecutionId>>,
}

type Journal = (ExecutionId, Vec<EventEnvelope<ExecutionEvent>>);

#[derive(Default, Serialize, Deserialize)]
struct Stored {
    /// By folder, oldest first.
    folders: BTreeMap<String, Vec<FolderMark>>,
}

/// The folders of a run of the human and of the runs below it.
pub(crate) struct Folders(BTreeMap<PathBuf, (ExecutionId, Place)>);

impl Folders {
    pub fn of(core: &Core, record: &TaskRecord, family: &[ExecutionId]) -> Self {
        let mut found = BTreeMap::new();
        // The worktrees of a closed task are gone.
        if !record.is_closed() {
            for ((run, folder), place) in places(core, record) {
                if family.contains(&run) && folder.is_dir() {
                    found.entry(folder).or_insert((run, place));
                }
            }
        }
        Self(found)
    }
}

/// `at_rest`: nobody works in the run any more. The first sign of work reads its folders, before
/// its agents write if they leave the time for it.
pub(crate) fn on_execution_event(
    core: &Arc<Core>,
    task: &TaskId,
    main: &ExecutionId,
    family: Vec<ExecutionId>,
    at_rest: bool,
) {
    let marks = &core.folder_marks;
    if at_rest {
        lock(&marks.working).remove(main);
        return;
    }
    if !lock(&marks.working).insert(main.clone()) || !lock(&marks.reading).insert(main.clone()) {
        return;
    }
    let (core, task, main) = (Arc::clone(core), task.clone(), main.clone());
    tokio::task::spawn_blocking(move || {
        if let Ok(runtime) = core.task(&task)
            && let Some(record) = runtime.read(|state| state.record.clone())
        {
            let folders = Folders::of(&core, &record, &family);
            read_now(&core, &runtime, &main, &folders);
        }
        lock(&core.folder_marks.reading).remove(&main);
    });
}

/// Whether a folder was not read since the last move of the agents.
pub(crate) fn wanted(
    core: &Core,
    runtime: &TaskRuntime,
    main: &ExecutionId,
    folders: &Folders,
    moves: &[Move],
) -> bool {
    let Some(last) = moves.last() else {
        return false;
    };
    let stored = {
        let _no_writer = lock(&core.folder_marks.file);
        stored(runtime, main)
    };
    folders.0.keys().any(|folder| {
        let marks = stored.folders.get(&key(folder));
        !marks.is_some_and(|marks| marks.iter().any(|m| last.at <= m.from))
    })
}

/// Reads the folders with Git, one after the other, and keeps what they hold.
pub(crate) fn read_now(core: &Core, runtime: &TaskRuntime, main: &ExecutionId, folders: &Folders) {
    let mut found = Vec::new();
    for folder in folders.0.keys() {
        if core.is_stopping() {
            return;
        }
        let held = core.files.folder(folder);
        let _one_at_a_time = lock(&held);
        let from = Timestamp::now();
        let read = Repo::open(folder).and_then(|git| git.within(GIT_LIMIT).working_tree_id());
        match read {
            Ok(tree) => {
                let to = Timestamp::now();
                found.push((key(folder), FolderMark { from, to, tree }));
            }
            Err(e) => {
                tracing::debug!(folder = %folder.display(), error = %e, "reading a folder");
            }
        }
    }
    if found.is_empty() {
        return;
    }
    let _one_writer = lock(&core.folder_marks.file);
    // Deleted meanwhile: its folder must not come back.
    if !runtime.folder.run_dir(main).is_dir() {
        return;
    }
    let mut stored = stored(runtime, main);
    for (folder, mark) in found {
        let marks = stored.folders.entry(folder).or_default();
        marks.push(mark);
        marks.sort_by_key(|m| m.from);
        let over = marks.len().saturating_sub(KEPT);
        marks.drain(..over);
    }
    if let Err(e) = write_json(&runtime.folder.run_folder_marks(main), &stored) {
        tracing::warn!(execution = %main, error = %e, "keeping what the folders hold");
    }
}

/// Adds to the facts of the batch the files Git saw change: "at least", like those the agents
/// said they wrote. `moves`: those of the whole run.
pub(crate) fn complete(
    core: &Core,
    runtime: &TaskRuntime,
    folders: &Folders,
    runs: &[Journal],
    moves: &[Move],
    batch: &mut BatchClosed,
) {
    let Some((main, _)) = runs.first() else {
        return;
    };
    let mut stored = {
        let _no_writer = lock(&core.folder_marks.file);
        stored(runtime, main)
    };
    let during = |m: &&Move| batch.started_at <= m.at && m.at <= batch.ended_at;
    let command = moves.iter().filter(during).any(|m| m.command);
    let mut files = HashSet::new();
    let mut seen_at = None;
    for (folder, (run, place)) in &folders.0 {
        // The human works there too: a difference proves something only with a command, and an
        // entry that is there anyway keeps what is known for sure.
        if !place.own && (!command || batch.facts.files.is_some()) {
            continue;
        }
        let Some(born) = born(runs, run, folder, &place.base) else {
            continue;
        };
        // What the agents did before the folder existed was done elsewhere.
        let here: Vec<Move> = moves.iter().filter(|m| m.at >= born).copied().collect();
        let of_batch = |marks: &[FolderMark]| {
            let found = around(marks, &here, batch.started_at, batch.ended_at);
            found.map(|(before, after)| (before.clone(), after.clone()))
        };
        let mut marks = stored.folders.remove(&key(folder)).unwrap_or_default();
        let held = core.files.folder(folder);
        let _one_at_a_time = lock(&held);
        let mut found = of_batch(&marks);
        if found.is_none() {
            // The first batch in this folder: from the code it began with.
            marks.extend(first_mark(run, folder, &place.base, born));
            found = of_batch(&marks);
        }
        let Some((before, after)) = found else {
            continue;
        };
        let soon = batch.started_at.duration_since(before.to) <= SOON
            && after.from.duration_since(batch.ended_at)
                <= SOON.saturating_add(core.batches.grouped());
        if !place.own && !soon {
            continue;
        }
        match changed(folder, &before, &after) {
            Ok(paths) => {
                if !paths.is_empty() {
                    seen_at = seen_at.max(Some(after.to));
                }
                files.extend(paths.into_iter().map(|path| (place.repo.as_str(), path)));
            }
            Err(e) => {
                tracing::debug!(folder = %folder.display(), error = %e, "comparing a folder");
            }
        }
    }
    let Some(at) = seen_at else {
        return;
    };
    let known = batch.facts.files.map_or(0, |f| f.count);
    batch.facts.files = Some(FileCount {
        count: known.max(files.len() as u32),
        exact: false,
        at,
    });
}

/// What the repositories of the run `main` held when the batch begun at `started` first moved, by
/// name. `None` when one of them is not known: the changes would not be those of the batch.
pub(crate) fn before(
    core: &Core,
    runtime: &TaskRuntime,
    (main, folders): (&ExecutionId, &Folders),
    runs: &[Journal],
    moves: &[Move],
    started: Timestamp,
) -> Option<BTreeMap<String, String>> {
    let mut stored = {
        let _no_writer = lock(&core.folder_marks.file);
        stored(runtime, main)
    };
    let mut found = BTreeMap::new();
    for (folder, (run, place)) in folders.0.iter().filter(|(_, (run, _))| run == main) {
        let born = born(runs, run, folder, &place.base)?;
        let here = || moves.iter().filter(|m| m.at >= born);
        let first = here().find(|m| m.at >= started)?.at;
        let previous = here().rfind(|m| m.at < started);
        let mut marks = stored.folders.remove(&key(folder)).unwrap_or_default();
        marks.extend(first_mark(run, folder, &place.base, born));
        let mark = marks
            .into_iter()
            .filter(|m| m.to <= first && previous.is_none_or(|p| p.at <= m.from))
            .max_by_key(|m| m.to)?;
        found.insert(place.repo.clone(), mark.tree);
    }
    (!found.is_empty()).then_some(found)
}

/// When the folder began to be the one of this run.
fn born(runs: &[Journal], run: &ExecutionId, folder: &Path, base: &Base) -> Option<Timestamp> {
    let (_, events) = runs.iter().find(|(id, _)| id == run)?;
    match base {
        Base::Start(_) => events.first().map(|e| e.ts),
        Base::Commit(_) => {
            let made = |e: &&EventEnvelope<ExecutionEvent>| match &e.event {
                ExecutionEvent::WorktreeCreated { repos, .. } => {
                    repos.iter().any(|repo| repo.workdir == folder)
                }
                _ => false,
            };
            events.iter().rev().find(made).map(|e| e.ts)
        }
    }
}

/// The code the folder held at first.
fn first_mark(
    run: &ExecutionId,
    folder: &Path,
    base: &Base,
    born: Timestamp,
) -> Option<FolderMark> {
    let tree = match base {
        Base::Start(first) => start_ref(folder, run.as_str(), first.as_deref())
            .inspect_err(|e| {
                tracing::debug!(folder = %folder.display(), error = %e, "the first code");
            })
            .ok()??,
        Base::Commit(commit) => commit.clone(),
    };
    Some(FolderMark {
        from: born,
        to: born,
        tree,
    })
}

/// The paths that differ. Each Git command takes time: as few as possible.
fn changed(
    folder: &Path,
    before: &FolderMark,
    after: &FolderMark,
) -> Result<Vec<String>, WorkspaceError> {
    if before.tree == after.tree {
        return Ok(Vec::new());
    }
    let git = Repo::open(folder)?.within(GIT_LIMIT);
    match git.changes_between(&before.tree, &after.tree) {
        Ok(files) => Ok(files.into_iter().map(|file| file.path).collect()),
        // Git removed what the first mark read: which files changed is not known any more, only
        // that one did. The code of the beginning is no such mark: it names no content.
        Err(_) if before.from < before.to && !git.holds_tree(&before.tree)? => {
            Ok(vec![String::new()])
        }
        Err(e) => Err(e.into()),
    }
}

fn stored(runtime: &TaskRuntime, main: &ExecutionId) -> Stored {
    let path = runtime.folder.run_folder_marks(main);
    read_json(&path)
        .unwrap_or_else(|e| {
            tracing::warn!(file = %path.display(), error = %e, "unreadable marks, left aside");
            None
        })
        .unwrap_or_default()
}

fn key(folder: &Path) -> String {
    folder.to_string_lossy().into_owned()
}
