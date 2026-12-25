//! The diff of one request of the guide: between two snapshots, in one repository.

use honeypot_core::ExecutionId;
use honeypot_core::projection::ExecutionState;
use honeypot_engine::marks::Place;
use honeypot_git::Repo;
use honeypot_workspace::point_marks::{is_of_run, tree_now};

use super::{Compared, issued};
use crate::core::{Core, ExecRef};
use crate::error::{ApiError, ApiResult};

/// `?from=&to=&repo=&path=…`, as the guide gives them.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Between {
    from: String,
    /// `None`: the files as they are now.
    to: Option<String>,
    /// `None`: the only repository of the run.
    repo: Option<String>,
    /// Empty: every file.
    paths: Vec<String>,
}

fn invalid(text: impl Into<String>) -> ApiError {
    ApiError::invalid("invalid_query", text)
}

impl Between {
    /// `None` when nothing is asked: the diff of the whole run.
    pub fn read(query: Vec<(String, String)>) -> ApiResult<Option<Self>> {
        let mut from = None;
        let mut asked = Self::default();
        for (name, value) in query {
            match name.as_str() {
                "from" => from = Some(value),
                "to" => asked.to = Some(value),
                "repo" => asked.repo = Some(value),
                "path" => asked.paths.push(value),
                _ => {}
            }
        }
        match from {
            Some(from) => Ok(Some(Self { from, ..asked })),
            None if asked == Self::default() => Ok(None),
            None => Err(invalid("`from` is missing")),
        }
    }
}

/// The repository asked, in the run or in another one of its task.
fn place(
    core: &Core,
    runs: &[ExecutionId],
    run: Compared,
    repo: Option<&str>,
) -> ApiResult<(Place, bool)> {
    let several = run.places.len() > 1;
    let Some(repo) = repo else {
        let only = run.places.into_iter().next().filter(|_| !several);
        let only = only.ok_or_else(|| invalid("say which `repo`"))?;
        return Ok((only, several));
    };
    let of = |run: Compared| run.places.into_iter().find(|p| p.repo == repo);
    let elsewhere = || {
        let known = |id| {
            Some(Compared::new(
                id,
                &core.exec_ref(id)?,
                &core.exec_state(id)?,
            ))
        };
        runs.iter().filter_map(known).find_map(of)
    };
    let found = of(run).or_else(elsewhere);
    let found = found.ok_or_else(|| invalid(format!("no repository `{repo}` in this run")))?;
    Ok((found, several))
}

pub fn text(
    core: &Core,
    exec: &ExecRef,
    id: &ExecutionId,
    state: &ExecutionState,
    asked: &Between,
) -> ApiResult<String> {
    let board = core.board();
    let record = board.tasks.get(&exec.task);
    // An agent of a run below did the work of some points.
    let runs = record.map_or_else(
        || vec![id.clone()],
        |r| r.executions.iter().map(|e| e.execution.clone()).collect(),
    );
    for rev in [Some(&asked.from), asked.to.as_ref()].into_iter().flatten() {
        if !runs.iter().any(|run| is_of_run(run.as_str(), rev)) {
            return Err(invalid(format!("`{rev}` is not a snapshot of this task")));
        }
        // The id of an object says nothing of where it comes from: only those the guide gave are
        // compared.
        let bare = rev.bytes().all(|b| b.is_ascii_hexdigit());
        if bare && !record.is_some_and(|record| issued::knows(core, &exec.task, record, rev)) {
            return Err(gone());
        }
    }
    let run = Compared::new(id, exec, state);
    let (place, several) = place(core, &runs, run, asked.repo.as_deref())?;
    let git = Repo::open(&place.workdir).map_err(|_| gone())?;
    let to = match &asked.to {
        Some(to) => to.clone(),
        None => tree_now(&place.workdir).map_err(ApiError::internal)?,
    };
    for rev in [&asked.from, &to] {
        if !git.holds_tree(rev).map_err(ApiError::internal)? {
            return Err(gone());
        }
    }
    let diff = git
        .diff_between(&asked.from, &to, &asked.paths)
        .map_err(ApiError::internal)?;
    Ok(match several {
        true => format!("# repository: {}\n{diff}", place.repo),
        false => diff,
    })
}

fn gone() -> ApiError {
    ApiError::conflict("code_gone", "the code of that time is gone")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(query: &[(&str, &str)]) -> ApiResult<Option<Between>> {
        let query = query.iter();
        let query = query.map(|(name, value)| ((*name).to_owned(), (*value).to_owned()));
        Between::read(query.collect())
    }

    #[test]
    fn a_diff_between_snapshots_needs_its_start() {
        assert_eq!(read(&[]).unwrap(), None);
        assert_eq!(read(&[("lang", "fr")]).unwrap(), None);
        assert_eq!(read(&[("path", "a")]).unwrap_err().code, "invalid_query");
        let asked = read(&[("path", "a"), ("from", "x"), ("path", "b")]);
        let asked = asked.unwrap().unwrap();
        assert_eq!((asked.from.as_str(), asked.to), ("x", None));
        assert_eq!(asked.paths, ["a", "b"]);
    }
}
