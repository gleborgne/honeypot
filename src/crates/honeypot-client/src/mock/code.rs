//! The copies of the demo projects and their online repositories. Every machine of the demo is one
//! of these clients: what is only on this computer is in the answers of `code_here`.

use honeypot_core::ProjectId;
use honeypot_core::code::{
    CodeAnswer, CodeBranch, CodeCommit, CodeHereQuestion, CodeOnline, CodePush, CodeQuestion,
    CodeRepo, ProjectOrigins, RepoOrigin, same_origin,
};

use super::{MockClient, mock_ago};
use crate::code::CodeClient;
use crate::{ClientError, ClientResult, ProjectSummary, ServiceClient};

const HOUR: i64 = 3600;
const DAY: i64 = 24 * HOUR;

#[derive(Default)]
pub(super) struct Demo {
    /// The online repositories do not let this machine in.
    refused: bool,
    /// `(origin, branch)` sent from here.
    pushed: Vec<(String, String)>,
}

impl MockClient {
    /// A machine without access to the online repositories.
    pub fn without_access(self) -> Self {
        self.lock().code.refused = true;
        self
    }

    /// A machine with these projects only.
    pub fn with_projects(self, kept: &[&str]) -> Self {
        let others = super::BASE_PROJECTS.iter().filter(|p| !kept.contains(p));
        self.lock().removed = others.map(|p| ProjectId::from(*p)).collect();
        self
    }

    fn copies(&self) -> ClientResult<Vec<(ProjectId, String)>> {
        let all = self.projects()?.into_iter();
        let copies = |p: ProjectSummary| {
            let id = p.id;
            p.repos.into_iter().map(move |repo| (id.clone(), repo))
        };
        Ok(all.flat_map(copies).collect())
    }
}

/// `github.com/acme/site`. Two repositories of the demo are on no online repository.
fn origin(project: &ProjectId, repo: &str) -> Option<String> {
    match (project.as_str(), repo) {
        (_, "workers") | ("api", "api") => None,
        _ => Some(format!("github.com/acme/{repo}")),
    }
}

fn commit(id: &str, title: &str, ago: i64) -> CodeCommit {
    CodeCommit {
        id: format!("{id}{}", "0".repeat(40 - id.len())),
        title: title.into(),
        at: Some(mock_ago(ago)),
    }
}

/// The branches as this computer sees them; another machine only sees what is online.
fn branches(repo: &str) -> Vec<CodeBranch> {
    let online = |name: &str, at: CodeCommit, here: bool| CodeBranch {
        name: name.into(),
        online: Some(at),
        here,
        local: None,
        commits: Vec::new(),
        ahead: 0,
        behind: 0,
    };
    let mine = |branch: CodeBranch, commits: Vec<CodeCommit>| CodeBranch {
        here: true,
        local: commits.first().cloned(),
        ahead: commits.len() as u32,
        commits,
        ..branch
    };
    // Demo data, like the tasks of the mock (not UI text).
    let main = online(
        "main",
        commit("28e7a53f", "Page d'accueil plus légère", DAY + HOUR),
        true,
    );
    if repo != "site" {
        return vec![main];
    }
    let only_here = CodeBranch {
        online: None,
        ..online("export-csv", commit("0", "", 0), true)
    };
    vec![
        mine(
            main,
            vec![
                commit("a41c09e2", "Trier les sessions par heure de début", 40 * 60),
                commit("5d20f7b8", "Garder le tri quand on change de jour", HOUR),
            ],
        ),
        online(
            "trier-sessions",
            commit("77b0e1c4", "Tri par salle", 3 * HOUR),
            true,
        ),
        mine(
            only_here,
            vec![
                commit("c3f1a9d0", "Export : bouton de la page", 2 * HOUR),
                commit("9e8d7c61", "Export : dates au format local", 5 * HOUR),
                commit("41b2aa07", "Export : séparateur choisi", 6 * HOUR),
                commit("1f00c2d9", "Export CSV : première version", 7 * HOUR),
            ],
        ),
        online(
            "correctif-connexion",
            commit("e02d5b13", "Connexion gardée après une veille", 2 * DAY),
            false,
        ),
    ]
}

impl CodeClient for MockClient {
    fn code(&self, question: &CodeQuestion) -> ClientResult<CodeAnswer> {
        let kept = |repo: &String| question.repos.as_ref().is_none_or(|r| r.contains(repo));
        let refused = self.lock().code.refused;
        let old = |id, title, ago| Some(commit(id, title, ago));
        let read = |(project, name): (ProjectId, String)| {
            let origin = origin(&project, &name);
            let online = match &origin {
                None => CodeOnline::None,
                Some(_) if refused => CodeOnline::Refused {
                    why: "Permission denied (publickey)".into(),
                },
                Some(_) => CodeOnline::Reached,
            };
            let mut seen = Vec::new();
            if online == CodeOnline::Reached {
                seen = branches(&name);
                seen.retain(|b| b.online.is_some());
                for branch in &mut seen {
                    (branch.here, branch.local) = (branch.name == "main", None);
                    (branch.ahead, branch.commits) = (0, Vec::new());
                }
            }
            CodeRepo {
                project,
                name,
                origin,
                online,
                main: Some("main".into()),
                branch: Some("main".into()),
                head: old("91c04de7", "Formulaire de contact", 6 * DAY),
                branches: seen,
                changed_files: 0,
                missing: None,
            }
        };
        let copies = self.copies()?.into_iter();
        let asked = copies.filter(|(p, repo)| question.projects.contains(p) && kept(repo));
        Ok(CodeAnswer {
            repos: asked.map(read).collect(),
        })
    }

    fn code_here(&self, question: &CodeHereQuestion) -> ClientResult<CodeAnswer> {
        let copies = self.copies()?;
        let pushed = self.lock().code.pushed.clone();
        let mut repos = Vec::new();
        for asked in &question.origins {
            let found = copies.iter().find_map(|(project, name)| {
                let origin = origin(project, name)?;
                same_origin(&origin, &asked.origin).then_some((project, name, origin))
            });
            let Some((project, name, origin)) = found else {
                continue;
            };
            let mut all = branches(name);
            for branch in &mut all {
                let sent = (origin.clone(), branch.name.clone());
                if pushed.contains(&sent) {
                    branch.online = branch.local.take();
                    (branch.ahead, branch.commits) = (0, Vec::new());
                }
            }
            repos.push(CodeRepo {
                project: project.clone(),
                name: name.clone(),
                origin: Some(origin),
                online: CodeOnline::Reached,
                main: Some("main".into()),
                branch: Some(
                    if name == "site" {
                        "trier-sessions"
                    } else {
                        "main"
                    }
                    .into(),
                ),
                head: all.first().and_then(|b| b.online.clone()),
                branches: all,
                changed_files: if name == "site" { 3 } else { 0 },
                missing: Some(14),
            });
        }
        Ok(CodeAnswer { repos })
    }

    fn push_code(&self, push: &CodePush) -> ClientResult<()> {
        if self.lock().code.refused {
            return Err(ClientError::Api {
                code: "push_failed".into(),
                message: "Permission denied (publickey)".into(),
            });
        }
        if let Some(origin) = origin(&push.project, &push.repo) {
            let sent = (origin, push.branch.clone());
            self.lock().code.pushed.push(sent);
        }
        Ok(())
    }

    fn origins(&self) -> ClientResult<Vec<ProjectOrigins>> {
        let read = |project: ProjectSummary| ProjectOrigins {
            repos: project
                .repos
                .into_iter()
                .map(|name| RepoOrigin {
                    origin: origin(&project.id, &name),
                    name,
                })
                .collect(),
            project: project.id,
        };
        Ok(self.projects()?.into_iter().map(read).collect())
    }
}
