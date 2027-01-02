//! Layout of the application's data folder.
//!
//! ```text
//! <app data>/
//!   global/events.jsonl        projects, devices, quotas, order of the to-do list
//!   global/snapshots/
//!   tasks/<slug>-<short id>/   everything about one task, see [`TaskLayout`]
//!   projects/<project>/
//!     events.jsonl             the free chats of the project
//!     chats/<id>/events.jsonl
//!     snapshots/
//!   sessions/                  ephemeral session directories of the free chats
//!   concierge/
//!   traces/                    performance traces of the debug mode: may be deleted at any time
//! ```
//!
//! This folder is **never** the root folder (risk of corruption under OneDrive).

use std::path::{Path, PathBuf};

use honeypot_core::{ChatId, ExecutionId, ProjectId, TaskId};

/// Environment variable that overrides the default data folder.
pub const DATA_DIR_ENV: &str = "HONEYPOT_DATA_DIR";

const EVENTS_FILE: &str = "events.jsonl";
const TASKS_DIR: &str = "tasks";
const SNAPSHOTS_DIR: &str = "snapshots";
/// Longest title part of a task folder name: worktrees below it already have long paths.
const MAX_SLUG: usize = 24;
const SHORT_ID: usize = 8;
/// Folder of the images attached to human messages (next to a journal).
const ATTACHMENTS_DIR: &str = "attachments";

#[derive(Debug, Clone)]
pub struct DataLayout {
    root: PathBuf,
}

impl DataLayout {
    /// A relative `root` is made absolute (against the current directory): on Windows,
    /// only absolute paths get the `\\?\` form that lifts the 260-character limit of
    /// the file APIs, and worktrees make paths under the data folder long.
    pub fn new(root: impl Into<PathBuf>) -> Self {
        let root = root.into();
        let root = std::path::absolute(&root).unwrap_or(root);
        Self { root }
    }

    /// Default folder: `$HONEYPOT_DATA_DIR`, otherwise `%LOCALAPPDATA%\HoneyPot`
    /// (Windows), `~/.local/share/HoneyPot` (Linux), `~/Library/Application Support/HoneyPot` (macOS).
    pub fn default_location() -> Option<Self> {
        if let Some(dir) = std::env::var_os(DATA_DIR_ENV) {
            return Some(Self::new(dir));
        }
        dirs::data_local_dir().map(|d| Self::new(d.join("HoneyPot")))
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Until when the human saw what the tasks did.
    pub fn visit_file(&self) -> PathBuf {
        self.root.join("visit.json")
    }

    /// The runs an update of HoneyPot stopped, for the next start.
    pub fn update_file(&self) -> PathBuf {
        self.root.join("update.json")
    }

    /// The downloaded releases, and how the last installation went.
    pub fn updates_dir(&self) -> PathBuf {
        self.root.join("updates")
    }

    pub fn global_dir(&self) -> PathBuf {
        self.root.join("global")
    }

    pub fn global_events(&self) -> PathBuf {
        self.global_dir().join(EVENTS_FILE)
    }

    pub fn global_snapshots(&self) -> PathBuf {
        self.global_dir().join(SNAPSHOTS_DIR)
    }

    pub fn project_dir(&self, project: &ProjectId) -> PathBuf {
        self.root.join("projects").join(project.as_str())
    }

    /// Durable notes of the agents of a project, one file per topic.
    pub fn project_notes(&self, project: &ProjectId) -> PathBuf {
        self.project_dir(project).join("notes")
    }

    /// Files the user shares with every agent of a project.
    pub fn project_files(&self, project: &ProjectId) -> PathBuf {
        self.project_dir(project).join("files")
    }

    pub fn project_events(&self, project: &ProjectId) -> PathBuf {
        self.project_dir(project).join(EVENTS_FILE)
    }

    pub fn project_snapshots(&self, project: &ProjectId) -> PathBuf {
        self.project_dir(project).join(SNAPSHOTS_DIR)
    }

    /// The folders of the tasks. A task exists when its folder does: there is no other
    /// registry.
    pub fn tasks_dir(&self) -> PathBuf {
        self.root.join(TASKS_DIR)
    }

    /// Where the folder of a **new** task goes. The name is fixed at creation: renaming
    /// the task later does not move it.
    pub fn new_task(&self, task: &TaskId, title: &str) -> TaskLayout {
        TaskLayout::at(self.tasks_dir().join(task_folder_name(task, title)))
    }

    /// The existing task folders (those that hold a journal), sorted by name.
    pub fn task_folders(&self) -> std::io::Result<Vec<TaskLayout>> {
        let entries = match std::fs::read_dir(self.tasks_dir()) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e),
        };
        let mut out = Vec::new();
        for entry in entries {
            let task = TaskLayout::at(entry?.path());
            if task.events().is_file() {
                out.push(task);
            }
        }
        out.sort_by(|a, b| a.dir.cmp(&b.dir));
        Ok(out)
    }

    pub fn chat_events(&self, project: &ProjectId, chat: &ChatId) -> PathBuf {
        self.chat_dir(project, chat).join(EVENTS_FILE)
    }

    /// Folder of a free chat (§9): `projects/<p>/chats/<id>/`.
    pub fn chat_dir(&self, project: &ProjectId, chat: &ChatId) -> PathBuf {
        self.project_dir(project).join("chats").join(chat.as_str())
    }

    /// Images attached to the human messages of a free chat.
    pub fn chat_attachments(&self, project: &ProjectId, chat: &ChatId) -> PathBuf {
        self.chat_dir(project, chat).join(ATTACHMENTS_DIR)
    }

    /// Root of the ephemeral session directories of the free chats (§9). Those of a task's
    /// agents are in its folder: [`TaskLayout::run_sessions`].
    pub fn sessions_dir(&self) -> PathBuf {
        self.root.join("sessions")
    }

    /// The concierge's live state (§17): its journal, its notebook, its sessions.
    pub fn concierge_dir(&self) -> PathBuf {
        self.root.join("concierge")
    }

    /// The concierge journal (`ConciergeEvent`s).
    pub fn concierge_events(&self) -> PathBuf {
        self.concierge_dir().join(EVENTS_FILE)
    }

    /// The concierge's notebook, rewritten whole by the concierge itself.
    pub fn concierge_notebook(&self) -> PathBuf {
        self.concierge_dir().join("notebook.md")
    }

    /// Ephemeral session folders of the concierge's wake-ups (removed afterwards).
    pub fn concierge_sessions(&self) -> PathBuf {
        self.concierge_dir().join("sessions")
    }

    /// What each operation took, in the debug mode (`honeypot-trace`). The app never reads it.
    pub fn traces_dir(&self) -> PathBuf {
        self.root.join("traces")
    }

    /// The visual themes imported in the app, one YAML file each.
    pub fn themes_dir(&self) -> PathBuf {
        self.root.join("themes")
    }

    /// File holding the local API access token (§12).
    pub fn api_token_file(&self) -> PathBuf {
        self.root.join("api-token")
    }
}

/// The folder of one task, and where each thing goes in it:
///
/// ```text
/// tasks/<slug>-<short id>/
///   events.jsonl             journal of the task
///   snapshots/               disposable, speeds up loading
///   files/                   what the human brings: specs, screenshots
///   documents/               what is published: `<name>.md`, the latest version
///     .versions/<name>/<n>.md
///     pictures/              what they show, named after its content
///   notes/                   working notes between agents, one file per topic
///   private-notes.json       what the human noted for themselves
///   private/                 what they prepare alone, never read by an agent
///     points.json
///     review.json            the review they are writing
///   ignored-files.json       unpublished files they do not want to hear about
///   runs/<run>/
///     events.jsonl           journal of the run
///     artifacts/
///     folder-marks.json      what its folders held between its batches
///     attachments/           images of the messages written to its agents
///     sessions/<agent>/      ephemeral
///     snapshots/
///   worktrees/<name>/<repo>/
/// ```
///
/// Never write an `AGENTS.md` or a `CLAUDE.md` in it: harnesses read them from the parent
/// folders of a worktree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskLayout {
    dir: PathBuf,
}

impl TaskLayout {
    /// The task whose folder is `dir`.
    pub fn at(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Name of the folder: the slug of the title and the short id. Also names the git
    /// branches of the task (`hp/<folder name>/<worktree>`).
    pub fn name(&self) -> &str {
        self.dir
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default()
    }

    pub fn events(&self) -> PathBuf {
        self.dir.join(EVENTS_FILE)
    }

    pub fn snapshots(&self) -> PathBuf {
        self.dir.join(SNAPSHOTS_DIR)
    }

    /// What the human brings: specs, screenshots pasted in the description.
    pub fn files(&self) -> PathBuf {
        self.dir.join("files")
    }

    /// The latest version of each document. The human may edit these files.
    pub fn documents(&self) -> PathBuf {
        self.dir.join("documents")
    }

    pub fn document(&self, name: &str) -> PathBuf {
        self.documents().join(format!("{name}.md"))
    }

    /// The pictures of the documents, named after their content: all the versions share them.
    pub fn document_pictures(&self) -> PathBuf {
        self.documents().join("pictures")
    }

    pub fn document_version(&self, name: &str, version: u32) -> PathBuf {
        self.documents()
            .join(".versions")
            .join(name)
            .join(format!("{version}.md"))
    }

    pub fn notes(&self) -> PathBuf {
        self.dir.join("notes")
    }

    /// What the human noted for themselves. No agent is ever told about it.
    pub fn private_notes(&self) -> PathBuf {
        self.dir.join("private-notes.json")
    }

    /// What the human prepares alone.
    pub fn private_dir(&self) -> PathBuf {
        self.dir.join("private")
    }

    pub fn private_points(&self) -> PathBuf {
        self.private_dir().join("points.json")
    }

    pub fn review_draft(&self) -> PathBuf {
        self.private_dir().join("review.json")
    }

    /// The remarks on the documents that did not leave yet.
    pub fn remarks(&self) -> PathBuf {
        self.private_dir().join("remarks.json")
    }

    /// The unpublished files the human does not want to hear about.
    pub fn ignored_files(&self) -> PathBuf {
        self.dir.join("ignored-files.json")
    }

    /// What the concierge of the task wants to remember.
    pub fn concierge_notebook(&self) -> PathBuf {
        self.dir.join("concierge.md")
    }

    pub fn runs(&self) -> PathBuf {
        self.dir.join("runs")
    }

    pub fn run_dir(&self, run: &ExecutionId) -> PathBuf {
        self.runs().join(run.as_str())
    }

    pub fn run_events(&self, run: &ExecutionId) -> PathBuf {
        self.run_dir(run).join(EVENTS_FILE)
    }

    pub fn run_snapshots(&self, run: &ExecutionId) -> PathBuf {
        self.run_dir(run).join(SNAPSHOTS_DIR)
    }

    pub fn run_artifacts(&self, run: &ExecutionId) -> PathBuf {
        self.run_dir(run).join("artifacts")
    }

    /// Where the agents of a run write what is not code: the reports they publish, their notes.
    pub fn run_drafts(&self, run: &ExecutionId) -> PathBuf {
        self.run_dir(run).join("drafts")
    }

    /// What the folders of a run of the human held between its batches: live state, the service
    /// works without it.
    pub fn run_folder_marks(&self, run: &ExecutionId) -> PathBuf {
        self.run_dir(run).join("folder-marks.json")
    }

    /// Images attached to the messages the human wrote to the agents of a run.
    pub fn run_attachments(&self, run: &ExecutionId) -> PathBuf {
        self.run_dir(run).join(ATTACHMENTS_DIR)
    }

    /// Ephemeral session directories of the agents of a run (§4).
    pub fn run_sessions(&self, run: &ExecutionId) -> PathBuf {
        self.run_dir(run).join("sessions")
    }

    /// The runs that have a journal, oldest first (their ids sort by creation time).
    pub fn run_ids(&self) -> std::io::Result<Vec<ExecutionId>> {
        let entries = match std::fs::read_dir(self.runs()) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e),
        };
        let mut ids = Vec::new();
        for entry in entries {
            if let Some(name) = entry?.file_name().to_str() {
                let id = ExecutionId::from(name);
                if self.run_events(&id).is_file() {
                    ids.push(id);
                }
            }
        }
        ids.sort();
        Ok(ids)
    }

    pub fn worktrees(&self) -> PathBuf {
        self.dir.join("worktrees")
    }

    /// A named set of git worktrees: one folder per repository below it.
    pub fn worktree(&self, name: &str) -> PathBuf {
        self.worktrees().join(name)
    }

    /// Name of the worktree set a run works in: the short form of its id.
    pub fn run_worktree_name(run: &ExecutionId) -> String {
        format!("run-{}", short_id(run.as_str()))
    }
}

/// `<slug>-<short id>`: lower-case ASCII letters, digits and single dashes, so that it is a
/// valid folder name everywhere and a valid git branch component.
fn task_folder_name(task: &TaskId, title: &str) -> String {
    let mut slug = String::new();
    for c in title.chars().map(ascii_base) {
        if slug.len() >= MAX_SLUG {
            break;
        }
        match c {
            Some(c) => slug.push(c),
            None if !slug.is_empty() && !slug.ends_with('-') => slug.push('-'),
            None => {}
        }
    }
    let slug = slug.trim_matches('-');
    let slug = if slug.is_empty() { "task" } else { slug };
    format!("{slug}-{}", short_id(task.as_str()))
}

/// The last characters of an id: in a UUID v7 the first ones are the time, the last ones
/// are random.
fn short_id(id: &str) -> String {
    let chars: Vec<char> = id
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect();
    chars[chars.len().saturating_sub(SHORT_ID)..]
        .iter()
        .collect()
}

/// The lower-case ASCII letter or digit behind `c` (`É` gives `e`), `None` for the rest.
fn ascii_base(c: char) -> Option<char> {
    let c = c.to_lowercase().next()?;
    match c {
        'a'..='z' | '0'..='9' => Some(c),
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' => Some('a'),
        'ç' => Some('c'),
        'è' | 'é' | 'ê' | 'ë' => Some('e'),
        'ì' | 'í' | 'î' | 'ï' => Some('i'),
        'ñ' => Some('n'),
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' => Some('o'),
        'ù' | 'ú' | 'û' | 'ü' => Some('u'),
        'ý' | 'ÿ' => Some('y'),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relative_root_becomes_absolute() {
        let layout = DataLayout::new("rel-data");
        assert!(layout.root().is_absolute());
        assert!(layout.root().ends_with("rel-data"));
    }

    #[test]
    fn task_folders_have_short_readable_names() {
        let layout = DataLayout::new("data");
        let id = TaskId::from("01a233aa-9fc5-7000-8000-0123456789ab");
        let name = |title: &str| layout.new_task(&id, title).name().to_owned();
        assert_eq!(
            name("Écran d'accueil : trop lent"),
            "ecran-d-accueil-trop-len-456789ab"
        );
        assert_eq!(name("Écran"), "ecran-456789ab");
        assert_eq!(name("../../etc"), "etc-456789ab");
        assert_eq!(name("日本語"), "task-456789ab");
        assert_eq!(name(""), "task-456789ab");
    }

    #[test]
    fn a_task_exists_when_its_folder_holds_a_journal() {
        let dir = tempfile::tempdir().unwrap();
        let layout = DataLayout::new(dir.path());
        assert!(layout.task_folders().unwrap().is_empty());
        let task = layout.new_task(&"t1".into(), "One");
        std::fs::create_dir_all(task.dir()).unwrap();
        std::fs::create_dir_all(layout.tasks_dir().join("empty")).unwrap();
        assert!(layout.task_folders().unwrap().is_empty());
        std::fs::write(task.events(), "").unwrap();
        assert_eq!(layout.task_folders().unwrap(), std::slice::from_ref(&task));

        assert!(task.run_ids().unwrap().is_empty());
        for run in ["e2", "e1"] {
            std::fs::create_dir_all(task.run_dir(&run.into())).unwrap();
            std::fs::write(task.run_events(&run.into()), "").unwrap();
        }
        std::fs::create_dir_all(task.run_dir(&"no-journal".into())).unwrap();
        assert_eq!(task.run_ids().unwrap(), ["e1".into(), "e2".into()]);
    }
}
