//! The Markdown files the agents of a run wrote and never published (spec §17).
//!
//! Only files the journal of the run says an agent wrote, still there, inside a folder where the
//! run worked: a file of the human is never proposed.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use honeypot_core::orphans::{MAX_ORPHANS, WrittenMarkdown, is_markdown, orphans};
use honeypot_core::projection::ExecutionState;
use honeypot_core::{AgentRef, ExecutionId, TaskId};
use honeypot_engine::documents::{MAX_DOCUMENT_BYTES, describe, document_name};
use honeypot_engine::{DocumentCaller, NewDocument, Published};
use honeypot_git::Repo;
use jiff::Timestamp;

use crate::api::{document_texts, is_same_text, publish_as, unknown_task};
use crate::core::{Core, lock};
use crate::error::{ApiError, ApiResult};

/// Most files looked at for one run: each may ask Git.
const MAX_LOOKED_AT: usize = 5 * MAX_ORPHANS;

/// A Markdown file of a run, on the disk.
struct Candidate {
    /// As the human reads it: from the repository, whose name comes first when there are several.
    path: String,
    /// From the repository.
    inside: String,
    folder: PathBuf,
    file: PathBuf,
    by: AgentRef,
    /// Its last change by an agent.
    at: Timestamp,
}

/// The files to propose for `execution` and the runs below it, by their paths. Empty when the
/// folders of the run are gone.
pub(crate) fn find(core: &Core, task: &TaskId, execution: &ExecutionId) -> ApiResult<Vec<String>> {
    let dated = find_dated(core, task, execution)?;
    Ok(dated.into_iter().map(|(path, _)| path).collect())
}

/// Same as [`find`], with the time an agent last wrote each file.
pub(crate) fn find_dated(
    core: &Core,
    task: &TaskId,
    execution: &ExecutionId,
) -> ApiResult<Vec<(String, Timestamp)>> {
    let candidates = candidates(core, task, execution)?;
    if candidates.is_empty() {
        return Ok(Vec::new());
    }
    let ignored = {
        let runtime = core.task(task)?;
        let _guard = lock(&runtime.documents);
        honeypot_store::ignored_files(&runtime.folder).map_err(ApiError::internal)?
    };
    let candidates: Vec<Candidate> = (candidates.into_iter())
        .filter(|c| !ignored.contains(&c.path))
        .take(MAX_LOOKED_AT)
        .collect();
    if candidates.is_empty() {
        return Ok(Vec::new());
    }
    let followed = followed(&candidates);
    // A committed file can never be an orphan. Avoid loading every published
    // document when Git already accounts for all the candidates.
    let mut candidates = candidates;
    candidates.retain(|c| !followed.contains(&c.path));
    if candidates.is_empty() {
        return Ok(Vec::new());
    }
    let texts = document_texts(core, task)?;
    let published = |c: &Candidate, text: &str| {
        let name = document_name(&c.inside).ok();
        let stem = c.file.file_name().and_then(|n| n.to_str());
        let stem = stem.and_then(|n| document_name(n).ok());
        texts.iter().any(|(known, published)| {
            Some(known) == name.as_ref()
                || Some(known) == stem.as_ref()
                || is_same_text(published, text)
        })
    };
    let written: Vec<WrittenMarkdown> = candidates
        .iter()
        .filter_map(|c| {
            // Nothing to read, or not a text: nothing to publish.
            let text = read(&c.file).ok()?;
            (!text.trim().is_empty()).then(|| WrittenMarkdown {
                path: c.path.clone(),
                published: published(c, &text),
                followed: false,
            })
        })
        .collect();
    let proposed = orphans(&written, &ignored);
    let at = |path: &String| candidates.iter().find(|c| c.path == *path).map(|c| c.at);
    let dated = proposed
        .into_iter()
        .filter_map(|path| at(&path).map(|at| (path, at)));
    Ok(dated.collect())
}

/// Publishes a copy of `path` in the task, for the agent that wrote it. The file stays.
pub(crate) fn publish(
    core: &Core,
    task: &TaskId,
    execution: &ExecutionId,
    path: &str,
) -> ApiResult<Published> {
    let candidate = candidate(core, task, execution, path)?;
    let text = read(&candidate.file).map_err(ApiError::internal)?;
    let file = candidate.file.file_name().unwrap_or_default();
    let file = file.to_string_lossy().into_owned();
    let (title, summary, kind) = describe(&file, &text);
    let by = DocumentCaller {
        task: task.clone(),
        agent: candidate.by,
    };
    publish_as(core, &by, |state| {
        let base =
            document_name(&file).map_err(|e| ApiError::invalid("invalid_document", e.message))?;
        Ok(NewDocument {
            name: free_name(&base, |name| state.documents.contains_key(name)),
            kind,
            title,
            // An agent never described it: the first words of the text do.
            summary: match summary.is_empty() {
                true => file.clone(),
                false => summary,
            },
            text,
            ..NewDocument::default()
        })
    })
}

/// `path` is not proposed any more.
pub(crate) fn ignore(
    core: &Core,
    task: &TaskId,
    execution: &ExecutionId,
    path: &str,
) -> ApiResult<()> {
    let candidate = candidate(core, task, execution, path)?;
    let runtime = core.task(task)?;
    let _guard = lock(&runtime.documents);
    if runtime.read(|state| state.deleting) {
        return Err(unknown_task(task));
    }
    honeypot_store::ignore_file(&runtime.folder, &candidate.path).map_err(ApiError::internal)
}

/// The proposed file `path` names: nothing else on the disk can be reached this way.
fn candidate(
    core: &Core,
    task: &TaskId,
    execution: &ExecutionId,
    path: &str,
) -> ApiResult<Candidate> {
    let unknown = || {
        ApiError::not_found(
            "unknown_orphan",
            format!("{path:?} is not a file waiting to be published"),
        )
    };
    if !find(core, task, execution)?.iter().any(|p| p == path) {
        return Err(unknown());
    }
    let mut all = candidates(core, task, execution)?.into_iter();
    all.find(|c| c.path == path).ok_or_else(unknown)
}

fn free_name(base: &str, taken: impl Fn(&str) -> bool) -> String {
    let numbered = (2..).map(|n| format!("{base}-{n}"));
    let mut names = std::iter::once(base.to_owned()).chain(numbered);
    names.find(|name| !taken(name)).unwrap_or_default()
}

fn read(file: &Path) -> std::io::Result<String> {
    if file.metadata()?.len() > MAX_DOCUMENT_BYTES as u64 {
        return Err(std::io::ErrorKind::FileTooLarge.into());
    }
    std::fs::read_to_string(file)
}

/// Those the last commit has. When Git does not answer, they are not proposed.
fn followed(candidates: &[Candidate]) -> BTreeSet<String> {
    let mut folders: BTreeMap<&Path, Vec<&Candidate>> = BTreeMap::new();
    for candidate in candidates {
        folders
            .entry(&candidate.folder)
            .or_default()
            .push(candidate);
    }
    let mut followed = BTreeSet::new();
    for (folder, candidates) in folders {
        let paths: Vec<String> = candidates.iter().map(|c| c.inside.clone()).collect();
        let committed = Repo::open(folder).and_then(|repo| repo.committed(&paths));
        let known = |c: &&Candidate| {
            committed
                .as_ref()
                .map_or(true, |all| all.contains(&c.inside))
        };
        followed.extend(candidates.into_iter().filter(known).map(|c| c.path.clone()));
    }
    followed
}

/// Every Markdown file the run and those below it wrote, the last written first.
fn candidates(core: &Core, task: &TaskId, execution: &ExecutionId) -> ApiResult<Vec<Candidate>> {
    let board = core.board();
    let record = board.tasks.get(task).ok_or_else(|| unknown_task(task))?;
    let below = record.runs_below(execution).into_iter();
    let runs = std::iter::once(execution).chain(below.map(|r| &r.execution));
    let mut folders: Vec<(String, PathBuf)> = Vec::new();
    let mut written = Vec::new();
    for run in runs {
        let read = core.read_exec(run, |state| (folders_of(state), markdown_of(run, state)));
        let (places, files) = read.unwrap_or_default();
        folders.extend(places);
        written.extend(files);
    }
    if written.is_empty() {
        return Ok(Vec::new());
    }
    let several = folders
        .iter()
        .map(|(repo, _)| repo)
        .collect::<BTreeSet<_>>()
        .len()
        > 1;
    let roots: Vec<(String, PathBuf, PathBuf)> = (folders.into_iter())
        .filter_map(|(repo, folder)| {
            let real = folder.canonicalize().ok()?;
            Some((repo, folder, real))
        })
        .collect();
    written.sort_by(|(_, _, a), (_, _, b)| b.cmp(a));
    let mut found: BTreeMap<String, Candidate> = BTreeMap::new();
    let mut order = Vec::new();
    for (path, by, at) in written {
        let Some((repo, folder, file, inside)) = locate(&roots, &path) else {
            continue;
        };
        let path = match several {
            true => format!("{repo}/{inside}"),
            false => inside.clone(),
        };
        // The same file in two worktrees is one file, the last one written.
        found.entry(path).or_insert_with_key(|path| {
            order.push(path.clone());
            Candidate {
                path: path.clone(),
                inside,
                folder,
                file,
                by,
                at,
            }
        });
    }
    Ok(order.iter().filter_map(|path| found.remove(path)).collect())
}

fn folders_of(state: &ExecutionState) -> Vec<(String, PathBuf)> {
    let workspace = state.workspace.iter().flat_map(|w| &w.repos);
    let workspace = workspace.map(|r| (r.name.clone(), r.workdir.clone()));
    let worktrees = state.worktrees.iter().flat_map(|w| &w.repos);
    workspace
        .chain(worktrees.map(|r| (r.name.clone(), r.workdir.clone())))
        .collect()
}

fn markdown_of(run: &ExecutionId, state: &ExecutionState) -> Vec<(String, AgentRef, Timestamp)> {
    let written = state.work.written.values();
    written
        .filter(|w| is_markdown(&w.path))
        .map(|w| {
            let by = AgentRef {
                execution: run.clone(),
                agent: w.by.clone(),
            };
            (w.path.clone(), by, w.at)
        })
        .collect()
}

/// Where a path of the journal is on the disk, and in which folder of the run. Links are
/// followed: a file outside those folders is not of the run.
fn locate(
    roots: &[(String, PathBuf, PathBuf)],
    path: &str,
) -> Option<(String, PathBuf, PathBuf, String)> {
    let files = roots.iter().map(|(_, folder, _)| folder.join(path));
    let real = files
        .filter_map(|file| file.canonicalize().ok())
        .find(|file| file.is_file())?;
    // A worktree may sit inside another folder of the run.
    let inside = |root: &&(String, PathBuf, PathBuf)| real.starts_with(&root.2);
    let root = (roots.iter().filter(inside)).max_by_key(|root| root.2.components().count())?;
    let relative = real.strip_prefix(&root.2).ok()?;
    let parts: Option<Vec<&str>> = relative.iter().map(|part| part.to_str()).collect();
    Some((
        root.0.clone(),
        root.1.clone(),
        real.clone(),
        parts?.join("/"),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_taken_name_gets_a_number() {
        let taken = ["audit", "audit-2"];
        assert_eq!(free_name("audit", |n| taken.contains(&n)), "audit-3");
        assert_eq!(free_name("plan", |n| taken.contains(&n)), "plan");
    }

    #[test]
    fn a_path_is_found_in_the_nearest_folder_and_never_outside() {
        let dir = tempfile::tempdir().unwrap();
        let (main, tree) = (dir.path().join("app"), dir.path().join("app/tree"));
        std::fs::create_dir_all(tree.join("docs")).unwrap();
        std::fs::write(tree.join("docs/a.md"), "A").unwrap();
        std::fs::write(dir.path().join("out.md"), "Out").unwrap();
        let root = |name: &str, folder: &Path| {
            let real = folder.canonicalize().unwrap();
            (name.to_owned(), folder.to_owned(), real)
        };
        let roots = [root("app", &main), root("app", &tree)];
        let (_, folder, _, inside) = locate(&roots, "docs/a.md").unwrap();
        assert_eq!(
            (folder.as_path(), inside.as_str()),
            (tree.as_path(), "docs/a.md")
        );
        let absolute = tree.join("docs/a.md");
        assert!(locate(&roots, absolute.to_str().unwrap()).is_some());
        assert!(locate(&roots, "../out.md").is_none());
        assert!(locate(&roots, "missing.md").is_none());
    }
}
