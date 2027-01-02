//! When a turn is over: sleeping until there is news, waking up, the reminder.

use std::sync::Arc;

use honeypot_trace::Cause;
use tokio::time::Instant;

use crate::mailbox::Mailbox;
use crate::scheduler::WaitReason;
use crate::tools::{AgentStatus, Role};
use crate::turns::Outgoing;

use crate::execution::ctx::ExecutionCtx;

use super::AgentRun;

use super::outputs::{bare_output, missing_outputs};

/// The message of the next turn: `news`, what the human wrote meanwhile, or a reminder of
/// what is left to do (once). `None`: the agent is finished.
pub(super) async fn next_turn(
    ctx: &Arc<ExecutionCtx>,
    run: &AgentRun,
    inbox: &Mailbox,
    mut news: Option<String>,
    last_message: &mut Option<String>,
) -> Option<Outgoing> {
    if news.is_some() {
        run.trace.because(Cause::Agents);
    }
    if !inbox.has_messages() && news.is_none() && !run.epilogue && !run.reminder.is_sent() {
        news = reminder_of(ctx, run, last_message.as_deref()).await;
        if news.is_some() {
            run.trace.because(Cause::Reminder);
            run.reminder.sent(last_message.take());
        }
    }
    let next = news
        .map(Outgoing::text)
        .unwrap_or_default()
        .with(inbox.take_next());
    (!next.is_empty()).then_some(next)
}

/// Until the human calls an agent whose turn they stopped.
pub(super) async fn called(ctx: &ExecutionCtx, inbox: &Mailbox) {
    while !inbox.is_called() {
        inbox.news().await;
    }
    ctx.wait_resumed().await;
}

pub(super) enum Sleep {
    /// What to tell it; human messages are in the inbox. `None` and no message: finished.
    News(Option<String>),
    /// It sleeps for so long that its process can stop.
    Long,
}

/// Until the agents it created have all finished, one it needs has failed or one whose result it
/// wants early has ended, or until the human writes to it or another agent expects something
/// from it.
pub(super) async fn nap(ctx: &ExecutionCtx, run: &AgentRun, inbox: &Mailbox) {
    while !run.team.running().is_empty()
        && !run.team.has_failures()
        && !inbox.has_messages()
        && !ctx.has_pressing_mail(&run.id)
    {
        let early = run.team.early_news_at();
        if early.is_some_and(|at| at <= Instant::now()) {
            break;
        }
        let early = async {
            match early {
                Some(at) => tokio::time::sleep_until(at).await,
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            () = inbox.news() => {}
            () = run.team.wake.notified() => {}
            () = early => {}
        }
    }
    ctx.wait_resumed().await;
}

/// The turn is over. An agent is finished when its whole branch is: while agents it created
/// still work, it sleeps (its slot goes to another agent). `can_stop`: its session can be
/// resumed, so its process need not wait with it.
pub(super) async fn sleep_until_news(
    ctx: &ExecutionCtx,
    run: &AgentRun,
    inbox: &Mailbox,
    can_stop: bool,
) -> Sleep {
    if run.team.is_completed() {
        return Sleep::News(None);
    }
    if !run.team.running().is_empty() {
        ctx.set_agent_status(&run.id, AgentStatus::Asleep);
        let limit = ctx.long_wait().filter(|_| can_stop);
        let long = async {
            match limit {
                Some(limit) => tokio::time::sleep(limit).await,
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            () = run.slot.wait(WaitReason::SubAgents, nap(ctx, run, inbox)) => {}
            () = long => return Sleep::Long,
        }
        ctx.set_agent_status(&run.id, AgentStatus::Running);
        return Sleep::News(ctx.wake_prompt(&run.id, &run.team));
    }
    // Results it never asked for, and what other agents expect from it. Mere news does not
    // hold it back.
    let expected = run.team.has_untold() || ctx.has_pressing_mail(&run.id);
    Sleep::News(
        expected
            .then(|| ctx.wake_prompt(&run.id, &run.team))
            .flatten(),
    )
}

/// To an agent that ends without a word: its creator would receive nothing of its work.
const SILENT: &str = "you said nothing to the agent that created you: call `submit_result`, then \
     end with a message that gives what you found or did. If a file could not be written, give its \
     text to `publish_document` (`content`)";

/// What the agent forgot, if anything.
async fn reminder_of(
    ctx: &Arc<ExecutionCtx>,
    run: &AgentRun,
    said: Option<&str>,
) -> Option<String> {
    if ctx.gave_up_on_answer() {
        return None;
    }
    let missing = ctx
        .with_agent(&run.id, |e| e.scope.clone())
        .map(|scope| {
            missing_outputs(&scope, &run.outputs)
                .into_iter()
                .filter(|output| bare_output(&scope, output).is_none())
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let step_open = run.role == Role::Supervisor && !run.team.is_completed();
    let mut loose = crate::execution::worktrees::loose_ends(ctx, &run.id).await;
    let silent = said.is_none_or(|text| text.trim().is_empty());
    if run.role == Role::SubAgent && silent && !ctx.has_handed_back(&run.id) {
        loose.push(SILENT.to_owned());
    }
    ctx.reminder(&run.id, &missing, loose, step_open)
}
