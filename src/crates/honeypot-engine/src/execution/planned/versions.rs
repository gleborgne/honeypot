//! Two versions of a file that Git cannot unite: the supervisor unites them, or the human
//! chooses. A choice is in the journal, so the merge that follows it needs nobody.

use std::collections::BTreeMap;
use std::sync::Arc;

use honeypot_core::projection::PendingKind;
use honeypot_core::{
    ExecutionEvent, FileVersion, HumanAnswer, HumanRequestKind, RequestId, StepId, TeamEvent,
    VersionChoice, Versions,
};
use honeypot_git::{Keep, Repo};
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
            for file in files {
                let (versions, choice) = decide(ctx, asker, name, repo, file, &done.branch).await?;
                let what = match choice {
                    VersionChoice::Left => format!("keep {}", side(ctx, &versions.left)),
                    VersionChoice::Right => format!("keep {}", side(ctx, &versions.right)),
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

fn side(ctx: &ExecutionCtx, version: &FileVersion) -> String {
    match &version.agent {
        Some(agent) => format!("the version of {}", called(ctx, &AgentId::from(&**agent))),
        None => "the version you already have".to_owned(),
    }
}

/// Asks the human which version of `path` to keep.
async fn decide(
    ctx: &Arc<ExecutionCtx>,
    asker: &Asker<'_>,
    worktree: &str,
    repo: &str,
    path: &str,
    branch: &str,
) -> Result<(Versions, VersionChoice), ToolError> {
    let into = ctx
        .with_agent(asker.agent, |e| Arc::clone(&e.place.workspace))
        .ok_or_else(|| ToolError::not_found(format!("agent {}", asker.agent)))?;
    let git = Repo::open(&into.repo(repo)?.workdir).map_err(internal)?;
    let left = git.head().map_err(internal)?.unwrap_or_default();
    let right = git
        .resolve(&format!("refs/heads/{branch}"))
        .map_err(internal)?
        .unwrap_or_default();
    let base = git.common_commit(&left, &right).map_err(internal)?;
    let (left_agent, right_agent) = ctx.authors(worktree, repo, path);
    let versions = Versions {
        request: RequestId::new(),
        repo: repo.to_owned(),
        path: path.to_owned(),
        worktree: worktree.to_owned(),
        left: FileVersion {
            agent: left_agent,
            rev: left,
        },
        right: FileVersion {
            agent: right_agent,
            rev: right,
        },
        base,
        alone: asker.alone,
    };
    ctx.append(ExecutionEvent::Team(TeamEvent::VersionsFound(
        versions.clone(),
    )))?;
    let question = Question {
        kind: HumanRequestKind::AskHuman,
        prompt: translate("engine.human.versions", &[("path", path.to_owned())]),
        options: vec![keep_of(ctx, &versions.left), keep_of(ctx, &versions.right)],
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
fn keep_of(ctx: &ExecutionCtx, version: &FileVersion) -> String {
    let Some(agent) = &version.agent else {
        return translate("engine.human.keep_run", &[]);
    };
    let agent = called(ctx, &AgentId::from(&**agent));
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
    for (versions, keep) in chosen {
        let path = &versions.path;
        let same = target.file_in("HEAD", path)? == target.file_in(&versions.left.rev, path)?
            && target.file_in(branch, path)? == target.file_in(&versions.right.rev, path)?;
        if same {
            out.insert(versions.path, keep);
        }
    }
    Ok(out)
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
    /// journal before the answer. Refused when it chooses nothing.
    pub(crate) fn note_version(
        &self,
        request: &RequestId,
        answer: &HumanAnswer,
    ) -> Result<(), EngineError> {
        let open = self.journal.with_state(|state| {
            let mut found = state.team.versions.iter().rev();
            let known = found.find(|v| v.versions.request == *request)?;
            if known.choice.is_some() {
                return None;
            }
            let options = match state.pending.get(request).map(|p| &p.kind) {
                Some(PendingKind::Human { options, .. }) => options.clone(),
                _ => Vec::new(),
            };
            Some((known.versions.alone, options))
        });
        let Some((alone, options)) = open else {
            return Ok(());
        };
        let refused =
            || EngineError::Invalid("choose one of the two versions of the file".to_owned());
        let HumanAnswer::Reply { text } = answer else {
            return Err(refused());
        };
        let text = text.trim();
        let choice = match options.iter().position(|o| o == text) {
            Some(0) => VersionChoice::Left,
            Some(_) => VersionChoice::Right,
            None if alone || text.is_empty() => return Err(refused()),
            None => VersionChoice::Say {
                text: text.to_owned(),
            },
        };
        self.version_chosen(request, choice)
    }

    pub(crate) fn version_chosen(
        &self,
        request: &RequestId,
        choice: VersionChoice,
    ) -> Result<(), EngineError> {
        self.append(ExecutionEvent::Team(TeamEvent::VersionChosen {
            request: request.clone(),
            choice,
        }))
    }
}
