//! The places of the demo tasks, kept in memory: commits, pushes and merges change them like the
//! service would.
//!
//! [`BIG_TASK`] has five: `inwink-front` (merged lots not pushed yet), `inwink-ui` (an edit not
//! committed), lot 5 (files not committed, commits not pushed; its merge meets a conflict),
//! lot 6 (pushed, ready to merge) and lot 4 (already merged). The other tasks have the folder of
//! their project, clean.

use std::collections::{BTreeMap, BTreeSet};

use honeypot_core::{AgentRef, ProjectId, TaskId};
use jiff::Timestamp;

use super::board::{BIG_TASK, LOT_4, LOT_5, LOT_6};
use super::{MockClient, State, exec_id, mock_ago, mock_project_name};
use crate::places::FileChange;
use crate::*;

mod compare;
mod tree;

use tree::{Body, Tree};

/// Most files a search answers.
const MAX_FOUND: usize = 200;
/// A task whose work is over, with a report: what is left is to merge it, or to propose it.
const FINISHED: &str = "t-webhook";
/// The file both lot 5 and `main` changed.
const CONFLICT: &str = "src/app/boot.ts";
/// Who signs the commits of the demo.
const AUTHOR: &str = "Camille Morel";

/// The places the demo can change (the ones of [`BIG_TASK`]).
pub(super) struct Demo {
    places: Vec<MockPlace>,
    next_commit: u64,
}

#[derive(Clone)]
struct MockPlace {
    /// The task it is of.
    task: &'static str,
    id: &'static str,
    kind: PlaceKind,
    name: String,
    project: ProjectId,
    path: String,
    branch: String,
    /// The files when the branch left `main`.
    base: Tree,
    /// The files of the last commit.
    head: Tree,
    /// The files on the disk.
    work: Tree,
    /// Commits `main` does not have; on `main`, the ones not pushed.
    commits: Vec<PlaceCommit>,
    behind_main: u32,
    agents: Vec<&'static str>,
    pull_request: Option<String>,
}

fn commit(seed: u64, title: &str, at: Timestamp, pushed: bool) -> PlaceCommit {
    // Any stable 40 hexadecimal digits.
    let spread = |n: u64| {
        (seed + n)
            .wrapping_mul(0x9E37_79B9_7F4A_7C15)
            .rotate_left(23)
    };
    let id = format!("{:016x}{:016x}{:08x}", spread(1), spread(7), seed as u32);
    PlaceCommit {
        short: id[..7].to_owned(),
        id,
        title: title.to_owned(),
        author: AUTHOR.to_owned(),
        at,
        pushed,
    }
}

impl MockPlace {
    fn project(id: &'static str, project: &ProjectId, tree: Tree) -> Self {
        Self {
            task: BIG_TASK,
            id,
            kind: PlaceKind::Project,
            name: mock_project_name(project.as_str()),
            project: project.clone(),
            path: format!("C:/projets/{project}"),
            branch: "main".into(),
            base: tree.clone(),
            head: tree.clone(),
            work: tree,
            commits: Vec::new(),
            behind_main: 0,
            agents: Vec::new(),
            pull_request: None,
        }
    }

    fn worktree(id: &'static str, name: &str, agents: &[&'static str]) -> Self {
        let data = "C:/Users/demo/HoneyPot/tasks/refacto-perf-vague-2/worktrees";
        Self {
            id,
            kind: PlaceKind::Worktree,
            name: name.into(),
            path: format!("{data}/{name}/front"),
            branch: format!("hp/refacto-perf-vague-2/{name}"),
            agents: agents.to_vec(),
            ..Self::project(id, &ProjectId::from("inwink-front"), tree::front())
        }
    }

    fn on_main(&self) -> bool {
        self.kind == PlaceKind::Project
    }

    fn changed_files(&self) -> Vec<ChangedFile> {
        let paths: BTreeSet<_> = self.head.keys().chain(self.work.keys()).collect();
        paths
            .into_iter()
            .filter(|path| !tree::is_ignored(path))
            .filter_map(|path| {
                let (old, new) = (self.head.get(path), self.work.get(path));
                if old == new {
                    return None;
                }
                let (added, removed) = compare::counts(old, new);
                Some(ChangedFile {
                    path: (*path).to_owned(),
                    change: match (old, new) {
                        (None, _) => FileChange::Added,
                        (_, None) => FileChange::Deleted,
                        _ => FileChange::Modified,
                    },
                    added,
                    removed,
                })
            })
            .collect()
    }

    fn view(&self, task: &TaskId) -> TaskPlace {
        let pushed = self.commits.iter().filter(|c| c.pushed).count() as u32;
        let total = self.commits.len() as u32;
        TaskPlace {
            id: self.id.into(),
            kind: self.kind,
            name: self.name.clone(),
            project: Some(self.project.clone()),
            path: self.path.clone(),
            git: Some(PlaceGit {
                branch: Some(self.branch.clone()),
                main: Some("main".into()),
                files: self.changed_files(),
                commits: self.commits.clone(),
                unpushed: total - pushed,
                pushed,
                to_merge: if self.on_main() { 0 } else { total },
                behind_main: self.behind_main,
                has_remote: true,
                agents: self
                    .agents
                    .iter()
                    .map(|agent| AgentRef {
                        execution: exec_id(task.as_str()),
                        agent: (*agent).into(),
                    })
                    .collect(),
                revision: format!("{total}-{}", self.work.len()),
                can_propose: !self.on_main(),
                pull_request: self.pull_request.clone(),
                error: None,
            }),
        }
    }

    fn folder(&self, folder: &str) -> ClientResult<Vec<FolderEntry>> {
        let prefix = if folder.is_empty() {
            String::new()
        } else {
            format!("{folder}/")
        };
        // Folders first (`false` sorts before `true`), then the names whatever their case.
        let mut entries = BTreeMap::new();
        for path in self.work.keys() {
            let Some(rest) = path.strip_prefix(prefix.as_str()) else {
                continue;
            };
            let (name, is_dir) = match rest.split_once('/') {
                Some((name, _)) => (name, true),
                None => (rest, false),
            };
            let path = format!("{prefix}{name}");
            entries.insert(
                (!is_dir, name.to_lowercase()),
                FolderEntry {
                    name: name.into(),
                    is_dir,
                    ignored: tree::is_ignored(&path),
                    path,
                },
            );
        }
        if entries.is_empty() && !folder.is_empty() {
            return Err(refused("unknown_folder"));
        }
        Ok(entries.into_values().collect())
    }
}

fn refused(code: &str) -> ClientError {
    ClientError::Api {
        code: code.into(),
        message: code.replace('_', " "),
    }
}

/// The places of [`FINISHED`]: one commit, one file not committed, and no agent left.
fn finished() -> [MockPlace; 2] {
    let project = ProjectId::from("api-events");
    let mut home = MockPlace::project("p-webhook", &project, tree::small());
    home.task = FINISHED;
    let mut work = MockPlace {
        task: FINISHED,
        project,
        branch: format!("hp/{FINISHED}/run-1"),
        ..MockPlace::worktree("w-webhook", "run-1", &[])
    };
    work.base = tree::small();
    work.head = tree::small();
    work.head
        .insert("README.md", Body::Text("# Démo\n\nLe webhook.\n"));
    work.work = work.head.clone();
    work.work
        .insert("src/app/webhook.ts", Body::Text("export {};\n"));
    work.commits = vec![commit(71, "Signe les webhooks", mock_ago(26 * 60), false)];
    [home, work]
}

impl Demo {
    pub(super) fn new() -> Self {
        let mut front = MockPlace::project("p-front", &"inwink-front".into(), tree::front());
        front.commits = vec![
            commit(
                41,
                "Fusionne perf-2/lot-4-requetes",
                mock_ago(96 * 60),
                false,
            ),
            commit(
                40,
                "Regroupe les requêtes du menu",
                mock_ago(110 * 60),
                false,
            ),
        ];
        let mut ui = MockPlace::project("p-ui", &"inwink-ui".into(), tree::ui());
        ui.work = tree::ui_edited(&ui.head);

        let mut lot_5 = MockPlace::worktree("w-lot-5", LOT_5, &["lot-5", "lot-5-relecture"]);
        lot_5.work = tree::lot_5(&mut lot_5.head);
        lot_5.behind_main = 2;
        lot_5.commits = [
            ("Charge le menu après la page", 14, false),
            ("Charge chaque page à la demande", 38, false),
            ("Démarre sans attendre les images", 52, true),
            ("Mesure le temps de démarrage", 66, true),
        ]
        .iter()
        .enumerate()
        .map(|(n, (title, minutes, pushed))| {
            commit(54 - n as u64, title, mock_ago(minutes * 60), *pushed)
        })
        .collect();

        let mut lot_6 = MockPlace::worktree("w-lot-6", LOT_6, &["lot-6"]);
        tree::lot_6(&mut lot_6.head);
        lot_6.work = lot_6.head.clone();
        lot_6.commits = vec![
            commit(
                62,
                "Vérifie que la liste est lue une seule fois",
                mock_ago(9 * 60),
                true,
            ),
            commit(
                61,
                "Garde la liste des sessions en mémoire",
                mock_ago(21 * 60),
                true,
            ),
        ];

        let mut lot_4 = MockPlace::worktree("w-lot-4", LOT_4, &[]);
        lot_4.behind_main = 1;
        let mut places = vec![front, ui, lot_5, lot_6, lot_4];
        places.extend(finished());
        Self {
            places,
            next_commit: 100,
        }
    }

    fn new_commit(&mut self, title: &str) -> PlaceCommit {
        self.next_commit += 1;
        commit(self.next_commit, title, Timestamp::now(), false)
    }
}

impl State {
    /// The places of a task: the folders of its projects, then the worktrees of the demo.
    fn task_places(&self, task: &TaskId) -> ClientResult<Vec<MockPlace>> {
        let (card, _) = self.card(task)?;
        let demo = self.places.places.iter();
        let demo: Vec<_> = demo.filter(|p| p.task == task.as_str()).cloned().collect();
        if !demo.is_empty() {
            return Ok(demo);
        }
        let projects = match self.board.links.get(task) {
            Some(links) => links.scope(&self.tree),
            None => vec![card.project.clone()],
        };
        let files = || match task.as_str() {
            "t-mails" => tree::mails(),
            _ => tree::small(),
        };
        const IDS: [&str; 4] = ["p-1", "p-2", "p-3", "p-4"];
        Ok(projects
            .iter()
            .filter(|p| p.as_str() != api::NO_PROJECT)
            .zip(IDS)
            .map(|(project, id)| MockPlace::project(id, project, files()))
            .collect())
    }

    fn place(&self, task: &TaskId, id: &str) -> ClientResult<MockPlace> {
        self.task_places(task)?
            .into_iter()
            .find(|p| p.id == id)
            .ok_or_else(|| refused("unknown_place"))
    }

    /// Where the demo keeps a place that can change.
    fn place_index(&self, id: &str) -> Option<usize> {
        self.places.places.iter().position(|p| p.id == id)
    }
}

impl PlacesClient for MockClient {
    fn places(&self, task: &TaskId) -> ClientResult<Vec<TaskPlace>> {
        let places = self.lock().task_places(task)?;
        Ok(places.iter().map(|p| p.view(task)).collect())
    }

    fn folder(&self, task: &TaskId, place: &str, path: &str) -> ClientResult<Vec<FolderEntry>> {
        self.lock().place(task, place)?.folder(path)
    }

    fn find_files(&self, task: &TaskId, query: &str) -> ClientResult<Vec<FoundFile>> {
        let query = query.trim().to_lowercase();
        if query.is_empty() {
            return Ok(Vec::new());
        }
        let places = self.lock().task_places(task)?;
        let files = places.iter().flat_map(|place| {
            place.work.keys().map(|path| FoundFile {
                place: place.id.into(),
                path: (*path).into(),
            })
        });
        Ok(files
            .filter(|f| f.path.to_lowercase().contains(&query) && !tree::is_ignored(&f.path))
            .take(MAX_FOUND)
            .collect())
    }

    fn file(&self, task: &TaskId, place: &str, path: &str) -> ClientResult<FileContent> {
        let place = self.lock().place(task, place)?;
        Ok(match place.work.get(path) {
            Some(Body::Text(text)) => FileContent::Text {
                text: (*text).into(),
            },
            Some(Body::Binary) => FileContent::Binary,
            Some(Body::Large(size)) => FileContent::TooLarge { size: *size },
            None => FileContent::Missing,
        })
    }

    fn save_file(
        &self,
        task: &TaskId,
        place: &str,
        path: &str,
        was: &str,
        text: &str,
    ) -> ClientResult<()> {
        let mut s = self.lock();
        s.card(task)?;
        s.place(task, place)?;
        let index = s
            .place_index(place)
            .ok_or_else(|| refused("file_changed"))?;
        let body = s.places.places[index].work.get_mut(path);
        match body {
            Some(Body::Text(old)) if *old == was => {
                // The demo keeps its texts for good: a few saves, no more.
                *old = Box::leak(text.to_owned().into_boxed_str());
            }
            _ => return Err(refused("file_changed")),
        }
        s.changed();
        Ok(())
    }

    fn file_diff(&self, task: &TaskId, place: &str, path: &str) -> ClientResult<DiffData> {
        let place = self.lock().place(task, place)?;
        Ok(compare::diff(
            path,
            place.base.get(path),
            place.work.get(path),
        ))
    }

    fn commit_place(&self, task: &TaskId, place: &str, message: &str) -> ClientResult<()> {
        let mut s = self.lock();
        s.card(task)?;
        if message.trim().is_empty() {
            return Err(refused("empty_message"));
        }
        if s.place(task, place)?.changed_files().is_empty() {
            return Err(refused("nothing_to_commit"));
        }
        let new = s
            .places
            .new_commit(message.trim().lines().next().unwrap_or(""));
        if let Some(index) = s.place_index(place) {
            let place = &mut s.places.places[index];
            place.head = place.work.clone();
            if place.on_main() {
                place.base = place.head.clone();
            }
            place.commits.insert(0, new);
        }
        s.changed();
        Ok(())
    }

    fn push_place(&self, task: &TaskId, place: &str) -> ClientResult<()> {
        let mut s = self.lock();
        s.card(task)?;
        s.place(task, place)?;
        if let Some(index) = s.place_index(place) {
            let place = &mut s.places.places[index];
            if place.on_main() {
                place.commits.clear();
            } else {
                place.commits.iter_mut().for_each(|c| c.pushed = true);
            }
        }
        s.changed();
        Ok(())
    }

    fn propose_place(
        &self,
        task: &TaskId,
        place: &str,
        proposal: &Proposal,
    ) -> ClientResult<String> {
        if proposal.title.trim().is_empty() {
            return Err(refused("empty_title"));
        }
        if let Some(message) = &proposal.before.message {
            self.commit_place(task, place, message)?;
        }
        let from = self.lock().place(task, place)?;
        if from.on_main() {
            return Err(refused("on_main"));
        }
        if !from.changed_files().is_empty() {
            return Err(refused("uncommitted_changes"));
        }
        if from.commits.is_empty() {
            return Err(refused("nothing_to_propose"));
        }
        self.push_place(task, place)?;
        let mut s = self.lock();
        let url = "https://github.com/demo/front/pull/42";
        if let Some(index) = s.place_index(place) {
            s.places.places[index].pull_request = Some(url.into());
        }
        s.changed();
        Ok(url.into())
    }

    fn merge_place(
        &self,
        task: &TaskId,
        place: &str,
        before: &BeforeLeaving,
    ) -> ClientResult<MergeOutcome> {
        if let Some(message) = &before.message {
            self.commit_place(task, place, message)?;
        }
        let mut s = self.lock();
        s.card(task)?;
        let from = s.place(task, place)?;
        if from.on_main() {
            return Err(refused("on_main"));
        }
        if !from.changed_files().is_empty() {
            return Err(refused("uncommitted_changes"));
        }
        if from.commits.is_empty() {
            return Ok(MergeOutcome::UpToDate);
        }
        let target = s
            .places
            .places
            .iter()
            .position(|p| p.on_main() && p.task == from.task && p.project == from.project)
            .ok_or_else(|| refused("no_main"))?;
        if !s.places.places[target].changed_files().is_empty() {
            return Err(refused("target_dirty"));
        }
        if from.name == LOT_5 {
            return Ok(MergeOutcome::Conflict {
                files: vec![CONFLICT.into()],
            });
        }
        let merge = s.places.new_commit(&format!("Fusionne {}", from.name));
        let arrived = from.commits.len() as u32 + 1;
        let main = &mut s.places.places[target];
        for path in from.base.keys().chain(from.head.keys()) {
            match (from.base.get(path), from.head.get(path)) {
                (old, new) if old == new => {}
                (_, Some(body)) => {
                    main.head.insert(path, *body);
                }
                (_, None) => {
                    main.head.remove(path);
                }
            }
        }
        main.work = main.head.clone();
        main.base = main.head.clone();
        let own = from.commits.iter().map(|c| PlaceCommit {
            pushed: false,
            ..c.clone()
        });
        main.commits = std::iter::once(merge.clone())
            .chain(own)
            .chain(main.commits.drain(..))
            .collect();
        for other in &mut s.places.places {
            if other.on_main() || other.project != from.project {
                continue;
            }
            if other.id == from.id {
                other.commits.clear();
                other.base = other.head.clone();
                other.behind_main += 1;
            } else {
                other.behind_main += arrived;
            }
        }
        s.changed();
        Ok(MergeOutcome::Merged { commit: merge.id })
    }
}

#[cfg(test)]
mod tests;
