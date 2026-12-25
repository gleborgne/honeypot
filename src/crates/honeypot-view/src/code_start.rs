//! Before a launch on another machine: the commit the agent starts from in each repository, what
//! is only on this computer, and what the human chose about it. The two machines only say what git
//! knows of their copies; the code goes through the online repository.

use std::cmp::Reverse;
use std::collections::BTreeMap;

use honeypot_client::{ClientError, ClientResult, ServiceClient};
use honeypot_core::ProjectId;
use honeypot_core::code::{
    CodeAnswer, CodeBranch, CodeCommit, CodeHereQuestion, CodeOnline, CodeOrigin, CodePush,
    CodeQuestion, CodeRepo, CodeStart, same_origin,
};
use jiff::Timestamp;

mod words;
pub use words::*;

/// What the human chose, for one machine and one set of projects.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Choices {
    /// The branch to start from, by name of repository; the usual one otherwise.
    pub branches: BTreeMap<String, String>,
    /// Put online the commits only this computer has. Never chosen for the human.
    pub send: bool,
    /// Start from the copy the machine has where it cannot reach the online repository.
    pub as_is: bool,
}

/// The choices of a form, and the launch they are about: a yes said for one is never one for
/// another.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Kept<K>(Option<(K, Choices)>);

impl<K> Default for Kept<K> {
    fn default() -> Self {
        Self(None)
    }
}

impl<K: PartialEq> Kept<K> {
    pub fn of(&self, launch: &K) -> Choices {
        let kept = self.0.as_ref().filter(|(about, _)| about == launch);
        kept.map(|(_, choices)| choices.clone()).unwrap_or_default()
    }

    pub fn change(&mut self, launch: K, change: impl FnOnce(&mut Choices)) {
        let mut choices = self.of(&launch);
        change(&mut choices);
        self.0 = Some((launch, choices));
    }

    /// The same launch goes on in another form.
    pub fn move_to(&mut self, name: impl FnOnce(K) -> K) {
        self.0 = self.0.take().map(|(about, choices)| (name(about), choices));
    }
}

/// What is known of the start now.
#[derive(Debug, Clone, PartialEq)]
pub enum Seen {
    /// The online repositories are being asked.
    Asking,
    /// The service of that machine is older than the question: the run starts from its copies.
    Unsaid,
    Failed(ClientError),
    Known(Plan),
}

/// Reads both machines. `twins`: the projects of the launch, as this computer knows them.
pub fn see(
    there: &dyn ServiceClient,
    here: &dyn ServiceClient,
    question: &CodeQuestion,
    twins: Vec<ProjectId>,
    choices: &Choices,
) -> Seen {
    let answer = match there.code(question) {
        Ok(answer) => answer,
        Err(ClientError::Loading) => return Seen::Asking,
        Err(ClientError::NotFound(_)) => return Seen::Unsaid,
        Err(error) => return Seen::Failed(error),
    };
    let ours = match question_here(&answer, twins).map(|q| here.code_here(&q)) {
        Some(Ok(ours)) => ours,
        Some(Err(ClientError::Loading)) => return Seen::Asking,
        // This computer has nothing to say of them: the launch does not need it.
        Some(Err(_)) | None => CodeAnswer::default(),
    };
    Seen::Known(Plan::new(&answer, &ours, choices))
}

/// What to ask this computer about the same online repositories. `None`: they have none.
pub fn question_here(there: &CodeAnswer, projects: Vec<ProjectId>) -> Option<CodeHereQuestion> {
    let origins: Vec<CodeOrigin> = (there.repos.iter())
        .filter_map(|repo| {
            Some(CodeOrigin {
                origin: repo.origin.clone()?,
                copy: repo.head.as_ref().map(|head| head.id.clone()),
            })
        })
        .collect();
    (!origins.is_empty()).then_some(CodeHereQuestion {
        origins,
        projects,
        again: false,
    })
}

#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    pub repos: Vec<RepoPlan>,
    choices: Choices,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RepoPlan {
    /// Its name in the run.
    pub name: String,
    /// Where it is online: `github.com`.
    pub site: Option<String>,
    pub from: From,
    /// What the human can start from: the usual branch, the current one of this computer, then
    /// the latest first.
    pub branches: Vec<BranchRow>,
    /// What the chosen branch has on this computer only. `None`: nothing.
    pub own: Option<Own>,
    /// Files of this computer that no commit has.
    pub changed_files: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub enum From {
    Online {
        branch: String,
        commit: CodeCommit,
    },
    /// The branch is on this computer only: choosing it is asking to put it online.
    OnlyHere {
        branch: String,
        push: CodePush,
        commits: u32,
    },
    /// The copy the machine has, as it is.
    OldCopy {
        why: Old,
        branch: Option<String>,
        head: Option<CodeCommit>,
        /// Commits of the usual branch it does not have; `None`: nobody can tell.
        missing: Option<u32>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Old {
    NoRemote,
    /// The online repository has no branch yet.
    Empty,
    /// What git said.
    Refused(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Own {
    /// Newest first, not all of them.
    pub commits: Vec<CodeCommit>,
    pub count: u32,
    /// `None`: the online branch went on without them, git would refuse them.
    pub push: Option<CodePush>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BranchRow {
    pub name: String,
    pub kind: BranchKind,
    /// Its last commit.
    pub at: Option<Timestamp>,
    pub chosen: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BranchKind {
    Usual,
    /// Online, and on this computer.
    Mine,
    /// On this computer only, with so many commits of its own.
    OnlyHere(u32),
    OnlineOnly,
}

/// What the launch does: first this computer puts these online, then the run starts there.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Departure {
    pub push: Vec<CodePush>,
    pub code: Vec<CodeStart>,
}

impl Departure {
    /// Puts online what must be, then does `launch` on the other machine. Waits. A push that is
    /// refused starts nothing.
    pub fn leave<T>(
        &self,
        here: &dyn ServiceClient,
        there: &dyn ServiceClient,
        question: &CodeQuestion,
        launch: impl FnOnce() -> ClientResult<T>,
    ) -> ClientResult<T> {
        let done = (self.push.iter())
            .try_for_each(|push| here.push_code(push))
            .map_err(|error| ClientError::NotSent(Box::new(error)))
            .and_then(|()| launch());
        // Some commits may be online by now, and no run made the other machine look.
        if done.is_err() && !self.push.is_empty() {
            let _ = there.code_again(question);
        }
        done
    }
}

impl Plan {
    pub fn new(there: &CodeAnswer, here: &CodeAnswer, choices: &Choices) -> Self {
        let ours = |repo: &CodeRepo| {
            let origin = repo.origin.as_deref()?;
            let same = |r: &&CodeRepo| r.origin.as_deref().is_some_and(|o| same_origin(o, origin));
            here.repos.iter().find(same)
        };
        let plan = |repo| RepoPlan::new(repo, ours(repo), choices);
        Self {
            repos: there.repos.iter().map(plan).collect(),
            choices: choices.clone(),
        }
    }

    /// The repositories the machine cannot reach online.
    pub fn refused(&self) -> impl Iterator<Item = &RepoPlan> {
        self.repos.iter().filter(|repo| repo.refusal().is_some())
    }

    /// Those with commits this computer can put online.
    pub fn sendable(&self) -> impl Iterator<Item = &RepoPlan> {
        let can = |repo: &&RepoPlan| repo.own.as_ref().is_some_and(|own| own.push.is_some());
        self.repos.iter().filter(can)
    }

    /// The human asked for the commits of this computer to go first.
    pub fn sends(&self) -> bool {
        self.choices.send
    }

    pub fn starts_as_is(&self) -> bool {
        self.choices.as_is
    }

    pub fn changed_files(&self) -> u32 {
        self.repos.iter().map(|repo| repo.changed_files).sum()
    }

    /// `None`: the human must first say yes to the old copy.
    pub fn departure(&self) -> Option<Departure> {
        if self.refused().next().is_some() && !self.choices.as_is {
            return None;
        }
        let mut out = Departure::default();
        for repo in &self.repos {
            let sent = match &repo.from {
                From::OldCopy { .. } => continue,
                From::OnlyHere { push, .. } => Some(push),
                From::Online { .. } => {
                    let own = repo.own.as_ref().filter(|_| self.choices.send);
                    own.and_then(|own| own.push.as_ref())
                }
            };
            let (branch, commit) = match (&repo.from, sent) {
                (_, Some(push)) => (&push.branch, &push.commit),
                (From::Online { branch, commit }, None) => (branch, &commit.id),
                (_, None) => continue,
            };
            out.code.push(CodeStart {
                repo: repo.name.clone(),
                branch: branch.clone(),
                commit: commit.clone(),
            });
            out.push.extend(sent.cloned());
        }
        Some(out)
    }
}

/// A branch as both machines see it.
struct Known<'a> {
    name: &'a str,
    online: Option<CodeCommit>,
    here: Option<&'a CodeBranch>,
}

impl Known<'_> {
    fn at(&self) -> Option<Timestamp> {
        let local = || self.here?.local.as_ref()?.at;
        self.online.as_ref().map_or_else(local, |commit| commit.at)
    }
}

impl RepoPlan {
    fn new(there: &CodeRepo, here: Option<&CodeRepo>, choices: &Choices) -> Self {
        let site = there.origin.as_deref().and_then(|o| o.split('/').next());
        let mut plan = Self {
            name: there.name.clone(),
            site: site.map(str::to_owned),
            from: From::OldCopy {
                why: Old::Empty,
                branch: there.branch.clone(),
                head: there.head.clone(),
                missing: here.and_then(|repo| repo.missing),
            },
            branches: Vec::new(),
            own: None,
            changed_files: here.map_or(0, |repo| repo.changed_files),
        };
        let why_old = match &there.online {
            CodeOnline::Reached => None,
            CodeOnline::Refused { why } => Some(Old::Refused(why.clone())),
            CodeOnline::None => Some(Old::NoRemote),
        };
        if let (Some(old), From::OldCopy { why, .. }) = (&why_old, &mut plan.from) {
            *why = old.clone();
            return plan;
        }
        let mut known = both(there, here);
        let current = here.and_then(|repo| repo.branch.as_deref());
        let usual = there.main.as_deref();
        known.sort_by_key(|branch| {
            (
                Some(branch.name) != usual,
                Some(branch.name) != current,
                Reverse(branch.at()),
                branch.name.to_owned(),
            )
        });
        let wanted = choices.branches.get(&there.name);
        let chosen = known
            .iter()
            .position(|branch| Some(branch.name) == wanted.map(String::as_str))
            .or_else(|| known.iter().position(|branch| Some(branch.name) == usual))
            // No usual branch online: one that is, rather than one this computer must send.
            .or_else(|| known.iter().position(|branch| branch.online.is_some()));
        plan.branches = (known.iter().enumerate())
            .map(|(ix, branch)| BranchRow {
                name: branch.name.to_owned(),
                kind: match (&branch.online, branch.here) {
                    _ if Some(branch.name) == usual => BranchKind::Usual,
                    (None, here) => BranchKind::OnlyHere(here.map_or(0, |b| b.ahead)),
                    (_, Some(b)) if b.here => BranchKind::Mine,
                    _ => BranchKind::OnlineOnly,
                },
                at: branch.at(),
                chosen: Some(ix) == chosen,
            })
            .collect();
        if let Some(chosen) = chosen {
            plan.start_from(&known[chosen], here);
        }
        plan
    }

    fn start_from(&mut self, branch: &Known, here: Option<&CodeRepo>) {
        let push = |tip: &CodeCommit| {
            let repo = here?;
            Some(CodePush {
                project: repo.project.clone(),
                repo: repo.name.clone(),
                branch: branch.name.to_owned(),
                commit: tip.id.clone(),
            })
        };
        let ours = branch.here;
        let tip = ours.and_then(|b| b.local.as_ref());
        match (&branch.online, tip.and_then(push)) {
            (Some(online), push) => {
                self.from = From::Online {
                    branch: branch.name.to_owned(),
                    commit: online.clone(),
                };
                // Sent since this computer last looked: nothing is only here any more.
                let sent = tip.is_some_and(|tip| tip.id == online.id);
                self.own = ours.filter(|b| b.ahead > 0 && !sent).map(|b| Own {
                    commits: b.commits.clone(),
                    count: b.ahead,
                    push: push.filter(|_| b.behind == 0),
                });
            }
            (None, Some(push)) => {
                self.from = From::OnlyHere {
                    branch: branch.name.to_owned(),
                    push,
                    commits: ours.map_or(0, |b| b.ahead),
                };
            }
            (None, None) => {}
        }
    }

    /// What git said, when the machine cannot reach the online repository.
    pub fn refusal(&self) -> Option<&str> {
        match &self.from {
            From::OldCopy {
                why: Old::Refused(why),
                ..
            } => Some(why),
            _ => None,
        }
    }

    /// The branch the run starts from.
    pub fn branch(&self) -> Option<&str> {
        match &self.from {
            From::Online { branch, .. } | From::OnlyHere { branch, .. } => Some(branch),
            From::OldCopy { branch, .. } => branch.as_deref(),
        }
    }
}

/// The branches that are online for the machine of the agent, then those only this computer has.
fn both<'a>(there: &'a CodeRepo, here: Option<&'a CodeRepo>) -> Vec<Known<'a>> {
    let ours = |name: &str| here?.branches.iter().find(|b| b.name == name);
    let mut out: Vec<Known> = (there.branches.iter())
        .filter_map(|branch| {
            let here = ours(&branch.name);
            let mut online = branch.online.clone()?;
            // A commit it did not bring yet has no title nor date: this computer may know them.
            let same = here.and_then(|b| {
                let tips = [b.online.as_ref(), b.local.as_ref()];
                tips.into_iter().flatten().find(|tip| tip.id == online.id)
            });
            if let Some(same) = same.filter(|_| online.at.is_none()) {
                online = same.clone();
            }
            Some(Known {
                name: &branch.name,
                online: Some(online),
                here,
            })
        })
        .collect();
    let only_here = (here.iter())
        .flat_map(|repo| &repo.branches)
        .filter(|b| b.online.is_none() && b.local.is_some())
        .filter(|b| !out.iter().any(|known| known.name == b.name))
        .map(|b| Known {
            name: &b.name,
            online: None,
            here: Some(b),
        })
        .collect::<Vec<_>>();
    out.extend(only_here);
    out
}

#[cfg(test)]
mod tests;
