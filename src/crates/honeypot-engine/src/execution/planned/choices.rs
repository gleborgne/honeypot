//! An agent of the team failed: the human decides, the others go on.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use honeypot_core::{ExecutionEvent, HumanAnswer, HumanRequestKind, TeamChoice, TeamEvent};
use honeypot_i18n::translate;

use crate::error::EngineError;
use crate::mailbox::Mailbox;
use crate::tools::{AgentId, AgentStatus};

use crate::execution::agent::{AgentOutcome, AgentRun, PARENT_ENDED, Reminder, run_with_fallback};
use crate::execution::ctx::{ExecutionCtx, Question};
use crate::execution::restart::Restart;

use super::{alone, called};

/// How the work of the supervisor ended.
pub(crate) enum Led {
    /// It called `complete_step`.
    ByItself,
    /// It failed, and HoneyPot united the work of the others.
    Alone,
    /// The human wants none of it.
    Aborted(String),
}

/// Runs an agent created by another one to its end. One of the plan that fails waits for what
/// the human decides: it goes on, or its failure is told to its supervisor.
pub(crate) async fn play_seat(
    ctx: &Arc<ExecutionCtx>,
    run: &mut AgentRun,
) -> Result<AgentOutcome, EngineError> {
    let supervisor = ctx
        .with_agent(&run.id, |e| {
            let seat = e.crew.planned && e.depth == 1;
            e.info.parent.clone().filter(|_| seat)
        })
        .flatten();
    let Some(supervisor) = supervisor else {
        return run_with_fallback(ctx, run, None).await;
    };
    loop {
        let (reason, decided) = match left_down(run) {
            Some(down) => down,
            None => match run_with_fallback(ctx, run, None).await {
                Ok(AgentOutcome::Failed(reason)) => (reason, None),
                Err(e) => (e.to_string(), None),
                done => return done,
            },
        };
        ctx.stop_descendants(&run.id, PARENT_ENDED).await;
        ctx.release_all_claims(&run.id);
        let choice = match decided {
            Some(choice) => choice,
            None => match ask(ctx, run, &reason, false).await {
                Ok(answer) => {
                    let led = !ctx
                        .journal
                        .with_state(|state| state.team.is_out(supervisor.as_str()));
                    let choice = match answer {
                        HumanAnswer::Retry => TeamChoice::Restart,
                        HumanAnswer::Reply { .. } if led => TeamChoice::LetSupervisor,
                        _ => TeamChoice::WithoutIt,
                    };
                    chosen(ctx, &run.id, choice)?;
                    choice
                }
                // Nobody will answer: the run stops, or the supervisor stopped it.
                Err(_) => return Ok(AgentOutcome::Failed(reason)),
            },
        };
        let told = match choice {
            TeamChoice::Restart => {
                again(ctx, run, &reason, String::new());
                continue;
            }
            TeamChoice::LetSupervisor => format!(
                "{reason}\n\nThe human leaves it to you: take over what it had left, or create \
                 another agent for it with `worktree: <its worktree>`."
            ),
            TeamChoice::WithoutIt => format!(
                "{reason}\n\nThe human decided to go on without it: what it had left will not be \
                 done. Do not do it, and do not merge its worktree."
            ),
        };
        return Ok(AgentOutcome::Failed(told));
    }
}

/// Runs the supervisor of the team to the end of the step. When it fails its agents go on, and
/// the human decides: it starts again, or HoneyPot unites the work without it.
pub(crate) async fn lead(ctx: &Arc<ExecutionCtx>, run: &mut AgentRun) -> Result<Led, EngineError> {
    loop {
        let (reason, decided) = match left_down(run) {
            Some(down) => down,
            None => match run_with_fallback(ctx, run, None).await {
                Ok(AgentOutcome::Completed(_)) if run.team.is_completed() => {
                    return Ok(Led::ByItself);
                }
                Ok(AgentOutcome::Completed(_)) => {
                    (translate("engine.team.not_completed", &[]), None)
                }
                Ok(AgentOutcome::Failed(reason)) => (reason, None),
                Err(e) => (e.to_string(), None),
            },
        };
        ctx.release_all_claims(&run.id);
        let choice = match decided {
            Some(choice) => choice,
            None => match ask(ctx, run, &reason, true).await? {
                HumanAnswer::Retry => {
                    chosen(ctx, &run.id, TeamChoice::Restart)?;
                    TeamChoice::Restart
                }
                HumanAnswer::Abort | HumanAnswer::Reject { .. } => {
                    return Ok(Led::Aborted(reason));
                }
                _ => {
                    chosen(ctx, &run.id, TeamChoice::WithoutIt)?;
                    TeamChoice::WithoutIt
                }
            },
        };
        if choice != TeamChoice::Restart {
            alone::unite(ctx, run).await?;
            return Ok(Led::Alone);
        }
        let agents = where_they_stand(ctx, run);
        again(ctx, run, &reason, agents);
    }
}

/// It had failed before the service restarted.
fn left_down(run: &mut AgentRun) -> Option<(String, Option<TeamChoice>)> {
    let restart = run.restart.as_mut()?;
    restart.down.take()
}

async fn ask(
    ctx: &ExecutionCtx,
    run: &AgentRun,
    reason: &str,
    leads: bool,
) -> Result<HumanAnswer, EngineError> {
    let known = ctx
        .journal
        .with_state(|state| state.team.is_down(run.id.as_str()));
    if !known {
        ctx.append(ExecutionEvent::Team(TeamEvent::Down {
            agent: run.id.to_string(),
            reason: reason.to_owned(),
        }))?;
    }
    ctx.set_agent_status(&run.id, AgentStatus::WaitingMessage);
    let key = if leads {
        "engine.human.supervisor_failed"
    } else {
        "engine.human.agent_failed"
    };
    let words = [
        ("agent", called(ctx, &run.id)),
        ("reason", reason.to_owned()),
    ];
    let question = Question {
        kind: HumanRequestKind::StepFailure,
        prompt: translate(key, &words),
        options: Vec::new(),
        missing: Vec::new(),
    };
    ctx.ask_human_as(&run.step, Some(&run.id), question, None)
        .await
}

fn chosen(ctx: &ExecutionCtx, agent: &AgentId, choice: TeamChoice) -> Result<(), EngineError> {
    ctx.append(ExecutionEvent::Team(TeamEvent::Chosen {
        agent: agent.to_string(),
        choice,
    }))
}

/// Puts the agent back to work where it stopped.
fn again(ctx: &ExecutionCtx, run: &mut AgentRun, reason: &str, facts: String) {
    // What it never read is lost with its process: it gets its instructions again.
    let heard = run.heard.swap(false, Ordering::SeqCst);
    let (session, account) = match run.restart.take() {
        // It has not run since the service restarted.
        Some(left) => (left.session, left.account),
        None => {
            let (session, account) = run.trace.last_session();
            (session.filter(|_| heard), account)
        }
    };
    run.reminder = Reminder::default();
    run.team.reopen();
    let id = run.id.to_string();
    ctx.with_agent(&run.id, |e| e.inbox = Arc::new(Mailbox::new(id)));
    run.restart = Some(Restart {
        session,
        account,
        facts,
        asleep: false,
        waiting: false,
        heard: true,
        unanswered: None,
        messages: Vec::new(),
        down: None,
        again: Some(format!(
            "You had stopped ({reason}). The human asks you to go on. The files are as you left \
             them, and what you were doing may be half done: check before you do it again."
        )),
    });
}

/// The agents of the supervisor, for one that starts again.
fn where_they_stand(ctx: &ExecutionCtx, run: &AgentRun) -> String {
    let mut out = String::new();
    for agent in ctx.agents() {
        if agent.parent.as_ref() != Some(&run.id) {
            continue;
        }
        let state = match agent.status {
            AgentStatus::Succeeded => "finished; `read_result` gives its report",
            AgentStatus::Failed => "failed; `read_result` says why",
            _ => "still at work",
        };
        if out.is_empty() {
            out.push_str("\nYour agents:\n\n");
        }
        let label = agent.label.map(|l| format!(" ({l})")).unwrap_or_default();
        let tree = agent.worktree.map(|w| format!(", worktree `{w}`"));
        out.push_str(&format!(
            "- {}{label}{}: {state}\n",
            agent.id,
            tree.unwrap_or_default()
        ));
    }
    out
}
