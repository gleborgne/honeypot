//! The projects, and the sheet of one: what waits there, its chats, what it remembers, its pull
//! requests and what is planned.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// `GET /api/projects`, in the order of the PC.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct ProjectRow {
    pub id: String,
    pub name: String,
    /// "Project, in the group Shop"; `None` outside a group.
    pub place: Option<String>,
    /// "6 tasks in progress".
    pub detail: String,
    /// "2 things wait for you": its tasks.
    pub waits: Option<String>,
    /// An agent of one of its chats waits for a permission.
    pub chat_waits: bool,
}

/// `GET /api/projects/{id}`: its overview, and what its tabs announce.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct ProjectPage {
    pub id: String,
    pub name: String,
    pub place: Option<String>,
    pub chat_waits: bool,
    /// The facts to check.
    pub facts: u32,
    /// The pull requests that wait for the human.
    pub pulls: u32,
    pub description: Option<String>,
    /// "3 things wait for you".
    pub waits_title: String,
    pub waits: Vec<ProjectWait>,
    pub more_waits: Option<String>,
    pub moves_title: String,
    pub moves: Vec<ProjectMove>,
    /// "4 to launch, 9 finished: see the Board".
    pub others: Option<String>,
    pub repos: Vec<ProjectRepo>,
    /// "Claude 62 %".
    pub week: String,
    pub next: Option<ProjectOnce>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum ProjectWaitKind {
    Task,
    /// On the tab of the pull requests.
    Pull,
    /// On the tab of the memory.
    Facts,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct ProjectWait {
    pub kind: ProjectWaitKind,
    /// With `task`.
    pub task: Option<String>,
    pub title: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct ProjectMove {
    pub task: String,
    pub title: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct ProjectRepo {
    pub name: String,
    /// "GitHub, branch main".
    pub text: String,
}

/// Work that starts by itself, once.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct ProjectOnce {
    /// `None`: a recurring task, not made yet.
    pub task: Option<String>,
    pub title: String,
    /// "tomorrow 9:00".
    pub when: String,
}

/// `GET /api/projects/{id}/memory`.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct MemoryPage {
    /// "2 facts to check"; `None` without one.
    pub to_check: Option<String>,
    pub proposals: Vec<FactLine>,
    pub facts: Vec<FactLine>,
    pub files: Vec<SharedFileLine>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct FactLine {
    pub id: String,
    pub text: String,
    /// "Learned by dev in “Sort the list”", "You, yesterday".
    pub by: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct SharedFileLine {
    pub name: String,
    /// "2.4 MB".
    pub size: String,
}

/// `GET /api/projects/{id}/pulls`.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct PullsPage {
    pub title: String,
    /// "Read today 9:00".
    pub read: Option<String>,
    pub error: Option<String>,
    pub pulls: Vec<PullView>,
    /// What the agents repair without being told to.
    pub fix_tests: bool,
    pub fix_remarks: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct PullView {
    /// Sent back to have it repaired.
    pub url: String,
    /// Where it opens: a web page only.
    pub link: Option<String>,
    /// "Open on GitHub".
    pub open: String,
    pub task: String,
    pub title: String,
    /// "#118  hp/cache → main".
    pub route: String,
    pub signs: Vec<PullSign>,
    /// It waits for the human: the rest of the card is there only then.
    pub yours: bool,
    pub trouble: Option<String>,
    pub failed: Option<String>,
    pub remarks: Vec<PullRemarkView>,
    pub more: Option<String>,
    pub can_repair: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum PullTone {
    Plain,
    Good,
    Bad,
    /// Something works on it.
    Going,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct PullSign {
    pub text: String,
    pub tone: PullTone,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct PullRemarkView {
    pub author: String,
    /// "src/cache.rs, line 42".
    pub place: Option<String>,
    pub text: String,
    /// Why to read it before an agent does: its author may not write in the repository.
    pub stranger: Option<String>,
}

/// `GET /api/projects/{id}/planned`.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct PlannedPage {
    pub repeats: Vec<RepeatLine>,
    pub once: Vec<ProjectOnce>,
    /// For every project.
    pub resume_on_reset: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct RepeatLine {
    pub id: String,
    pub fields: RepeatFields,
    /// "Every Monday, 9:00. Next: Mon Jan 4, 9:00".
    pub when: String,
    /// "Last one: succeeded".
    pub last: Option<String>,
    pub last_task: Option<String>,
    pub trouble: Option<String>,
    /// The trouble is to repair, not only to know.
    pub broken: bool,
    pub paused: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum EveryKind {
    Day,
    Weekday,
    Week,
    Month,
}

/// What the human writes of a task that comes back.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct RepeatFields {
    pub title: String,
    pub description: String,
    /// A `RunnerChoice::id`.
    pub runner: String,
    pub every: EveryKind,
    /// With `week`: 1 is Monday. With `month`: the date.
    pub day: i8,
    /// "09:00", in the time zone of the PC.
    pub time: String,
}

/// `POST /api/projects/{id}/change`. Answers [`ProjectChanged`].
#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct ProjectChangeBody {
    pub key: String,
    /// The human said yes to what acts outside the PC. Without it: 409 `confirmation_required`.
    #[serde(default)]
    pub confirmed: bool,
    pub change: ProjectChange,
}

#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(tag = "what", rename_all = "snake_case")]
#[ts(export)]
pub enum ProjectChange {
    AddFact {
        text: String,
    },
    EditFact {
        id: String,
        text: String,
    },
    RemoveFact {
        id: String,
    },
    /// `text`: the words changed on the way.
    KeepProposal {
        id: String,
        text: Option<String>,
    },
    RefuseProposal {
        id: String,
    },
    RestoreProposal {
        id: String,
    },
    RemoveFile {
        name: String,
    },
    RefreshPulls,
    /// To let agents repair alone is asked about: they push on the site.
    SetRules {
        fix_tests: bool,
        fix_remarks: bool,
    },
    /// Asked about: the agent pushes on the site.
    Repair {
        url: String,
    },
    /// `id`: the one that is changed. `None`: a new one.
    SaveRepeat {
        id: Option<String>,
        fields: RepeatFields,
        /// `RunnerChoice::revision` as it was shown.
        revision: String,
    },
    RemoveRepeat {
        id: String,
    },
    PauseRepeat {
        id: String,
        paused: bool,
    },
    StartRepeat {
        id: String,
    },
    ResumeOnReset {
        on: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct ProjectChanged {
    /// The task it made.
    pub task: Option<String>,
    /// It was made, but did not start: why.
    pub warning: Option<String>,
}
