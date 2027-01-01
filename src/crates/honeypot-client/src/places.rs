//! The places where a task works: what git says about each one, the actions on it, its files.
//!
//! A place is one repository directory: the folder of a linked project's repository, or a
//! repository inside a worktree of the task. [`PlacesClient`] is a supertrait of
//! [`super::ServiceClient`]; the HTTP and cached implementations live here, the demo one in
//! `mock/places.rs`.

pub use honeypot_api::places::FoundFile;
use std::time::Duration;

use honeypot_core::{AgentRef, ProjectId, TaskId};
use jiff::Timestamp;
use reqwest::Method;
use serde::{Deserialize, Serialize};
use serde_json::{Value as Json, json};

use super::cache::{CachedClient, Key, Value};
use super::http::{HttpClient, segment};
use super::{ClientError, ClientResult, DiffData, api};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlaceKind {
    /// The folder of a linked project.
    Project,
    /// A worktree of the task.
    Worktree,
}

/// One directory where the task works.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskPlace {
    /// Opaque and stable: one URL segment.
    pub id: String,
    pub kind: PlaceKind,
    /// Name of the project or of the worktree, with the repository when there are several.
    pub name: String,
    #[serde(default)]
    pub project: Option<ProjectId>,
    /// Absolute directory.
    pub path: String,
    /// `None`: a folder without git.
    #[serde(default)]
    pub git: Option<PlaceGit>,
}

/// What git says about a place.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PlaceGit {
    /// `None`: detached.
    pub branch: Option<String>,
    /// The branch the work goes to (`main`, `master`...).
    pub main: Option<String>,
    /// What is not committed, new files included.
    pub files: Vec<ChangedFile>,
    /// The commits of the branch that `main` does not have, newest first, 50 at most. On `main`
    /// itself: the commits not pushed.
    pub commits: Vec<PlaceCommit>,
    /// Commits only here: no remote has them.
    pub unpushed: u32,
    /// Of the branch's own commits, those on the remote.
    pub pushed: u32,
    /// Commits `main` does not have.
    pub to_merge: u32,
    /// Commits of `main` the branch does not have.
    pub behind_main: u32,
    pub has_remote: bool,
    /// The live agents working here.
    pub agents: Vec<AgentRef>,
    /// The code as it is now: sent back with an action on what was looked at.
    pub revision: String,
    /// The site of the repository takes pull requests from this machine.
    pub can_propose: bool,
    /// The address of the one opened from HoneyPot for this branch.
    pub pull_request: Option<String>,
    /// Git failed here; the other places still answer.
    pub error: Option<String>,
}

/// How a file changed. The crate root exports it as `PlaceFileChange`: `FileChange` is there the
/// type of the transcripts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileChange {
    Added,
    Modified,
    Deleted,
    Renamed,
    Conflicted,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChangedFile {
    /// Relative to the place, with `/`.
    pub path: String,
    pub change: FileChange,
    #[serde(default)]
    pub added: u32,
    #[serde(default)]
    pub removed: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlaceCommit {
    pub id: String,
    pub short: String,
    pub title: String,
    #[serde(default)]
    pub author: String,
    pub at: Timestamp,
    #[serde(default)]
    pub pushed: bool,
}

/// A file or a folder of a place.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderEntry {
    pub name: String,
    /// Relative to the place, with `/`.
    pub path: String,
    #[serde(default)]
    pub is_dir: bool,
    /// Git ignores it.
    #[serde(default)]
    pub ignored: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FileContent {
    Text {
        text: String,
    },
    Binary,
    /// Over 2 MiB.
    TooLarge {
        size: u64,
    },
    Missing,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MergeOutcome {
    /// `main` already had everything.
    UpToDate,
    Merged {
        commit: String,
    },
    /// Nothing changed: these files need a human or an agent.
    Conflict {
        files: Vec<String>,
    },
}

/// What comes before the work leaves its branch.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct BeforeLeaving {
    /// Commits every file first, under this message.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// The `revision` the human looked at; refused when the code is another one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seen: Option<String>,
}

/// A pull request to open.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Proposal {
    pub title: String,
    pub body: String,
    #[serde(flatten)]
    pub before: BeforeLeaving,
}

/// The calls on the places of a task. Defaults answer "not found" (clients that do not know them).
pub trait PlacesClient {
    /// The linked projects first, then the worktrees.
    fn places(&self, task: &TaskId) -> ClientResult<Vec<TaskPlace>> {
        let _ = task;
        Err(ClientError::NotFound("places".into()))
    }
    /// What a folder holds (`""` is the root of the place): folders first, then by name.
    fn folder(&self, task: &TaskId, place: &str, path: &str) -> ClientResult<Vec<FolderEntry>> {
        let _ = (task, place, path);
        Err(ClientError::NotFound("places".into()))
    }
    /// The files whose path contains `query`, over all the places, 200 at most.
    fn find_files(&self, task: &TaskId, query: &str) -> ClientResult<Vec<FoundFile>> {
        let _ = (task, query);
        Err(ClientError::NotFound("places".into()))
    }
    fn file(&self, task: &TaskId, place: &str, path: &str) -> ClientResult<FileContent> {
        let _ = (task, place, path);
        Err(ClientError::NotFound("places".into()))
    }
    /// Replaces the text of a file, if it still holds `was`; else `file_changed`.
    fn save_file(
        &self,
        task: &TaskId,
        place: &str,
        path: &str,
        was: &str,
        text: &str,
    ) -> ClientResult<()> {
        let _ = (task, place, path, was, text);
        Err(ClientError::NotFound("places".into()))
    }
    /// What the task changed in a file: the branch's commits and what is not committed. On
    /// `main`: what is not committed.
    fn file_diff(&self, task: &TaskId, place: &str, path: &str) -> ClientResult<DiffData> {
        let _ = (task, place, path);
        Err(ClientError::NotFound("places".into()))
    }
    /// Commits everything that is not committed.
    fn commit_place(&self, task: &TaskId, place: &str, message: &str) -> ClientResult<()> {
        let _ = (task, place, message);
        Err(ClientError::NotFound("places".into()))
    }
    /// Pushes the current branch, never by force.
    fn push_place(&self, task: &TaskId, place: &str) -> ClientResult<()> {
        let _ = (task, place);
        Err(ClientError::NotFound("places".into()))
    }
    /// Merges the branch into `main`.
    fn merge_place(
        &self,
        task: &TaskId,
        place: &str,
        before: &BeforeLeaving,
    ) -> ClientResult<MergeOutcome> {
        let _ = (task, place, before);
        Err(ClientError::NotFound("places".into()))
    }
    /// Pushes the branch and opens a pull request, or gives the one already open. Its address.
    fn propose_place(
        &self,
        task: &TaskId,
        place: &str,
        proposal: &Proposal,
    ) -> ClientResult<String> {
        let _ = (task, place, proposal);
        Err(ClientError::NotFound("places".into()))
    }
}

// ---------------------------------------------------------------- HTTP

/// Hooks and pushes are slow: longer than the limits of the service, which answers first.
const ACTION_TIMEOUT: Duration = Duration::from_secs(11 * 60);

#[derive(Deserialize)]
struct ApiPlaces {
    places: Vec<TaskPlace>,
}

#[derive(Deserialize)]
struct ApiEntries {
    entries: Vec<FolderEntry>,
}

#[derive(Deserialize)]
struct ApiFound {
    files: Vec<FoundFile>,
}

#[derive(Deserialize)]
struct ApiPullRequest {
    url: String,
}

fn places_path(task: &TaskId) -> String {
    format!("/tasks/{}/places", segment(task.as_str()))
}

fn place_path(task: &TaskId, place: &str, what: &str) -> String {
    format!("{}/{}/{what}", places_path(task), segment(place))
}

fn file_path(task: &TaskId, place: &str, what: &str, path: &str) -> String {
    format!("{}?path={}", place_path(task, place, what), segment(path))
}

impl HttpClient {
    fn act(&self, task: &TaskId, place: &str, what: &str, body: &Json) -> ClientResult<String> {
        self.send_within(
            Method::POST,
            &place_path(task, place, what),
            Some(body),
            ACTION_TIMEOUT,
        )
    }
}

impl PlacesClient for HttpClient {
    fn places(&self, task: &TaskId) -> ClientResult<Vec<TaskPlace>> {
        self.get::<ApiPlaces>(&places_path(task)).map(|a| a.places)
    }

    fn folder(&self, task: &TaskId, place: &str, path: &str) -> ClientResult<Vec<FolderEntry>> {
        self.get::<ApiEntries>(&file_path(task, place, "folder", path))
            .map(|a| a.entries)
    }

    fn find_files(&self, task: &TaskId, query: &str) -> ClientResult<Vec<FoundFile>> {
        let path = format!(
            "/tasks/{}/files?query={}",
            segment(task.as_str()),
            segment(query)
        );
        self.get::<ApiFound>(&path).map(|a| a.files)
    }

    fn file(&self, task: &TaskId, place: &str, path: &str) -> ClientResult<FileContent> {
        self.get(&file_path(task, place, "file", path))
    }

    fn save_file(
        &self,
        task: &TaskId,
        place: &str,
        path: &str,
        was: &str,
        text: &str,
    ) -> ClientResult<()> {
        let body = json!({ "was": was, "text": text });
        self.send(
            Method::PUT,
            &file_path(task, place, "file", path),
            Some(&body),
        )?;
        Ok(())
    }

    fn file_diff(&self, task: &TaskId, place: &str, path: &str) -> ClientResult<DiffData> {
        let text = self.send(Method::GET, &file_path(task, place, "diff", path), None)?;
        Ok(api::parse_diff(&text))
    }

    fn commit_place(&self, task: &TaskId, place: &str, message: &str) -> ClientResult<()> {
        self.act(task, place, "commit", &json!({ "message": message }))?;
        Ok(())
    }

    fn push_place(&self, task: &TaskId, place: &str) -> ClientResult<()> {
        self.act(task, place, "push", &json!({}))?;
        Ok(())
    }

    fn merge_place(
        &self,
        task: &TaskId,
        place: &str,
        before: &BeforeLeaving,
    ) -> ClientResult<MergeOutcome> {
        let text = self.act(task, place, "merge", &json!(before))?;
        serde_json::from_str(&text).map_err(|e| ClientError::BadResponse(e.to_string()))
    }

    fn propose_place(
        &self,
        task: &TaskId,
        place: &str,
        proposal: &Proposal,
    ) -> ClientResult<String> {
        let text = self.act(task, place, "pull-request", &json!(proposal))?;
        let made: ApiPullRequest =
            serde_json::from_str(&text).map_err(|e| ClientError::BadResponse(e.to_string()))?;
        Ok(made.url)
    }
}

// ---------------------------------------------------------------- cache

/// Reads a value of the cache; the last argument is a variant of [`Value`].
macro_rules! cached {
    ($client:expr, $key:expr, $variant:ident) => {
        $client.read($key, |v| match v {
            Value::$variant(x) => Some(x.clone()),
            _ => None,
        })
    };
}

impl PlacesClient for CachedClient {
    fn places(&self, task: &TaskId) -> ClientResult<Vec<TaskPlace>> {
        cached!(self, Key::Places(task.clone()), Places)
    }

    fn folder(&self, task: &TaskId, place: &str, path: &str) -> ClientResult<Vec<FolderEntry>> {
        cached!(
            self,
            Key::Folder(task.clone(), place.to_owned(), path.to_owned()),
            Folder
        )
    }

    fn find_files(&self, task: &TaskId, query: &str) -> ClientResult<Vec<FoundFile>> {
        cached!(
            self,
            Key::FoundFiles(task.clone(), query.to_owned()),
            FoundFiles
        )
    }

    fn file(&self, task: &TaskId, place: &str, path: &str) -> ClientResult<FileContent> {
        cached!(
            self,
            Key::File(task.clone(), place.to_owned(), path.to_owned()),
            File
        )
    }

    fn save_file(
        &self,
        task: &TaskId,
        place: &str,
        path: &str,
        was: &str,
        text: &str,
    ) -> ClientResult<()> {
        self.wrote(self.inner().save_file(task, place, path, was, text))
    }

    fn file_diff(&self, task: &TaskId, place: &str, path: &str) -> ClientResult<DiffData> {
        cached!(
            self,
            Key::FileDiff(task.clone(), place.to_owned(), path.to_owned()),
            Diff
        )
    }

    fn commit_place(&self, task: &TaskId, place: &str, message: &str) -> ClientResult<()> {
        self.wrote(self.inner().commit_place(task, place, message))
    }

    fn push_place(&self, task: &TaskId, place: &str) -> ClientResult<()> {
        self.wrote(self.inner().push_place(task, place))
    }

    fn merge_place(
        &self,
        task: &TaskId,
        place: &str,
        before: &BeforeLeaving,
    ) -> ClientResult<MergeOutcome> {
        self.wrote(self.inner().merge_place(task, place, before))
    }

    fn propose_place(
        &self,
        task: &TaskId,
        place: &str,
        proposal: &Proposal,
    ) -> ClientResult<String> {
        self.wrote(self.inner().propose_place(task, place, proposal))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_reads_with_its_defaults() {
        let read: ApiPlaces = serde_json::from_str(
            r#"{"places":[
                {"id":"a1","kind":"project","name":"Demo","path":"C:/demo"},
                {"id":"b2","kind":"worktree","name":"lot-1","project":"demo","path":"C:/w/lot-1",
                 "git":{"branch":"hp/t/lot-1","files":[{"path":"a.rs","change":"added"}],
                        "agents":[{"execution":"e1","agent":"dev-1"}]}}]}"#,
        )
        .unwrap();
        assert_eq!(read.places[0].git, None);
        let git = read.places[1].git.as_ref().unwrap();
        assert_eq!(git.files[0].change, FileChange::Added);
        assert_eq!(git.agents[0].agent, "dev-1");
        assert_eq!((git.unpushed, git.has_remote), (0, false));
    }

    #[test]
    fn contents_and_merges_carry_their_kind() {
        let content: FileContent =
            serde_json::from_str(r#"{"kind":"too_large","size":9}"#).unwrap();
        assert_eq!(content, FileContent::TooLarge { size: 9 });
        let outcome: MergeOutcome =
            serde_json::from_str(r#"{"kind":"conflict","files":["a.rs"]}"#).unwrap();
        let files = vec!["a.rs".to_owned()];
        assert_eq!(outcome, MergeOutcome::Conflict { files });
    }

    #[test]
    fn paths_travel_as_one_value() {
        let task = TaskId::from("t1");
        assert_eq!(
            file_path(&task, "p1", "file", "src/a b.rs"),
            "/tasks/t1/places/p1/file?path=src%2Fa%20b.rs"
        );
    }
}
