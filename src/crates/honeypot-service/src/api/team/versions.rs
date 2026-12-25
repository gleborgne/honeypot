//! Two versions of a file, side by side: those Git cannot unite, which the human chooses
//! between, and those of two agents at work, which are only read.

use std::path::{Path as FsPath, PathBuf};
use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, State};
use honeypot_core::answered::DeviceRef;
use honeypot_core::projection::{ExecutionState, VersionsRecord};
use honeypot_core::team_view::{
    LineRange, MarkedFile, VersionAction, VersionSide, VersionsView, is_open,
};
use honeypot_core::{
    ExecutionId, FileVersion, RequestId, TaskId, VersionChoice, Versions, WorktreeRepo,
};
use honeypot_git::Repo;
use honeypot_i18n::translate;
use serde::Deserialize;

use super::{live_state, no_team, run_of};
use crate::AppState;
use crate::api::{ApiJson, ApiQuery, answered, executions, task_id, unknown_task};
use crate::core::{Core, ExecRef};
use crate::error::{ApiError, ApiResult};

/// Longest text of one side that is sent, in bytes.
const MAX_TEXT: usize = 400_000;

#[derive(Deserialize)]
pub struct Which {
    #[serde(default)]
    execution: Option<ExecutionId>,
    /// Two versions to settle.
    #[serde(default)]
    request: Option<RequestId>,
    /// Or a file several agents write.
    #[serde(default)]
    repo: Option<String>,
    #[serde(default)]
    path: Option<String>,
    /// Two of them; absent: the first two.
    #[serde(default)]
    left: Option<String>,
    #[serde(default)]
    right: Option<String>,
}

fn unknown_versions() -> ApiError {
    ApiError::not_found("unknown_versions", "no two versions of this file")
}

/// `GET /tasks/{t}/team/versions?request=` or `?repo=&path=`.
pub async fn read(
    State(state): State<AppState>,
    Path(task): Path<String>,
    ApiQuery(which): ApiQuery<Which>,
) -> ApiResult<Json<VersionsView>> {
    let (core, task) = (Arc::clone(&state.core), task_id(task));
    // Git reads the files.
    let view = tokio::task::spawn_blocking(move || match &which.request {
        Some(request) => {
            let found = find(&core, &task, request)?;
            Ok(found.view())
        }
        None => {
            let run = run_of(&core, &task, which.execution.clone())?.ok_or_else(no_team)?;
            let (exec, state) = executions::lookup(&core, &run)?;
            copies(&run, &exec, &state, &which)
        }
    });
    Ok(Json(view.await.map_err(ApiError::internal)??))
}

/// Two versions Git could not unite, and the run they belong to.
struct Found {
    run: ExecutionId,
    exec: ExecRef,
    state: ExecutionState,
    record: VersionsRecord,
}

fn find(core: &Core, task: &TaskId, request: &RequestId) -> ApiResult<Found> {
    let board = core.board();
    let task = board.tasks.get(task).ok_or_else(|| unknown_task(task))?;
    for run in task.executions.iter().rev() {
        let record = core.read_exec(&run.execution, |state| {
            let mut all = state.team.versions.iter();
            all.find(|v| v.versions.request == *request).cloned()
        });
        if let Some(record) = record.flatten() {
            let (exec, state) = executions::lookup(core, &run.execution)?;
            return Ok(Found {
                run: run.execution.clone(),
                exec,
                state,
                record,
            });
        }
    }
    Err(unknown_versions())
}

impl Found {
    fn versions(&self) -> &Versions {
        &self.record.versions
    }

    fn view(&self) -> VersionsView {
        let v = self.versions();
        let git = repo_of(&self.state, &v.repo);
        let texts = git.as_ref().and_then(|g| texts_of(g, v).ok());
        let [base, left, right] = texts.unwrap_or_default();
        let base = base.unwrap_or_default();
        let side = |version: &FileVersion, bytes: Option<Vec<u8>>| {
            let mut side = side(&self.state, version.agent.as_deref(), bytes);
            mark_added(&mut side, git.as_ref(), &base);
            side
        };
        let (left, right) = (side(&v.left, left), side(&v.right, right));
        let open = is_open(&self.state, &self.record);
        let texts = left.text.is_some() && right.text.is_some();
        VersionsView {
            execution: self.run.clone(),
            repo: v.repo.clone(),
            path: v.path.clone(),
            request: Some(v.request.clone()),
            left,
            right,
            can_choose: open,
            can_say: open && !v.alone,
            can_unite: open && v.alone && texts,
            choice: self.record.choice.clone(),
        }
    }

    /// Where the human unites this pair of versions: the same after a restart of the service,
    /// another one when a version changed.
    fn marked_file(&self) -> PathBuf {
        let v = self.versions();
        let short = |rev: &str| rev.chars().take(12).collect::<String>();
        let pair = format!("{}-{}", short(&v.left.rev), short(&v.right.rev));
        let folder = self.exec.folder.run_dir(&self.run);
        folder.join("united").join(pair).join(&v.repo).join(&v.path)
    }

    /// Writes the file with both versions marked. What the human already did in it stays.
    fn mark(&self) -> ApiResult<MarkedFile> {
        let file = self.marked_file();
        if file.exists() {
            return Ok(MarkedFile { file });
        }
        let v = self.versions();
        let git = repo_of(&self.state, &v.repo).ok_or_else(unknown_versions)?;
        let [base, left, right] = texts_of(&git, v).map_err(ApiError::internal)?;
        let (Some(left), Some(right)) = (left, right) else {
            return Err(cannot_unite());
        };
        let names = [&v.left.agent, &v.right.agent].map(|agent| {
            let called = agent.as_deref().map(|a| called(&self.state, a));
            called.unwrap_or_else(|| translate("team.version_of_run", &[]))
        });
        let folder = file.parent().ok_or_else(unknown_versions)?;
        std::fs::create_dir_all(folder).map_err(ApiError::internal)?;
        let marked = git
            .both_versions(
                folder,
                &base.unwrap_or_default(),
                (&left, &right),
                (&names[0], &names[1]),
            )
            .map_err(|_| cannot_unite())?;
        std::fs::write(&file, marked).map_err(ApiError::internal)?;
        Ok(MarkedFile { file })
    }

    /// What the human united, stored in the repository.
    fn united(&self) -> ApiResult<VersionChoice> {
        let v = self.versions();
        let Ok(bytes) = std::fs::read(self.marked_file()) else {
            return Err(ApiError::conflict(
                "nothing_to_unite",
                "the file to unite was not opened yet",
            ));
        };
        if honeypot_git::has_marks(&String::from_utf8_lossy(&bytes)) {
            return Err(ApiError::invalid(
                "versions_not_united",
                "both versions are still in the file, one after the other",
            ));
        }
        let git = repo_of(&self.state, &v.repo).ok_or_else(unknown_versions)?;
        let blob = git.store_blob(&v.path, bytes).map_err(ApiError::internal)?;
        Ok(VersionChoice::United { blob })
    }
}

/// The texts Git compared: where both come from, the left one, the right one. One side may have
/// the file under the name it had before the other moved it.
fn texts_of(git: &Repo, v: &Versions) -> honeypot_git::Result<[Option<Vec<u8>>; 3]> {
    let (left, right) = (&v.left.rev, &v.right.rev);
    if let Some(stages) = git.merge_stops(left, right)?.remove(&v.path) {
        let read = |id: Option<String>| id.map(|id| git.read_blob(&id)).transpose();
        return Ok([read(stages.base)?, read(stages.ours)?, read(stages.theirs)?]);
    }
    let read = |rev: &String| git.file_in(rev, &v.path);
    let base = v.base.as_ref().map(read).transpose()?.flatten();
    Ok([base, read(left)?, read(right)?])
}

fn cannot_unite() -> ApiError {
    ApiError::conflict(
        "cannot_unite",
        "one of the versions is not a text: keep one of the two",
    )
}

#[derive(Deserialize)]
pub struct ChooseBody {
    request: RequestId,
    #[serde(flatten)]
    action: VersionAction,
    #[serde(default)]
    device: Option<DeviceRef>,
}

/// `POST /tasks/{t}/team/versions`. `null`, or the file to unite.
pub async fn choose(
    State(state): State<AppState>,
    Path(task): Path<String>,
    ApiJson(body): ApiJson<ChooseBody>,
) -> ApiResult<Json<Option<MarkedFile>>> {
    let (core, task) = (Arc::clone(&state.core), task_id(task));
    let request = body.request.clone();
    let done = tokio::task::spawn_blocking(move || settle(&core, &task, body));
    match done.await.map_err(ApiError::internal)? {
        Ok(file) => Ok(Json(file)),
        Err(e) => Err(answered::or_answered(&state.core, &request, e).await),
    }
}

fn settle(core: &Core, task: &TaskId, body: ChooseBody) -> ApiResult<Option<MarkedFile>> {
    let found = find(core, task, &body.request)?;
    live_state(core, &found.run)?;
    let settled = || {
        ApiError::not_found(
            "unknown_request",
            format!("{} does not wait any more", body.request),
        )
    };
    if found.record.choice.is_some() || !found.state.pending.contains_key(&body.request) {
        return Err(settled());
    }
    let alone = found.versions().alone;
    let choice = match body.action {
        VersionAction::Left => VersionChoice::Left,
        VersionAction::Right => VersionChoice::Right,
        VersionAction::Say { .. } if alone => {
            return Err(ApiError::conflict(
                "nobody_to_tell",
                "no agent works any more: keep one of the two versions, or unite them",
            ));
        }
        VersionAction::Say { text } => {
            let text = text.trim().to_owned();
            if text.is_empty() {
                return Err(ApiError::invalid("empty_message", "say what to keep"));
            }
            VersionChoice::Say { text }
        }
        VersionAction::Unite | VersionAction::United if !alone => {
            return Err(ApiError::conflict(
                "supervisor_unites",
                "the supervisor unites the versions: say what it must keep",
            ));
        }
        VersionAction::Unite => return found.mark().map(Some),
        VersionAction::United => found.united()?,
    };
    core.engine
        .choose_version(&found.run, &body.request, choice, body.device)?;
    Ok(None)
}

/// The file as each of two agents has it now.
fn copies(
    run: &ExecutionId,
    exec: &ExecRef,
    state: &ExecutionState,
    which: &Which,
) -> ApiResult<VersionsView> {
    let path = which.path.as_deref().ok_or_else(unknown_versions)?;
    // Only a file HoneyPot saw them share: a path from outside is never read.
    let shared = state.team.shared.iter().find(|s| {
        let repo = which.repo.as_ref();
        s.path.eq_ignore_ascii_case(path) && repo.is_none_or(|r| *r == s.repo)
    });
    let shared = shared.ok_or_else(unknown_versions)?;
    let known = |asked: &Option<String>| {
        let asked = asked.as_ref()?;
        shared.agents.iter().find(|a| *a == asked)
    };
    let mut others = shared.agents.iter();
    let left = known(&which.left).or_else(|| others.next());
    let right = known(&which.right)
        .or_else(|| shared.agents.iter().find(|a| Some(*a) != left))
        .filter(|a| Some(*a) != left);
    let (Some(left), Some(right)) = (left, right) else {
        return Err(unknown_versions());
    };
    tracing::debug!(execution = %run, task = %exec.task, "reading two copies of a file");
    let of = |agent: &str| {
        let bytes = copy_of(state, agent, &shared.repo, &shared.path);
        let mut side = side(state, Some(agent), bytes);
        let git = repo_of(state, &shared.repo);
        // Without a copy of its own, what the run wrote before it is not told apart.
        let from = own_copy(state, agent, &shared.repo).zip(git.as_ref());
        if let Some((own, git)) = from {
            let base = git.file_in(&own.base, &shared.path).ok().flatten();
            mark_added(&mut side, Some(git), &base.unwrap_or_default());
        }
        side
    };
    Ok(VersionsView {
        execution: run.clone(),
        repo: shared.repo.clone(),
        path: shared.path.clone(),
        request: None,
        left: of(left),
        right: of(right),
        can_choose: false,
        can_say: false,
        can_unite: false,
        choice: None,
    })
}

/// The copy of a repository an agent works in, when it has one of its own.
fn own_copy<'a>(state: &'a ExecutionState, agent: &str, repo: &str) -> Option<&'a WorktreeRepo> {
    let name = state.agents.get(agent)?.worktree.as_deref()?;
    let tree = state.worktrees.iter().find(|w| w.name == name)?;
    let mut repos = tree.repos.iter();
    repos.find(|r| r.name == repo || repo.is_empty())
}

/// Says which lines of a side are its own.
fn mark_added(side: &mut VersionSide, git: Option<&Repo>, base: &[u8]) {
    let (Some(text), Some(git)) = (&side.text, git) else {
        return;
    };
    match git.lines_added(base, text.as_bytes()) {
        Ok(lines) => {
            let lines = lines.into_iter();
            side.added = lines.map(|(from, to)| LineRange { from, to }).collect();
        }
        Err(e) => tracing::warn!(error = %e, "cannot compare a version with where it comes from"),
    }
}

/// The file in the folder an agent works in, else on the branch it left.
fn copy_of(state: &ExecutionState, agent: &str, repo: &str, path: &str) -> Option<Vec<u8>> {
    let Some(own) = own_copy(state, agent, repo) else {
        return read_file(&workdir(state, repo)?, path);
    };
    if own.workdir.is_dir() {
        return read_file(&own.workdir, path);
    }
    let git = repo_of(state, repo)?;
    let branch = format!("refs/heads/{}", own.branch);
    git.file_in(&branch, path).ok().flatten()
}

/// A file of a copy. A link is not followed: it may lead anywhere.
fn read_file(folder: &FsPath, path: &str) -> Option<Vec<u8>> {
    let file = folder.join(path).canonicalize().ok()?;
    let inside = file.starts_with(folder.canonicalize().ok()?);
    (inside && file.is_file()).then(|| std::fs::read(file).ok())?
}

/// The folder a run works in for a repository.
fn workdir(state: &ExecutionState, repo: &str) -> Option<PathBuf> {
    let repos = &state.workspace.as_ref()?.repos;
    let found = repos.iter().find(|r| r.name == repo || repo.is_empty());
    found.map(|r| r.workdir.clone())
}

/// The repository, by the folder of the run, else by the one of the project once it is gone.
fn repo_of(state: &ExecutionState, repo: &str) -> Option<Repo> {
    let folder = workdir(state, repo).filter(|dir| dir.is_dir());
    let folder = folder.or_else(|| {
        let repos = state.resolved_config["project"]["repos"].as_array()?;
        let found = repos.iter().find(|r| r["name"] == *repo)?;
        found["path"].as_str().map(PathBuf::from)
    })?;
    Repo::open(&folder).ok()
}

fn side(state: &ExecutionState, agent: Option<&str>, bytes: Option<Vec<u8>>) -> VersionSide {
    let track = agent.and_then(|a| state.agents.get(a));
    let said = agent.and_then(|a| state.team.hand_backs.get(a));
    let mut side = VersionSide {
        agent: agent.map(str::to_owned),
        label: track.and_then(|t| t.label.clone()),
        said: said.and_then(|h| h.hand_back.done.first().cloned()),
        ..VersionSide::default()
    };
    match bytes.map(String::from_utf8) {
        Some(Ok(text)) if !text.contains('\0') => {
            side.cut = text.len() > MAX_TEXT;
            let mut end = text.len().min(MAX_TEXT);
            while !text.is_char_boundary(end) {
                end -= 1;
            }
            side.text = Some(text[..end].to_owned());
        }
        Some(_) => side.binary = true,
        None => {}
    }
    side
}

fn called(state: &ExecutionState, agent: &str) -> String {
    let label = state.agents.get(agent).and_then(|a| a.label.clone());
    label.unwrap_or_else(|| agent.to_owned())
}

#[cfg(test)]
mod tests {
    use std::process::Command;

    use super::*;

    #[test]
    fn a_file_one_agent_moved_is_shown_with_both_texts() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let git = |args: &[&str]| {
            let mut git = Command::new("git");
            git.arg("-C").arg(dir);
            for setting in [
                "user.name=T",
                "user.email=t@example.com",
                "commit.gpgsign=false",
                "core.autocrlf=false",
            ] {
                git.args(["-c", setting]);
            }
            let out = git.args(args).output().unwrap();
            assert!(out.status.success(), "git {args:?}");
            String::from_utf8(out.stdout).unwrap().trim().to_owned()
        };
        let text = |line: &str| format!("1\n2\n3\n4\n5\n6\n{line}\n");
        let commit = |file: &str, line: &str| {
            std::fs::write(dir.join(file), text(line)).unwrap();
            git(&["add", "-A"]);
            git(&["commit", "-q", "-m", "x"]);
            git(&["rev-parse", "HEAD"])
        };
        git(&["init", "-q", "-b", "main"]);
        let base = commit("old.txt", "first");
        git(&["checkout", "-q", "-b", "other"]);
        let right = commit("old.txt", "right");
        git(&["checkout", "-q", "main"]);
        git(&["mv", "old.txt", "new.txt"]);
        let left = commit("new.txt", "left");

        let versions: Versions = serde_json::from_value(serde_json::json!({
            "request": "r1", "repo": "app", "path": "new.txt", "worktree": "screen",
            "left": { "rev": left }, "right": { "rev": right }, "base": base,
        }))
        .unwrap();
        let texts = texts_of(&Repo::open(dir).unwrap(), &versions).unwrap();
        let texts = texts.map(|t| String::from_utf8(t.unwrap()).unwrap());
        assert_eq!(texts, ["first", "left", "right"].map(text));
    }
}
