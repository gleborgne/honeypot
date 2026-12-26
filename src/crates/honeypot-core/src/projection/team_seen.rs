//! What a run knows of its team: who writes which file in which copy, what each agent handed
//! back, who failed and what was chosen, and the versions of a file to choose between.

use std::collections::BTreeMap;

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use super::ExecutionState;
use crate::event::team::{HandBack, SameFile, TeamChoice, TeamEvent, VersionChoice, Versions};

/// Most files followed in a run, the latest ones.
const MAX_FILES: usize = 1000;
/// Most files named in one hand-back.
const MAX_HANDED_FILES: usize = 20;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TeamSeen {
    /// By repository and path, in lower case.
    files: BTreeMap<String, TeamFile>,
    /// The files several agents write, oldest first.
    pub shared: Vec<SharedCopy>,
    /// By agent.
    pub hand_backs: BTreeMap<String, HandBackRecord>,
    pub down: BTreeMap<String, AgentDown>,
    /// Oldest first.
    pub versions: Vec<VersionsRecord>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct TeamFile {
    repo: String,
    path: String,
    /// Agent -> its last write.
    by: BTreeMap<String, Timestamp>,
}

impl TeamFile {
    fn last_write(&self) -> Option<Timestamp> {
        self.by.values().max().copied()
    }
}

/// A file several agents write, once they were told.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SharedCopy {
    pub repo: String,
    pub path: String,
    pub agents: Vec<String>,
    /// They work in the same folder.
    #[serde(default)]
    pub same_copy: bool,
    pub told_at: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HandBackRecord {
    pub at: Timestamp,
    #[serde(flatten)]
    pub hand_back: HandBack,
}

/// An agent that failed. `choice`: what the human decided since.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentDown {
    pub reason: String,
    pub at: Timestamp,
    #[serde(default)]
    pub choice: Option<TeamChoice>,
    #[serde(default)]
    pub chosen_at: Option<Timestamp>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VersionsRecord {
    pub versions: Versions,
    pub found_at: Timestamp,
    #[serde(default)]
    pub choice: Option<VersionChoice>,
    #[serde(default)]
    pub chosen_at: Option<Timestamp>,
}

impl TeamSeen {
    pub(super) fn apply(&mut self, event: &TeamEvent, at: Timestamp) {
        match event {
            TeamEvent::SameFile(file) => {
                let known = |s: &&mut SharedCopy| {
                    s.repo == file.repo && s.path.eq_ignore_ascii_case(&file.path)
                };
                match self.shared.iter_mut().find(known) {
                    Some(shared) => {
                        shared.agents.clone_from(&file.agents);
                        shared.same_copy = file.same_copy;
                        shared.told_at = at;
                    }
                    None => self.shared.push(SharedCopy {
                        repo: file.repo.clone(),
                        path: file.path.clone(),
                        agents: file.agents.clone(),
                        same_copy: file.same_copy,
                        told_at: at,
                    }),
                }
            }
            TeamEvent::HandedBack { agent, hand_back } => {
                let hand_back = hand_back.clone();
                let record = HandBackRecord { at, hand_back };
                self.hand_backs.insert(agent.clone(), record);
            }
            TeamEvent::Down { agent, reason } => {
                let down = AgentDown {
                    reason: reason.clone(),
                    at,
                    choice: None,
                    chosen_at: None,
                };
                self.down.insert(agent.clone(), down);
            }
            TeamEvent::Chosen { agent, choice } => {
                if let Some(down) = self.down.get_mut(agent) {
                    down.choice = Some(*choice);
                    down.chosen_at = Some(at);
                }
            }
            TeamEvent::VersionsFound(versions) => {
                self.versions
                    .retain(|v| v.versions.request != versions.request);
                self.versions.push(VersionsRecord {
                    versions: versions.clone(),
                    found_at: at,
                    choice: None,
                    chosen_at: None,
                });
            }
            TeamEvent::VersionChosen { request, choice } => {
                let found = self.versions.iter_mut();
                if let Some(v) = found.rev().find(|v| v.versions.request == *request) {
                    v.choice = Some(choice.clone());
                    v.chosen_at = Some(at);
                }
            }
        }
    }

    /// The agent failed and nobody decided what becomes of it.
    pub fn is_down(&self, agent: &str) -> bool {
        self.down.get(agent).is_some_and(|d| d.choice.is_none())
    }

    /// The agent failed and does not go on: nobody decided yet, or not to restart it.
    pub fn is_out(&self, agent: &str) -> bool {
        let down = self.down.get(agent);
        down.is_some_and(|d| d.choice != Some(TeamChoice::Restart))
    }

    fn wrote(&mut self, agent: &str, (repo, path): (String, String), at: Timestamp) {
        let key = format!("{repo}|{}", path.to_lowercase());
        if self.files.len() >= MAX_FILES && !self.files.contains_key(&key) {
            let oldest = self.files.iter().min_by_key(|(_, f)| f.last_write());
            if let Some(oldest) = oldest.map(|(key, _)| key.clone()) {
                self.files.remove(&oldest);
            }
        }
        let by = BTreeMap::new();
        let file = self.files.entry(key);
        let file = file.or_insert(TeamFile { repo, path, by });
        file.by.insert(agent.to_owned(), at);
    }
}

impl ExecutionState {
    /// `agent` wrote `path` for sure.
    pub(super) fn team_wrote(&mut self, agent: &str, path: &str, at: Timestamp) {
        if let Some(place) = self.place_in_repo(agent, path) {
            self.team.wrote(agent, place, at);
        }
    }

    /// The repository and the path from its root of a file `agent` names; `None` outside of the
    /// folders of the run.
    fn place_in_repo(&self, agent: &str, path: &str) -> Option<(String, String)> {
        let track = self.agents.get(agent)?;
        let path = path.replace('\\', "/");
        let tree = track.worktree.as_deref();
        let copies: Vec<(&str, String)> = match tree {
            Some(name) => {
                let tree = self.worktrees.iter().find(|w| w.name == name);
                let repos = tree.map(|t| &t.repos[..]).unwrap_or_default();
                repos
                    .iter()
                    .map(|r| (&*r.name, folder(&r.workdir)))
                    .collect()
            }
            None => {
                let repos = self.workspace.as_ref().map(|w| &w.repos[..]);
                let repos = repos.unwrap_or_default();
                repos
                    .iter()
                    .map(|r| (&*r.name, folder(&r.workdir)))
                    .collect()
            }
        };
        let absolute = path.starts_with('/') || path.as_bytes().get(1) == Some(&b':');
        if !absolute {
            let first = copies.first().map(|(name, _)| *name);
            let repo = track.repo.as_deref().or(first).unwrap_or_default();
            let path = path.strip_prefix("./").unwrap_or(&path);
            return Some((repo.to_owned(), path.to_owned()));
        }
        copies
            .iter()
            .filter_map(|(name, folder)| {
                let start = path.get(..folder.len())?;
                let rest = path.get(folder.len()..)?.strip_prefix('/')?;
                let within = !folder.is_empty() && start.eq_ignore_ascii_case(folder);
                within.then(|| (folder.len(), ((*name).to_owned(), rest.to_owned())))
            })
            .max_by_key(|(len, _)| *len)
            .map(|(_, place)| place)
    }

    /// The files HoneyPot saw `agent` write, its latest last.
    pub fn files_of(&self, agent: &str) -> Vec<&str> {
        let wrote = |f: &TeamFile| f.by.get(agent).copied();
        let mut files: Vec<_> = self
            .team
            .files
            .values()
            .filter_map(|f| Some((wrote(f)?, &*f.path)))
            .collect();
        files.sort();
        files.into_iter().map(|(_, path)| path).collect()
    }

    /// Completes what `agent` said with what HoneyPot saw of it.
    pub fn with_what_was_seen(&self, agent: &str, said: HandBack) -> HandBack {
        let files = self.files_of(agent);
        let more = files.len().saturating_sub(MAX_HANDED_FILES);
        let tests = self.work.agents.get(agent).and_then(|w| w.tests_now());
        HandBack {
            files: files[more..].iter().map(|f| (*f).to_owned()).collect(),
            more_files: more as u32,
            tests,
            ..said
        }
    }

    /// The last agent of the team that wrote this file, among those `wanted`.
    pub fn last_writer(
        &self,
        repo: &str,
        path: &str,
        wanted: impl Fn(&str) -> bool,
    ) -> Option<&str> {
        let file = self
            .team
            .files
            .get(&format!("{repo}|{}", path.to_lowercase()))?;
        let writers = file.by.iter().filter(|(agent, _)| wanted(agent));
        writers
            .max_by_key(|(_, at)| **at)
            .map(|(agent, _)| &**agent)
    }

    /// The files several agents of the team write and that one of them at least does not know of.
    pub fn untold_files(&self) -> Vec<SameFile> {
        self.team
            .files
            .values()
            .filter(|f| f.by.len() > 1)
            .filter_map(|f| self.same_file(f))
            .collect()
    }

    fn same_file(&self, file: &TeamFile) -> Option<SameFile> {
        // Who created the others unites them: only the children are told.
        let child = |id: &&String| {
            let track = self.agents.get(*id);
            track.is_some_and(|t| t.parent.is_some() && !self.is_integrated(t.worktree.as_deref()))
        };
        let agents: Vec<&String> = file.by.keys().filter(child).collect();
        let copy = |id: &String| self.agents.get(id).and_then(|t| t.worktree.as_deref());
        let live = |id: &&&String| self.agents.get(**id).is_some_and(|t| t.status.is_live());
        let first = copy(agents.first()?);
        let same_copy = agents.iter().all(|a| copy(a) == first);
        // In one folder, only those at work can write over each other.
        if agents.len() < 2 || same_copy && agents.iter().filter(live).count() < 2 {
            return None;
        }
        let known = self
            .team
            .shared
            .iter()
            .find(|s| s.repo == file.repo && s.path.eq_ignore_ascii_case(&file.path));
        let told: Vec<String> = agents
            .iter()
            .filter(|a| known.is_none_or(|k| !k.agents.contains(a)))
            .map(|a| (*a).clone())
            .collect();
        (!told.is_empty()).then(|| SameFile {
            repo: file.repo.clone(),
            path: file.path.clone(),
            agents: agents.into_iter().cloned().collect(),
            told,
            same_copy,
        })
    }

    fn is_integrated(&self, worktree: Option<&str>) -> bool {
        let tree = worktree.and_then(|name| self.worktrees.iter().find(|w| w.name == name));
        tree.is_some_and(|w| w.integrated)
    }

    /// Nothing is left to unite in this file: every copy that held it is merged.
    pub fn is_united(&self, shared: &SharedCopy) -> bool {
        !shared.same_copy
            && shared.agents.iter().all(|a| {
                let track = self.agents.get(a);
                let tree = track.and_then(|t| t.worktree.as_deref());
                tree.is_none() || self.is_integrated(tree)
            })
    }
}

fn folder(path: &std::path::Path) -> String {
    let path = path.to_string_lossy().replace('\\', "/");
    let path = path.strip_prefix("//?/").unwrap_or(&path);
    path.trim_end_matches('/').to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::{EventEnvelope, ExecutionEvent, WorktreeRepo};
    use crate::projection::Projection;
    use crate::projection::test_util::{Agents, agent_journal};
    use crate::{AgentRunStatus, RequestId};

    fn copy(j: &mut Agents, name: &str) {
        j.events.push(ExecutionEvent::WorktreeCreated {
            name: name.into(),
            agent: Some("sup-1".into()),
            repos: vec![WorktreeRepo {
                name: "app".into(),
                branch: name.into(),
                workdir: format!(r"C:\w\{name}\app").into(),
                base: "abc".into(),
            }],
        });
    }

    fn child(j: &mut Agents, id: &str, worktree: Option<&str>) {
        j.agent(id, Some("sup-1"));
        let at = j.events.len() - 2;
        if let ExecutionEvent::AgentRegistered { worktree: w, .. } = &mut j.events[at] {
            *w = worktree.map(str::to_owned);
        }
    }

    fn two_copies(script: impl FnOnce(&mut Agents)) -> ExecutionState {
        let events: Vec<EventEnvelope<ExecutionEvent>> = agent_journal(|j| {
            j.agent("sup-1", None);
            copy(j, "a");
            copy(j, "b");
            child(j, "dev-2", Some("a"));
            child(j, "dev-3", Some("b"));
            script(j);
        });
        ExecutionState::replay(&events)
    }

    #[test]
    fn one_file_in_two_copies_is_told_once() {
        let write = |j: &mut Agents| {
            j.write("dev-2", r"C:\w\a\app\src\S.tsx");
            j.write("dev-3", "src/s.tsx");
            j.write("dev-3", "src/other.tsx");
            j.write("dev-3", "C:/elsewhere/s.tsx");
        };
        let state = two_copies(write);
        let untold = state.untold_files();
        assert_eq!(untold.len(), 1);
        assert_eq!((&*untold[0].repo, &*untold[0].path), ("app", "src/S.tsx"));
        assert_eq!(untold[0].told, ["dev-2", "dev-3"]);
        assert!(!untold[0].same_copy);
        assert_eq!(state.files_of("dev-3"), ["src/S.tsx", "src/other.tsx"]);

        let told = untold[0].clone();
        let after = |more: &dyn Fn(&mut Agents)| {
            two_copies(|j| {
                write(j);
                j.events
                    .push(ExecutionEvent::Team(TeamEvent::SameFile(told.clone())));
                more(j);
            })
        };
        let state = after(&|j| j.write("dev-2", "src/s.tsx"));
        assert_eq!(state.untold_files(), []);
        assert!(!state.is_united(&state.team.shared[0]));
        // Who joins them later is told alone.
        let state = after(&|j| {
            copy(j, "c");
            child(j, "dev-4", Some("c"));
            j.write("dev-4", "src/s.tsx");
        });
        assert_eq!(state.untold_files()[0].told, ["dev-4"]);
        let state = after(&|j| {
            for name in ["a", "b"] {
                j.events.push(ExecutionEvent::WorktreeIntegrated {
                    name: name.into(),
                    agent: Some("sup-1".into()),
                });
            }
        });
        assert!(state.is_united(&state.team.shared[0]));
    }

    #[test]
    fn the_supervisor_and_a_merged_copy_do_not_count() {
        let state = two_copies(|j| {
            j.write("sup-1", "src/s.tsx");
            j.write("dev-2", "src/s.tsx");
        });
        assert_eq!(state.untold_files(), []);
        let state = two_copies(|j| {
            j.write("dev-2", "src/s.tsx");
            j.events.push(ExecutionEvent::WorktreeIntegrated {
                name: "a".into(),
                agent: Some("sup-1".into()),
            });
            j.write("dev-3", "src/s.tsx");
        });
        assert_eq!(state.untold_files(), []);
    }

    #[test]
    fn in_one_folder_both_must_be_at_work() {
        let state = |over: bool| {
            two_copies(|j| {
                child(j, "dev-4", None);
                child(j, "dev-5", None);
                j.write("dev-4", "x.rs");
                if over {
                    j.status("dev-4", AgentRunStatus::Succeeded);
                }
                j.write("dev-5", "x.rs");
            })
        };
        assert!(state(false).untold_files()[0].same_copy);
        assert_eq!(state(true).untold_files(), []);
    }

    #[test]
    fn a_hand_back_holds_what_was_seen() {
        let state = two_copies(|j| {
            for n in 0..25 {
                j.write("dev-2", &format!("f{n}.rs"));
            }
            j.shell(
                "dev-2",
                "cargo test",
                "test result: ok. 12 passed; 0 failed; 0 ignored",
                false,
            );
        });
        let said = HandBack {
            done: vec!["All".into()],
            ..HandBack::default()
        };
        let whole = state.with_what_was_seen("dev-2", said);
        assert_eq!((whole.files.len(), whole.more_files), (20, 5));
        assert_eq!(whole.files[19], "f24.rs");
        assert_eq!(whole.tests.unwrap().count, Some(12));
        assert_eq!(whole.done, ["All"]);
        let other = state.with_what_was_seen("dev-3", HandBack::default());
        assert_eq!(other, HandBack::default());
    }

    #[test]
    fn a_hand_back_says_what_changed_after_the_tests() {
        let changes = |script: &dyn Fn(&mut Agents)| {
            let state = two_copies(|j| {
                j.write("dev-2", "a.rs");
                j.shell("dev-2", "cargo test", "test result: ok. 1 passed", false);
                script(j);
            });
            let whole = state.with_what_was_seen("dev-2", HandBack::default());
            whole.tests.unwrap().changes_since
        };
        assert_eq!(changes(&|_| {}), 0);
        let edits = |j: &mut Agents| {
            for path in ["a.rs", "b.rs", "a.rs"] {
                j.write("dev-2", path);
            }
            // The file of another agent is not in its tests.
            j.write("dev-3", "c.rs");
        };
        assert_eq!(changes(&edits), 2);
        let tested = |j: &mut Agents| {
            edits(j);
            j.shell("dev-2", "cargo test", "test result: ok. 1 passed", false);
        };
        assert_eq!(changes(&tested), 0);
    }

    #[test]
    fn long_paths_that_start_alike_are_not_one_file() {
        let long = "deep/".repeat(50);
        let state = two_copies(|j| {
            j.write("dev-2", &format!("{long}a.rs"));
            j.write("dev-3", &format!("{long}b.rs"));
        });
        assert_eq!(state.untold_files(), []);
        assert_eq!(state.files_of("dev-2"), [format!("{long}a.rs")]);
        let writer = state.last_writer("app", &format!("{long}b.rs"), |_| true);
        assert_eq!(writer, Some("dev-3"));
        assert_eq!(state.work.written.len(), 2);
        assert_eq!(state.shared_files("dev-2"), []);
    }

    #[test]
    fn a_failure_and_its_choice() {
        let down = || {
            ExecutionEvent::Team(TeamEvent::Down {
                agent: "dev-2".into(),
                reason: "No database".into(),
            })
        };
        let state = two_copies(|j| j.events.push(down()));
        assert!(state.team.is_down("dev-2"));
        let state = two_copies(|j| {
            j.events.push(down());
            j.events.push(ExecutionEvent::Team(TeamEvent::Chosen {
                agent: "dev-2".into(),
                choice: TeamChoice::Restart,
            }));
        });
        assert!(!state.team.is_down("dev-2"));
        assert_eq!(state.team.down["dev-2"].choice, Some(TeamChoice::Restart));
    }

    #[test]
    fn a_choice_goes_to_its_versions() {
        let version = |agent: &str| crate::event::team::FileVersion {
            agent: Some(agent.into()),
            rev: "abc".into(),
        };
        let found = |request: &str, path: &str| {
            ExecutionEvent::Team(TeamEvent::VersionsFound(Versions {
                request: RequestId::from(request),
                repo: "app".into(),
                path: path.into(),
                worktree: "b".into(),
                left: version("dev-2"),
                right: version("dev-3"),
                base: None,
                alone: false,
            }))
        };
        let state = two_copies(|j| {
            j.events.push(found("r1", "x"));
            j.events.push(found("r2", "y"));
            j.events
                .push(ExecutionEvent::Team(TeamEvent::VersionChosen {
                    request: RequestId::from("r2"),
                    choice: VersionChoice::Left,
                }));
        });
        let choices: Vec<_> = state.team.versions.iter().map(|v| &v.choice).collect();
        assert_eq!(choices, [&None, &Some(VersionChoice::Left)]);
    }
}
