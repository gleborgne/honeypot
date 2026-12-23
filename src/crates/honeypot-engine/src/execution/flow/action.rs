//! The `action` step: commands, checks, notifications, push and pull request.

use std::sync::Arc;

use honeypot_config::model::ActionKind;
use honeypot_config::model::ActionStep;
use honeypot_core::StepId;
use honeypot_i18n::translate;

use crate::actions::{PrRequest, PushRequest, run_shell};
use crate::artifacts::SUMMARY_MD;
use crate::checks::run_locked_check;

use crate::execution::ctx::{ExecutionCtx, Scope};

use super::{StepFail, StepOutcome, StepResult};

// ---------------------------------------------------------------------------
// action
// ---------------------------------------------------------------------------

pub(super) async fn action_step(
    ctx: &Arc<ExecutionCtx>,
    scope: &Scope,
    action: &ActionStep,
    id: &StepId,
) -> StepResult {
    match action.action {
        ActionKind::RunCommand => {
            let command = action
                .command
                .as_deref()
                .ok_or_else(|| StepFail::Failed("run_command needs a command".to_owned()))?;
            let dir = ctx.workspace.dir_for(action.repo.as_deref())?;
            let out = run_shell(command, &dir).await?;
            if let Some(name) = action.output.iter().next() {
                ctx.put_artifact(scope, id, name, out.stdout.as_bytes())?;
            }
            if out.success() {
                Ok(StepOutcome::Done)
            } else {
                Err(StepFail::Failed(format!(
                    "command exited with {:?}: {}",
                    out.exit_code,
                    out.tail()
                )))
            }
        }
        ActionKind::RunChecks => run_checks_step(ctx, scope, action, id).await,
        ActionKind::Notify => {
            let message = action
                .command
                .clone()
                .unwrap_or_else(|| translate("engine.notify.step", &[("step", id.to_string())]));
            ctx.emit(crate::events::EngineEvent::Notification {
                execution: ctx.id.clone(),
                step: id.clone(),
                message,
            });
            Ok(StepOutcome::Done)
        }
        ActionKind::GitPush => {
            for repo in target_repos(ctx, action)? {
                let request = PushRequest {
                    execution: ctx.id.clone(),
                    repo: repo.name.clone(),
                    workdir: repo.workdir.clone(),
                    branch: repo.branch.clone(),
                };
                ctx.services
                    .git_host
                    .push(&request)
                    .await
                    .map_err(|e| StepFail::Failed(format!("git push of {}: {e}", repo.name)))?;
            }
            Ok(StepOutcome::Done)
        }
        ActionKind::CreatePr => {
            let body = if scope.artifacts.exists(SUMMARY_MD) {
                scope.artifacts.read_to_string(SUMMARY_MD)?
            } else {
                ctx.task.description.clone()
            };
            let mut urls = Vec::new();
            for repo in target_repos(ctx, action)? {
                let request = PrRequest {
                    execution: ctx.id.clone(),
                    repo: repo.name.clone(),
                    workdir: repo.workdir.clone(),
                    branch: repo.branch.clone(),
                    title: ctx.task.title.clone(),
                    body: body.clone(),
                };
                let pr = ctx
                    .services
                    .git_host
                    .create_pr(&request)
                    .await
                    .map_err(|e| StepFail::Failed(format!("pull request of {}: {e}", repo.name)))?;
                urls.extend(pr.map(|pr| pr.url));
            }
            if urls.is_empty() {
                return Err(StepFail::Failed(translate(
                    "engine.git_host.nothing_to_propose",
                    &[],
                )));
            }
            if let Some(name) = action.output.iter().next() {
                ctx.put_artifact(scope, id, name, urls.join("\n").as_bytes())?;
            }
            Ok(StepOutcome::Done)
        }
        ActionKind::WaitCi => Err(StepFail::Failed("wait_ci is not supported yet".to_owned())),
    }
}

/// Lines of output kept per check in the `run_checks` report (the tail).
const CHECK_REPORT_LINES: usize = 200;

/// `run_checks`: every declared check of the target repositories (all, or those named by
/// `checks:`), in name order, under the per-repository check lock. All checks run even if
/// one fails; the step then fails and lists the failing ones.
async fn run_checks_step(
    ctx: &Arc<ExecutionCtx>,
    scope: &Scope,
    action: &ActionStep,
    id: &StepId,
) -> StepResult {
    use std::fmt::Write as _;

    let repos = target_repos(ctx, action)?;
    // A named check that no target repository declares is a step failure.
    for name in &action.checks {
        if !repos.iter().any(|r| r.checks.contains_key(name)) {
            return Err(StepFail::Failed(format!(
                "no target repository declares the check {name:?}"
            )));
        }
    }
    let mut report = String::new();
    let mut failed = Vec::new();
    let mut ran = 0usize;
    for repo in &repos {
        // `BTreeMap` iteration is in name order.
        for (name, command) in &repo.checks {
            if !action.checks.is_empty() && !action.checks.contains(name) {
                continue;
            }
            ran += 1;
            let out = run_locked_check(&ctx.services.check_locks, &repo.workdir, command).await?;
            let exit = out
                .exit_code
                .map_or_else(|| "none (killed)".to_owned(), |c| c.to_string());
            let _ = write!(
                report,
                "== repo: {} | check: {name} ==\ncommand: {command}\nexit code: {exit}\n--- output ---\n{}\n\n",
                repo.name,
                out.tail_lines(CHECK_REPORT_LINES)
            );
            if !out.success() {
                failed.push(format!("{}/{name}", repo.name));
            }
        }
    }
    if ran == 0 {
        report.push_str("No checks declared for the target repositories.\n");
    }
    if let Some(name) = action.output.iter().next() {
        ctx.put_artifact(scope, id, name, report.as_bytes())?;
    }
    if failed.is_empty() {
        Ok(StepOutcome::Done)
    } else {
        Err(StepFail::Failed(format!(
            "checks failed: {}",
            failed.join(", ")
        )))
    }
}

fn target_repos(
    ctx: &ExecutionCtx,
    action: &ActionStep,
) -> Result<Vec<crate::workspace::RepoWorkspace>, StepFail> {
    match &action.repo {
        Some(name) => Ok(vec![ctx.workspace.repo(name)?.clone()]),
        None => Ok(ctx.workspace.repos().to_vec()),
    }
}
