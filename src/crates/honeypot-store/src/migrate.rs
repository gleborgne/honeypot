//! One-time conversion of a data folder from one journal per project (all its tasks in
//! it) to one folder per task.
//!
//! The data is the user's: nothing is deleted or overwritten. Runs and images are
//! **copied**, and each old project journal is kept as `events.v1.jsonl`. Only disposable
//! things go: old project snapshots and our own leftovers (`tasks.partial/`).
//!
//! A crash at any point is repaired by calling the function again:
//!
//! 1. everything is read and checked before the first write;
//! 2. task folders are built in `tasks.partial/`, the new project journals are written
//!    next to the old ones as `events.jsonl.new`;
//! 3. renaming `tasks.partial` to `tasks` is the commit point. Before it, the next call
//!    starts again from scratch; after it, it only finishes the journal renames.
//!
//! An old journal can also show up when `tasks/` already exists (a project folder brought
//! back later). Task folders are then moved in one at a time, those already there are
//! left alone, and `events.jsonl.new` is written only once all are in place, so that its
//! presence still means "nothing left to do but rename".

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};

use honeypot_core::event::{EventEnvelope, EventPayload, UpgradeError};
use honeypot_core::{ExecutionId, GlobalEvent, ProjectEvent, ProjectId, TaskEvent, TaskId};
use serde::Deserialize;
use serde::de::Error as _;
use serde_json::Value;

use crate::{DataLayout, EventLog, StoreError, TaskLayout, read_from};

const OLD_VERSION: u32 = 1;

/// What a call converted; all zero when there was nothing to do.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct MigrationReport {
    /// Project journals switched to the new format.
    pub projects: usize,
    /// Task folders created.
    pub tasks: usize,
    /// Run folders copied into them.
    pub runs: usize,
}

/// Converts the data folder to one folder per task. Meant to be called at every start,
/// before any journal is opened: with nothing to do it reads one line per project and
/// writes nothing.
pub fn migrate_to_task_folders(layout: &DataLayout) -> Result<MigrationReport, StoreError> {
    let mut report = MigrationReport::default();
    let projects = project_ids(layout)?;
    let committed = layout.tasks_dir().is_dir();
    let mut old = Vec::new();
    for project in projects {
        if committed && new_journal(layout, &project).is_file() {
            switch_journal(layout, &project)?;
            report.projects += 1;
        } else if is_old(&layout.project_events(&project))? {
            old.push(project);
        }
    }
    if old.is_empty() {
        return Ok(report);
    }

    let plan = Plan::read(layout, &old)?;
    let folders = plan.folders(layout)?;
    let partial = layout.root().join("tasks.partial");
    if exists(&partial)? {
        fs::remove_dir_all(&partial).map_err(on(&partial))?;
    }
    fs::create_dir_all(&partial).map_err(on(&partial))?;
    for (name, task) in &folders {
        let folder = TaskLayout::at(partial.join(name));
        report.runs += plan.build(layout, task, &folder)?;
        report.tasks += 1;
    }
    plan.warn_unowned_runs(layout, &old)?;
    append_todo_order(layout, &plan.todo_order)?;

    if committed {
        for name in folders.keys() {
            let to = layout.tasks_dir().join(name);
            fs::rename(partial.join(name), &to).map_err(on(&to))?;
        }
        fs::remove_dir(&partial).map_err(on(&partial))?;
    }
    for project in &old {
        let lines = plan.chats.get(project).map_or(&[][..], Vec::as_slice);
        // Through a temporary file: a `.new` journal that exists is complete.
        let tmp = layout.project_dir(project).join("events.jsonl.tmp");
        write_journal::<ProjectEvent>(&tmp, lines)?;
        fs::rename(&tmp, new_journal(layout, project)).map_err(on(&tmp))?;
    }
    if !committed {
        let tasks = layout.tasks_dir();
        fs::rename(&partial, &tasks).map_err(on(&tasks))?;
    }
    for project in &old {
        switch_journal(layout, project)?;
        report.projects += 1;
    }
    Ok(report)
}

/// One event of a journal, kept as JSON: the old types no longer exist.
type Line = EventEnvelope<Value>;

struct PlannedTask {
    id: TaskId,
    title: String,
    project: ProjectId,
    lines: Vec<Line>,
}

/// Everything read from the old journals, ready to be written.
#[derive(Default)]
struct Plan {
    tasks: BTreeMap<TaskId, PlannedTask>,
    chats: BTreeMap<ProjectId, Vec<Line>>,
    /// Task that each execution belongs to.
    runs: BTreeMap<String, TaskId>,
    todo_order: Vec<TaskId>,
}

impl Plan {
    fn read(layout: &DataLayout, projects: &[ProjectId]) -> Result<Self, StoreError> {
        let mut journals = Vec::new();
        for project in projects {
            journals.push((project, read_old(&layout.project_events(project))?));
        }

        // Who owns what, over all journals: later lines refer to it.
        let mut plan = Self::default();
        let mut deleted = BTreeSet::new();
        for (project, lines) in &journals {
            for line in lines {
                let event = &line.event;
                let Some(task) = text(event, "task").map(TaskId::from) else {
                    continue;
                };
                match text(event, "type") {
                    Some("task_created") => {
                        let planned = PlannedTask {
                            id: task.clone(),
                            title: text(event, "title").unwrap_or_default().to_owned(),
                            project: (*project).clone(),
                            lines: Vec::new(),
                        };
                        plan.tasks.insert(task, planned);
                    }
                    Some("task_deleted") => {
                        deleted.insert(task);
                    }
                    Some("execution_created") => {
                        if let Some(run) = text(event, "execution") {
                            plan.runs.insert(run.to_owned(), task);
                        }
                    }
                    _ => {}
                }
            }
        }
        let mut proposals = BTreeMap::new();
        for line in journals.iter().flat_map(|(_, lines)| lines) {
            if text(&line.event, "type") == Some("task_proposed")
                && let Some(proposal) = text(&line.event, "proposal")
                && let Some(run) = text(&line.event, "execution")
                && let Some(task) = plan.runs.get(run)
            {
                proposals.insert(proposal.to_owned(), task.clone());
            }
        }

        for (project, lines) in journals {
            let path = layout.project_events(project);
            let mut order = Vec::new();
            for mut line in lines {
                let kind = text(&line.event, "type").unwrap_or_default().to_owned();
                let task = match kind.as_str() {
                    "chat_created" => {
                        check::<ProjectEvent>(&path, &line)?;
                        plan.chats.entry(project.clone()).or_default().push(line);
                        continue;
                    }
                    "todo_reordered" => {
                        order = Vec::<TaskId>::deserialize(&line.event["order"])
                            .map_err(corrupted(&path, line.seq))?;
                        continue;
                    }
                    "task_deleted" => continue,
                    "task_proposed" | "stall_alert_dismissed" => text(&line.event, "execution")
                        .and_then(|run| plan.runs.get(run))
                        .cloned(),
                    "task_proposal_resolved" => text(&line.event, "proposal")
                        .and_then(|p| proposals.get(p))
                        .cloned(),
                    _ => text(&line.event, "task").map(TaskId::from),
                };
                if task.as_ref().is_some_and(|t| deleted.contains(t)) {
                    continue;
                }
                let Some(planned) = task.as_ref().and_then(|t| plan.tasks.get_mut(t)) else {
                    tracing::warn!(
                        path = %path.display(),
                        line = line.seq,
                        kind,
                        "event of an unknown task, not converted"
                    );
                    continue;
                };
                if let Some(event) = line.event.as_object_mut() {
                    if kind == "task_created" {
                        event.insert("projects".into(), vec![project.as_str()].into());
                    } else {
                        event.remove("task");
                    }
                    // A run used the configuration of the project of its journal.
                    if kind == "execution_created" {
                        event.insert("project".into(), project.as_str().into());
                    }
                }
                check::<TaskEvent>(&path, &line)?;
                planned.lines.push(line);
            }
            plan.todo_order
                .extend(order.into_iter().filter(|t| !deleted.contains(t)));
        }
        plan.tasks.retain(|id, _| !deleted.contains(id));
        Ok(plan)
    }

    /// The folders to create, by name. A task whose folder is already there is left out;
    /// a folder wanted by two different tasks is an error rather than a mix of both.
    fn folders(&self, layout: &DataLayout) -> Result<BTreeMap<String, &PlannedTask>, StoreError> {
        let mut folders = BTreeMap::new();
        for task in self.tasks.values() {
            let folder = layout.new_task(&task.id, &task.title);
            let taken = || {
                let message = format!("folder of another task, wanted for task {}", task.id);
                on(folder.dir())(io::Error::new(io::ErrorKind::AlreadyExists, message))
            };
            if exists(folder.dir())? {
                let first = read_from::<TaskEvent>(folder.events(), 1)?
                    .into_iter()
                    .next();
                match first.map(|e| e.event) {
                    Some(TaskEvent::TaskCreated { task: id, .. }) if id == task.id => continue,
                    _ => return Err(taken()),
                }
            }
            if folders.insert(folder.name().to_owned(), task).is_some() {
                return Err(taken());
            }
        }
        Ok(folders)
    }

    /// Writes the folder of `task` and returns the number of runs copied into it.
    fn build(
        &self,
        layout: &DataLayout,
        task: &PlannedTask,
        folder: &TaskLayout,
    ) -> Result<usize, StoreError> {
        fs::create_dir_all(folder.dir()).map_err(on(folder.dir()))?;
        write_journal::<TaskEvent>(&folder.events(), &task.lines)?;
        let project = layout.project_dir(&task.project);
        let images = project
            .join("tasks")
            .join(task.id.as_str())
            .join("attachments");
        copy_dir(&images, &folder.files())?;

        let mut runs = 0;
        for (run, owner) in &self.runs {
            // An id that is not a plain name would reach outside of `executions/`.
            if owner != &task.id || Path::new(run).file_name() != Some(run.as_ref()) {
                continue;
            }
            let from = project.join("executions").join(run);
            if copy_dir(&from, &folder.run_dir(&ExecutionId::from(run.as_str())))? {
                runs += 1;
            }
        }
        Ok(runs)
    }

    /// Execution folders that no journal mentions stay where they are.
    fn warn_unowned_runs(
        &self,
        layout: &DataLayout,
        projects: &[ProjectId],
    ) -> Result<(), StoreError> {
        for project in projects {
            for entry in entries(&layout.project_dir(project).join("executions"))? {
                let name = entry.file_name();
                if !name.to_str().is_some_and(|n| self.runs.contains_key(n)) {
                    tracing::warn!(
                        path = %entry.path().display(),
                        "execution of no task, left in place"
                    );
                }
            }
        }
        Ok(())
    }
}

/// The new journal of a project, before it takes the place of the old one.
fn new_journal(layout: &DataLayout, project: &ProjectId) -> PathBuf {
    layout.project_dir(project).join("events.jsonl.new")
}

/// Puts `events.jsonl.new` in place and keeps the old journal under a free name.
/// The `.new` file moves last: while it is there, this is done again.
fn switch_journal(layout: &DataLayout, project: &ProjectId) -> Result<(), StoreError> {
    let journal = layout.project_events(project);
    if exists(&journal)? {
        let dir = layout.project_dir(project);
        let mut backup = dir.join("events.v1.jsonl");
        let mut n = 1;
        // `rename` replaces an existing file: an earlier backup must keep its name.
        while exists(&backup)? {
            n += 1;
            backup = dir.join(format!("events.v1.{n}.jsonl"));
        }
        fs::rename(&journal, &backup).map_err(on(&journal))?;
    }
    let snapshots = layout.project_snapshots(project);
    if exists(&snapshots)? {
        fs::remove_dir_all(&snapshots).map_err(on(&snapshots))?;
    }
    fs::rename(new_journal(layout, project), &journal).map_err(on(&journal))
}

/// Adds the tasks of `order` after those the global journal already orders. Nothing is
/// appended when they are all there, so a repeated conversion does not write it twice,
/// and a project converted later does not erase the order of the others.
fn append_todo_order(layout: &DataLayout, order: &[TaskId]) -> Result<(), StoreError> {
    let path = layout.global_events();
    let current = read_from::<GlobalEvent>(&path, 1)?
        .into_iter()
        .rev()
        .find_map(|e| match e.event {
            GlobalEvent::TodoReordered { order } => Some(order),
            _ => None,
        })
        .unwrap_or_default();
    let mut seen: BTreeSet<&TaskId> = current.iter().collect();
    let added: Vec<TaskId> = order.iter().filter(|t| seen.insert(t)).cloned().collect();
    if added.is_empty() {
        return Ok(());
    }
    let order = current.iter().cloned().chain(added).collect();
    EventLog::<GlobalEvent>::open(path)?
        .0
        .append(GlobalEvent::TodoReordered { order })?;
    Ok(())
}

/// Sorted by id.
fn project_ids(layout: &DataLayout) -> Result<Vec<ProjectId>, StoreError> {
    let mut ids: Vec<ProjectId> = entries(&layout.root().join("projects"))?
        .iter()
        .filter(|e| e.path().is_dir())
        .filter_map(|e| e.file_name().to_str().map(ProjectId::from))
        .collect();
    ids.sort();
    Ok(ids)
}

/// Only the first line is read: a journal is written in a single format.
fn is_old(path: &Path) -> Result<bool, StoreError> {
    #[derive(Deserialize)]
    struct Head {
        v: u32,
    }
    let file = match File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(on(path)(e)),
    };
    let mut line = Vec::new();
    BufReader::new(file)
        .read_until(b'\n', &mut line)
        .map_err(on(path))?;
    if line.last() != Some(&b'\n') {
        return Ok(false);
    }
    let head: Head = serde_json::from_slice(&line).map_err(corrupted(path, 1))?;
    Ok(head.v == OLD_VERSION)
}

/// The complete lines of an old journal; `seq` is replaced by the line number, for
/// messages. A cut last line is ignored, as [`EventLog::open`] does.
fn read_old(path: &Path) -> Result<Vec<Line>, StoreError> {
    let bytes = fs::read(path).map_err(on(path))?;
    let mut lines = Vec::new();
    for (number, raw) in (1..).zip(bytes.split_inclusive(|b| *b == b'\n')) {
        if raw.last() != Some(&b'\n') || raw.trim_ascii().is_empty() {
            continue;
        }
        let mut line: Line = serde_json::from_slice(raw).map_err(corrupted(path, number))?;
        if line.v != OLD_VERSION {
            return Err(StoreError::Upgrade {
                path: path.to_path_buf(),
                line: number as usize,
                source: UpgradeError::Unsupported {
                    found: line.v,
                    current: OLD_VERSION,
                },
            });
        }
        line.seq = number;
        lines.push(line);
    }
    Ok(lines)
}

/// Refuses a line that the new journal could not be read with.
fn check<E: EventPayload>(path: &Path, line: &Line) -> Result<(), StoreError> {
    match E::deserialize(&line.event) {
        Ok(_) => Ok(()),
        Err(e) => Err(corrupted(path, line.seq)(serde_json::Error::custom(e))),
    }
}

/// Writes a whole journal of type `E` at once, `seq` starting at 1, and syncs it.
fn write_journal<E: EventPayload>(path: &Path, lines: &[Line]) -> Result<(), StoreError> {
    let mut bytes = Vec::new();
    for (seq, line) in (1..).zip(lines) {
        let envelope = Line {
            v: E::SCHEMA_VERSION,
            seq,
            ts: line.ts,
            event: line.event.clone(),
        };
        serde_json::to_writer(&mut bytes, &envelope)?;
        bytes.push(b'\n');
    }
    let mut file = File::create(path).map_err(on(path))?;
    file.write_all(&bytes).map_err(on(path))?;
    file.sync_all().map_err(on(path))
}

/// Copies the folder `from`, if it is one, without its `snapshots/` (disposable) and
/// without following links, which may lead anywhere. Returns whether it was copied.
fn copy_dir(from: &Path, to: &Path) -> Result<bool, StoreError> {
    match fs::symlink_metadata(from) {
        Ok(meta) if meta.is_dir() => {}
        Ok(_) => {
            tracing::warn!(path = %from.display(), "not a folder (link?), not copied");
            return Ok(false);
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(on(from)(e)),
    }
    fs::create_dir_all(to).map_err(on(to))?;
    for entry in entries(from)? {
        let (source, target) = (entry.path(), to.join(entry.file_name()));
        let kind = entry.file_type().map_err(on(&source))?;
        if kind.is_symlink() {
            tracing::warn!(path = %source.display(), "link, not copied");
        } else if kind.is_dir() {
            if entry.file_name() != "snapshots" {
                copy_dir(&source, &target)?;
            }
        } else {
            fs::copy(&source, &target).map_err(on(&source))?;
            sync_copy(&target)?;
        }
    }
    Ok(true)
}

fn sync_copy(path: &Path) -> Result<(), StoreError> {
    match OpenOptions::new().write(true).open(path) {
        Ok(file) => file.sync_all().map_err(on(path)),
        // A read-only original gives a read-only copy, which cannot be synced.
        Err(e) if e.kind() == io::ErrorKind::PermissionDenied => Ok(()),
        Err(e) => Err(on(path)(e)),
    }
}

/// The content of a folder; a missing one is empty.
fn entries(dir: &Path) -> Result<Vec<fs::DirEntry>, StoreError> {
    match fs::read_dir(dir) {
        Ok(entries) => entries.collect::<io::Result<_>>().map_err(on(dir)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(on(dir)(e)),
    }
}

fn exists(path: &Path) -> Result<bool, StoreError> {
    path.try_exists().map_err(on(path))
}

fn text<'a>(event: &'a Value, field: &str) -> Option<&'a str> {
    event.get(field)?.as_str()
}

fn on(path: &Path) -> impl FnOnce(io::Error) -> StoreError {
    let path = path.to_path_buf();
    move |source| StoreError::Io { path, source }
}

fn corrupted(path: &Path, line: u64) -> impl FnOnce(serde_json::Error) -> StoreError {
    let path = path.to_path_buf();
    move |source| StoreError::Corrupted {
        path,
        line: line as usize,
        source,
    }
}
