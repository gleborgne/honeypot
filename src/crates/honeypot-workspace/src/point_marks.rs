//! The code of the points of a run (spec §8 "Reviewing the result"): hidden refs when an agent
//! starts one and when it finishes, and what changed between them.
//!
//! As in [`crate::marks`], the files, the index and the branches are left as they are.

use std::path::Path;

use honeypot_core::review_guide::RequestCode;
use honeypot_core::{PointEdge, RepoMark};
use honeypot_git::Repo;

use crate::error::WorkspaceError;
use crate::marks::{MAX_FILES, OWN_PREFIX, Place, edited, left};

/// Rounds of a point whose code is kept.
const ROUNDS: u32 = 3;

fn prefix(point: u64) -> String {
    format!("{OWN_PREFIX}point-{point}-")
}

/// Name of the snapshot of a point.
pub fn point_checkpoint(point: u64, round: u32, edge: PointEdge) -> String {
    let edge = match edge {
        PointEdge::Start => "start",
        PointEdge::End => "end",
    };
    format!("{}{round}-{edge}", prefix(point))
}

/// Gives the snapshots `from` the name `name`: what they were called may be taken again. The ones
/// that are gone are left out.
pub fn keep(
    places: &[Place],
    execution: &str,
    from: &[RepoMark],
    name: &str,
) -> Result<Vec<RepoMark>, WorkspaceError> {
    let mut kept = Vec::new();
    for mark in from {
        let Some(place) = places.iter().find(|p| p.repo == mark.repo) else {
            continue;
        };
        let git = Repo::open(&place.workdir)?;
        if git.resolve(&mark.git_ref)?.is_some() {
            kept.push(RepoMark {
                git_ref: git.keep_revision(execution, &mark.git_ref, name)?,
                ..mark.clone()
            });
        }
    }
    Ok(kept)
}

/// Forgets the code of the rounds of `point` that are more than three rounds old at `round`.
pub fn forget_old_rounds(
    places: &[Place],
    execution: &str,
    point: u64,
    round: u32,
) -> Result<(), WorkspaceError> {
    if round <= ROUNDS {
        return Ok(());
    }
    let prefix = prefix(point);
    let old = |name: &str| {
        let round_of = name
            .strip_prefix(&prefix)
            .and_then(|rest| rest.split('-').next())
            .and_then(|round| round.parse::<u32>().ok());
        round_of.is_some_and(|known| known + ROUNDS <= round)
    };
    for place in places {
        Repo::open(&place.workdir)?.forget_checkpoints(execution, old)?;
    }
    Ok(())
}

/// What changed in one repository between two snapshots: refs, commits or trees. One that is
/// gone says so: nothing else is compared in its place.
pub fn code_between(
    workdir: &Path,
    repo: &str,
    from: Option<&str>,
    to: Option<&str>,
) -> Result<RequestCode, WorkspaceError> {
    let mut code = RequestCode {
        repo: repo.to_owned(),
        from: from.map(str::to_owned),
        to: to.map(str::to_owned),
        ..RequestCode::default()
    };
    let git = Repo::open(workdir)?;
    let (Some(from), Some(to)) = (from, to) else {
        code.gone = true;
        return Ok(code);
    };
    // Whether both are there is asked only when the comparison fails: a review compares many
    // snapshots, and each question starts a Git process.
    let files = match git.changes_between(from, to) {
        Ok(files) => files,
        Err(error) => {
            if git.holds_tree(from)? && git.holds_tree(to)? {
                return Err(error.into());
            }
            code.gone = true;
            return Ok(code);
        }
    };
    code.more_files = left(files.len(), MAX_FILES);
    code.files = files.into_iter().take(MAX_FILES).map(edited).collect();
    Ok(code)
}

/// The files of a repository as they are now, as a tree.
pub fn tree_now(workdir: &Path) -> Result<String, WorkspaceError> {
    Ok(Repo::open(workdir)?.working_tree_id()?)
}

/// The tree of each repository in a revision written by [`crate::marks::edits_since`], in the
/// order of `places`. Empty when it is not about as many repositories.
pub fn trees_of(revision: &str, places: usize) -> Vec<String> {
    let trees: Vec<String> = revision
        .split('+')
        .filter_map(|repo| Some(repo.split_once('.')?.0.to_owned()))
        .filter(|tree| is_id(tree))
        .collect();
    if trees.len() == places {
        trees
    } else {
        Vec::new()
    }
}

/// Whether `rev` may be compared for the run `execution`: one of its snapshots, or the id of a
/// tree or a commit. A branch or another run is refused.
pub fn is_of_run(execution: &str, rev: &str) -> bool {
    let snapshot = Repo::checkpoint_ref(execution, "x")
        .ok()
        .and_then(|name| name.strip_suffix('x').map(str::to_owned))
        .and_then(|start| rev.strip_prefix(&start).map(str::to_owned));
    match snapshot {
        Some(name) => {
            !name.is_empty()
                && !name.contains("..")
                && !name.contains(['^', '~', ':', '@', '/', '{'])
        }
        None => is_id(rev),
    }
}

fn is_id(rev: &str) -> bool {
    matches!(rev.len(), 40 | 64) && rev.bytes().all(|b| b.is_ascii_hexdigit())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_snapshots_of_the_run_and_ids_are_compared() {
        let ours = Repo::checkpoint_ref("e1", &point_checkpoint(4, 1, PointEdge::End)).unwrap();
        assert!(is_of_run("e1", &ours));
        assert!(!is_of_run("e2", &ours));
        assert!(is_of_run("e1", &"a".repeat(40)));
        for refused in ["main", "HEAD", "--output=x", "", "refs/heads/main"] {
            assert!(!is_of_run("e1", refused), "{refused}");
        }
        assert!(!is_of_run("e1", &format!("{ours}~1")));
        assert!(!is_of_run("e1", &format!("{ours}:secret")));
    }

    #[test]
    fn a_revision_gives_one_tree_per_repository() {
        let (a, b) = ("a".repeat(40), "b".repeat(40));
        let revision = format!("{a}.{b}+{b}.none");
        assert_eq!(trees_of(&revision, 2), [a, b]);
        assert!(trees_of(&revision, 1).is_empty());
        assert!(trees_of("opened", 1).is_empty());
    }
}
