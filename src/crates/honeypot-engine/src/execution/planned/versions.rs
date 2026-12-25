//! Two versions of a file that Git cannot unite: the supervisor unites them, or the human
//! chooses. A choice is in the journal, so the merge that follows it needs nobody.

use std::collections::BTreeMap;
use std::sync::Arc;

use honeypot_core::projection::PendingKind;
use honeypot_core::{
    ExecutionEvent, FileVersion, HumanAnswer, HumanRequestKind, RequestId, StepId, TeamEvent,
    VersionChoice, Versions,
};
use honeypot_git::{Keep, Repo, Stages};
use honeypot_i18n::translate;

use crate::error::EngineError;
use crate::execution::ctx::{ExecutionCtx, Question};
use crate::execution::worktrees::{self, Integration};
use crate::slot::AgentSlot;
use crate::tools::{AgentId, RepoMerge, Role, ToolError, ToolErrorCode};

use super::called;

/// Who merges.
pub(crate) struct Asker<'a> {
    pub agent: &'a AgentId,
    pub step: &'a StepId,
    /// Given back while the human chooses.
    pub slot: Option<&'a AgentSlot>,
    /// HoneyPot merges, since nobody leads: every conflict is for the human.
    pub alone: bool,
}

/// What a merge gave, and what is left to do.
pub(crate) struct Merged {
    pub done: Integration,
    /// For the agent, when it is not over.
    pub advice: Option<String>,
}

fn internal(e: impl std::fmt::Display) -> ToolError {
    ToolError::new(ToolErrorCode::Internal, e.to_string())
}

/// Merges the worktree `name` into the files of the asker. Where Git stops, the supervisor of a
/// team started from a plan first unites the versions itself; the human chooses when it asks for
/// it, or when it comes back with the same conflict.
pub(crate) async fn integrate(
    ctx: &Arc<ExecutionCtx>,
    asker: &Asker<'_>,
    name: &str,
    ask_human: bool,
) -> Result<Merged, ToolError> {
    let leads = ctx
        .with_agent(asker.agent, |e| {
            e.crew.planned && e.info.role == Role::Supervisor
        })
        .unwrap_or_default();
    loop {
        let done = worktrees::integrate(ctx, asker.agent, name, asker.alone).await?;
        if done.integrated {
            return Ok(Merged { done, advice: None });
        }
        let by_hand = format!(
            "In each repository in conflict, run `git merge {}`, resolve the conflicts, commit, \
             then call `integrate_worktree` again.",
            done.branch
        );
        if !asker.alone && !ask_human {
            if !leads {
                let advice = Some(by_hand);
                return Ok(Merged { done, advice });
            }
            if ctx.merge_stopped(name) == 1 {
                let advice = Some(format!(
                    "{by_hand} When you cannot tell which version is right, call it again with \
                     `ask_human: true`: the human chooses."
                ));
                return Ok(Merged { done, advice });
            }
        }
        let mut said = Vec::new();
        let mut spoke = false;
        for (repo, merge) in &done.repos {
            let RepoMerge::Conflict { files } = merge else {
                continue;
            };
            let commits = commits(ctx, asker, repo, &done.branch).await?;
            for file in files {
                let (versions, choice) = decide(ctx, asker, name, repo, file, &commits).await?;
                let [left, right] = names(ctx, &versions);
                let what = match choice {
                    VersionChoice::Left => format!("keep {}", side(left)),
                    VersionChoice::Right => format!("keep {}", side(right)),
                    VersionChoice::United { .. } => "the human united it already".to_owned(),
                    VersionChoice::Say { text } => {
                        spoke = true;
                        format!("\"{text}\"")
                    }
                };
                said.push(format!("- `{file}` ({repo}): {what}"));
            }
        }
        if spoke {
            let advice = Some(format!(
                "The human decided:\n{}\n\n{by_hand} Unite the versions as they said.",
                said.join("\n")
            ));
            return Ok(Merged { done, advice });
        }
    }
}

/// What the two versions are called, never the same way. `None`: the code of the run.
fn names(ctx: &ExecutionCtx, versions: &Versions) -> [Option<String>; 2] {
    let of = |version: &FileVersion| {
        let agent = version.agent.clone()?;
        let name = called(ctx, &AgentId::from(&*agent)).trim().to_owned();
        Some((name, agent))
    };
    let tree = || (versions.worktree.clone(), versions.worktree.clone());
    let right = of(&versions.right).unwrap_or_else(tree);
    // What an agent wrote is merged already, and the same one wrote again.
    let left = of(&versions.left).filter(|(_, agent)| *agent != right.1);
    if left.as_ref().is_none_or(|(name, _)| *name != right.0) {
        return [left.map(|(name, _)| name), Some(right.0)];
    }
    [left, Some(right)].map(|of| of.map(|(name, id)| format!("{name} ({id})")))
}

fn side(name: Option<String>) -> String {
    match name {
        Some(name) => format!("the version of {name}"),
        None => "the version you already have".to_owned(),
    }
}

/// The two commits a merge stopped between, and where they come from.
struct Commits {
    left: String,
    right: String,
    base: Option<String>,
}

async fn commits(
    ctx: &ExecutionCtx,
    asker: &Asker<'_>,
    repo: &str,
    branch: &str,
) -> Result<Commits, ToolError> {
    let into = ctx
        .with_agent(asker.agent, |e| Arc::clone(&e.place.workspace))
        .ok_or_else(|| ToolError::not_found(format!("agent {}", asker.agent)))?;
    let workdir = into.repo(repo)?.workdir.clone();
    let branch = format!("refs/heads/{branch}");
    let read = move || {
        let git = Repo::open(&workdir)?;
        let left = git.head()?.unwrap_or_default();
        let right = git.resolve(&branch)?.unwrap_or_default();
        let base = git.common_commit(&left, &right)?;
        Ok::<_, honeypot_git::GitError>(Commits { left, right, base })
    };
    let read = tokio::task::spawn_blocking(read).await;
    read.map_err(internal)?.map_err(internal)
}

/// Asks the human which version of `path` to keep.
async fn decide(
    ctx: &Arc<ExecutionCtx>,
    asker: &Asker<'_>,
    worktree: &str,
    repo: &str,
    path: &str,
    commits: &Commits,
) -> Result<(Versions, VersionChoice), ToolError> {
    let (left_agent, right_agent) = ctx.authors(worktree, repo, path);
    let versions = Versions {
        request: RequestId::new(),
        repo: repo.to_owned(),
        path: path.to_owned(),
        worktree: worktree.to_owned(),
        left: FileVersion {
            agent: left_agent,
            rev: commits.left.clone(),
        },
        right: FileVersion {
            agent: right_agent,
            rev: commits.right.clone(),
        },
        base: commits.base.clone(),
        alone: asker.alone,
    };
    ctx.append(ExecutionEvent::Team(TeamEvent::VersionsFound(
        versions.clone(),
    )))?;
    let question = Question {
        kind: HumanRequestKind::AskHuman,
        prompt: translate("engine.human.versions", &[("path", path.to_owned())]),
        options: names(ctx, &versions).map(keep_of).to_vec(),
        missing: Vec::new(),
    };
    let request = versions.request.clone();
    let answer = ctx
        .ask_human_about(
            request.clone(),
            asker.step,
            Some(asker.agent),
            question,
            asker.slot,
        )
        .await?;
    let choice = ctx.journal.with_state(|state| {
        let mut found = state.team.versions.iter().rev();
        found
            .find(|v| v.versions.request == request)
            .and_then(|v| v.choice.clone())
    });
    let choice = choice.unwrap_or_else(|| VersionChoice::Say {
        text: crate::mcp::answer_text(&answer),
    });
    Ok((versions, choice))
}

/// The button that keeps a version.
fn keep_of(name: Option<String>) -> String {
    let Some(agent) = name else {
        return translate("engine.human.keep_run", &[]);
    };
    // French: « la version d'Écran », « la version de Service ».
    let vowel = agent
        .chars()
        .next()
        .is_some_and(|c| "aeiouyàâäéèêëîïôöùûüœæ".contains(c.to_lowercase().next().unwrap_or(c)));
    let key = if vowel {
        "engine.human.keep_of_vowel"
    } else {
        "engine.human.keep_of"
    };
    translate(key, &[("agent", agent)])
}

/// What the human chose for the files where the merge of `branch` (the worktree `name`) in
/// `target` stops, as long as neither version changed since.
pub(crate) fn keeps(
    ctx: &ExecutionCtx,
    name: &str,
    repo: &str,
    target: &Repo,
    branch: &str,
) -> Result<BTreeMap<String, Keep>, honeypot_git::GitError> {
    let chosen: Vec<(Versions, Keep)> = ctx.journal.with_state(|state| {
        let of_merge = state.team.versions.iter().filter(|v| {
            v.versions.worktree == name && v.versions.repo == repo && v.choice.is_some()
        });
        of_merge
            .filter_map(|v| {
                let keep = match v.choice.as_ref()? {
                    VersionChoice::Left => Keep::Ours,
                    VersionChoice::Right => Keep::Theirs,
                    VersionChoice::United { blob } => Keep::Blob(blob.clone()),
                    VersionChoice::Say { .. } => return None,
                };
                Some((v.versions.clone(), keep))
            })
            .collect()
    });
    let mut out = BTreeMap::new();
    if chosen.is_empty() {
        return Ok(out);
    }
    let now = (
        target.head()?.unwrap_or_default(),
        target.resolve(branch)?.unwrap_or_default(),
    );
    // What each pair of commits stops at: the files of a merge share theirs.
    let mut stops = BTreeMap::new();
    for (versions, keep) in chosen {
        let seen = (versions.left.rev, versions.right.rev);
        let same = seen == now || {
            for pair in [&seen, &now] {
                if !stops.contains_key(pair) {
                    stops.insert(pair.clone(), target.merge_stops(&pair.0, &pair.1)?);
                }
            }
            sides(target, &stops, &seen, &versions.path)?
                == sides(target, &stops, &now, &versions.path)?
        };
        if same {
            out.insert(versions.path, keep);
        }
    }
    Ok(out)
}

type Pair = (String, String);

/// The two texts of `path` that a merge between `commits` compares. One side may have the file
/// under another name.
fn sides(
    git: &Repo,
    stops: &BTreeMap<Pair, BTreeMap<String, Stages>>,
    commits: &Pair,
    path: &str,
) -> Result<(Option<String>, Option<String>), honeypot_git::GitError> {
    match stops.get(commits).and_then(|s| s.get(path)) {
        Some(stages) => Ok((stages.ours.clone(), stages.theirs.clone())),
        None => Ok((
            git.blob_in(&commits.0, path)?,
            git.blob_in(&commits.1, path)?,
        )),
    }
}

impl ExecutionCtx {
    /// Who wrote what the run already has of a file, and who wrote it in the worktree `name`.
    fn authors(&self, name: &str, repo: &str, path: &str) -> (Option<String>, Option<String>) {
        self.journal.with_state(|state| {
            let tree = |id: &str| state.agents.get(id).and_then(|a| a.worktree.as_deref());
            let merged = |id: &str| {
                let mut trees = state.worktrees.iter();
                tree(id).is_some_and(|t| trees.any(|w| w.name == t && w.integrated))
            };
            let left = state.last_writer(repo, path, merged).map(str::to_owned);
            let right = state
                .last_writer(repo, path, |id| tree(id) == Some(name))
                .map(str::to_owned)
                // A command wrote it: whoever works there.
                .or_else(|| {
                    state
                        .agents
                        .keys()
                        .find(|id| tree(id) == Some(name))
                        .cloned()
                });
            (left, right)
        })
    }

    /// The human answers `request`: when it is about two versions, what they chose goes to the
    /// journal before the answer. `picked`: from the comparison; else it is in the words of the
    /// answer. Refused when it chooses nothing. The caller holds the pending requests: of two
    /// answers, the second finds the request gone.
    pub(crate) fn note_version(
        &self,
        request: &RequestId,
        answer: &HumanAnswer,
        picked: Option<VersionChoice>,
    ) -> Result<(), EngineError> {
        let known = self.journal.with_state(|state| {
            let mut found = state.team.versions.iter().rev();
            let known = found.find(|v| v.versions.request == *request)?;
            let options = match state.pending.get(request).map(|p| &p.kind) {
                Some(PendingKind::Human { options, .. }) => options.clone(),
                _ => Vec::new(),
            };
            Some((known.versions.alone, options, known.choice.clone()))
        });
        let Some((alone, options, noted)) = known else {
            return match picked {
                Some(_) => Err(EngineError::UnknownRequest(request.clone())),
                None => Ok(()),
            };
        };
        let choice = match picked {
            Some(VersionChoice::Say { .. }) if alone => {
                return Err(EngineError::Invalid(
                    "no agent works any more: choose one of the two versions".to_owned(),
                ));
            }
            Some(choice) => choice,
            None => read_choice(alone, &options, answer)?,
        };
        // Noted already: the answer itself could not be written.
        if noted.as_ref() == Some(&choice) {
            return Ok(());
        }
        self.append(ExecutionEvent::Team(TeamEvent::VersionChosen {
            request: request.clone(),
            choice,
        }))
    }
}

/// What an answer in words chooses.
fn read_choice(
    alone: bool,
    options: &[String],
    answer: &HumanAnswer,
) -> Result<VersionChoice, EngineError> {
    let refused = || EngineError::Invalid("choose one of the two versions of the file".to_owned());
    let HumanAnswer::Reply { text } = answer else {
        return Err(refused());
    };
    let text = text.trim();
    match options.iter().position(|o| o.trim() == text) {
        Some(0) => Ok(VersionChoice::Left),
        Some(_) => Ok(VersionChoice::Right),
        None if alone || text.is_empty() => Err(refused()),
        None => Ok(VersionChoice::Say {
            text: text.to_owned(),
        }),
    }
}
