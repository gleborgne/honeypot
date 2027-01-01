//! Where the code of a task stands, next to its report, and the two ways it leaves: merged into
//! the main branch, or proposed as a pull request. Asked to git when it is shown: what a report
//! says of it is old the next minute.

use honeypot_client::{PlaceFileChange, PlaceGit, PlaceKind, TaskPlace};
use honeypot_i18n::{tr, trf, trn};

use crate::branches::main_name;

/// Something true of the code now. `settled`: nothing is left to do there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fact {
    pub text: String,
    pub settled: bool,
}

/// The two ways out of a branch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Way {
    Merge,
    PullRequest,
}

/// The code of a task in one repository.
#[derive(Debug, Clone, PartialEq)]
pub struct WorkLine {
    /// The place to act on.
    pub place: String,
    /// The branch or the worktree; to show only when there are several lines.
    pub name: String,
    pub facts: Vec<Fact>,
    pub merge: bool,
    pub propose: bool,
    /// An agent works there.
    pub at_work: bool,
    /// The address of the pull request already open.
    pub pull_request: Option<String>,
    /// Sent back with the action: the code the human looked at.
    pub revision: String,
    main: String,
    files: u32,
}

/// What an action asks before it runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Question {
    pub title: String,
    pub why: String,
    pub go: String,
    /// Files are committed on the way: a message is needed.
    pub commits: bool,
}

fn fact(text: String, settled: bool) -> Fact {
    Fact { text, settled }
}

fn is_main(git: &PlaceGit) -> bool {
    git.main.is_none() || git.branch == git.main
}

fn is_conflicted(git: &PlaceGit) -> bool {
    let mut files = git.files.iter();
    files.any(|file| file.change == PlaceFileChange::Conflicted)
}

/// Nobody works there, and its branch has something the main one does not.
pub fn can_leave(git: &PlaceGit) -> bool {
    let free = git.branch.is_some() && git.error.is_none() && git.agents.is_empty();
    free && !is_main(git) && !is_conflicted(git) && (git.to_merge > 0 || !git.files.is_empty())
}

/// A first pull request, or something new to send to the one that is open.
pub fn can_propose(git: &PlaceGit) -> bool {
    let news = git.pull_request.is_none() || !git.files.is_empty() || git.unpushed > 0;
    can_leave(git) && git.can_propose && news
}

fn committed(git: &PlaceGit) -> Fact {
    match git.files.len() {
        0 => fact(tr("ui.delivery.committed"), true),
        n => fact(trn("ui.thread.git.note.files", n), false),
    }
}

/// Of a branch that is not merged yet.
pub fn line_of(place: &TaskPlace, git: &PlaceGit) -> WorkLine {
    let main = main_name(git).to_owned();
    let mut facts = vec![committed(git)];
    if !is_main(git) {
        facts.push(fact(
            trf("ui.delivery.not_in_main", &[("main", main.clone())]),
            false,
        ));
    }
    if git.pull_request.is_some() {
        facts.push(fact(tr("ui.delivery.proposed"), true));
    }
    if git.has_remote && git.unpushed > 0 {
        facts.push(fact(tr("ui.delivery.not_sent"), false));
    }
    if !git.agents.is_empty() {
        facts.push(fact(tr("ui.delivery.at_work"), false));
    }
    WorkLine {
        facts,
        merge: can_leave(git),
        propose: can_propose(git),
        ..line(place, git, main)
    }
}

fn line(place: &TaskPlace, git: &PlaceGit, main: String) -> WorkLine {
    WorkLine {
        place: place.id.clone(),
        name: match place.kind {
            PlaceKind::Worktree => place.name.clone(),
            PlaceKind::Project => git.branch.clone().unwrap_or_else(|| place.name.clone()),
        },
        facts: Vec::new(),
        merge: false,
        propose: false,
        at_work: !git.agents.is_empty(),
        pull_request: git.pull_request.clone(),
        revision: git.revision.clone(),
        main,
        files: git.files.len() as u32,
    }
}

/// Everything is in the main branch; what it still has to send is said of it.
fn landed(places: &[TaskPlace], place: &TaskPlace, git: &PlaceGit, main: &str) -> WorkLine {
    let mut folders = places
        .iter()
        .filter(|p| p.kind == PlaceKind::Project && p.project == place.project);
    let home = folders.find_map(|p| p.git.as_ref().filter(|git| is_main(git)));
    let sent = home.filter(|home| home.has_remote).map(|home| {
        let key = match home.unpushed {
            0 => "ui.delivery.main_sent",
            _ => "ui.delivery.main_not_sent",
        };
        fact(trf(key, &[("main", main.to_owned())]), home.unpushed == 0)
    });
    let merged = trf("ui.delivery.in_main", &[("main", main.to_owned())]);
    let facts = [committed(git), fact(merged, true)];
    WorkLine {
        facts: facts.into_iter().chain(sent).collect(),
        // Merged: whatever became of it, the pull request is no longer the next step.
        pull_request: None,
        ..line(place, git, main.to_owned())
    }
}

/// The code of a task, branch by branch. Empty: it has none to speak of. `merged_in`: the main
/// branch that has all of its work, when HoneyPot saw it.
pub fn work_lines(places: &[TaskPlace], merged_in: Option<&str>) -> Vec<WorkLine> {
    let with_git = || places.iter().filter_map(|p| Some((p, p.git.as_ref()?)));
    let own = || with_git().filter(|(place, _)| place.kind == PlaceKind::Worktree);
    // In a worktree, the folder of the project has the work of somebody else.
    let apart = own().next().is_some();
    let looked = with_git().filter(|(place, _)| !apart || place.kind == PlaceKind::Worktree);
    let open: Vec<WorkLine> = looked
        .filter(|(_, git)| git.error.is_none())
        .filter(|(_, git)| {
            let to_send = is_main(git) && git.has_remote && git.unpushed > 0;
            !git.files.is_empty() || (!is_main(git) && git.to_merge > 0) || to_send
        })
        .map(|(place, git)| line_of(place, git))
        .collect();
    if !open.is_empty() {
        return open;
    }
    let Some(main) = merged_in else {
        return Vec::new();
    };
    let last = own().filter(|(_, git)| !is_main(git)).last();
    let last = last.map(|(place, git)| landed(places, place, git, main));
    last.into_iter().collect()
}

impl WorkLine {
    /// The name of the button.
    pub fn label(&self, way: Way) -> String {
        match way {
            Way::Merge => trf("ui.thread.git.merge.go", &[("main", self.main.clone())]),
            Way::PullRequest if self.pull_request.is_some() => tr("ui.delivery.pr.update"),
            Way::PullRequest => tr("ui.delivery.pr.make"),
        }
    }

    pub fn question(&self, way: Way) -> Question {
        let main = [("main", self.main.clone())];
        let (title, why) = match way {
            Way::Merge => (
                trf("ui.thread.git.merge.title", &main),
                trf("ui.delivery.merge.why", &main),
            ),
            Way::PullRequest if self.pull_request.is_some() => (
                tr("ui.delivery.pr.update_title"),
                tr("ui.delivery.pr.update_why"),
            ),
            Way::PullRequest => (tr("ui.delivery.pr.title"), trf("ui.delivery.pr.why", &main)),
        };
        let first = (self.files > 0).then(|| trn("ui.delivery.commits_first", self.files));
        Question {
            title,
            why: [Some(why), first]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(" "),
            go: self.label(way),
            commits: self.files > 0,
        }
    }
}

/// What an agent is asked when git refused the merge.
pub fn solve_words(place: &TaskPlace, git: &PlaceGit, files: &[String]) -> String {
    trf(
        "ui.thread.git.conflict.message",
        &[
            ("branch", git.branch.clone().unwrap_or_default()),
            ("path", place.path.clone()),
            ("main", main_name(git).to_owned()),
            ("files", files.join(", ")),
        ],
    )
}

#[cfg(test)]
mod tests;
