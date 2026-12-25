//! The code of the points (spec §8 "Reviewing the result"): a snapshot when an agent starts one
//! and when it finishes it.
//!
//! The agent that says it does not wait: the snapshots are taken in the background, one at a time
//! for the run, in the order they were asked. What looks at the code as a whole (a gate, a
//! checkpoint, the end of the run) waits for those already asked, so that nothing that comes
//! after enters the code of a point.

use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use honeypot_core::{ExecutionEvent, PointEdge, PointMark, RepoMark};
use honeypot_workspace::marks::{self, Place};
use honeypot_workspace::point_marks::{forget_old_rounds, keep, point_checkpoint};

use crate::error::EngineError;
use crate::sync::lock;
use crate::tools::AgentId;

use super::ExecutionCtx;

/// A repository that does not answer never holds a gate for longer.
const LONGEST_WAIT: Duration = Duration::from_secs(30);

/// A snapshot to take.
#[derive(Debug)]
struct Asked {
    /// Running id of the agent.
    agent: String,
    point: u64,
    round: u32,
    edge: PointEdge,
}

#[derive(Default)]
struct Queue {
    asked: VecDeque<Asked>,
    /// Somebody takes them out, one after the other.
    at_work: bool,
}

/// The snapshots asked for and not taken yet.
#[derive(Default)]
pub(crate) struct PointQueue {
    queue: Mutex<Queue>,
    idle: Condvar,
}

impl ExecutionCtx {
    /// `agent` starts a point or finished it. Returns at once.
    pub fn ask_point_mark(self: &Arc<Self>, agent: &str, point: u64, round: u32, edge: PointEdge) {
        let mut queue = lock(&self.point_queue.queue);
        queue.asked.push_back(Asked {
            agent: agent.to_owned(),
            point,
            round,
            edge,
        });
        if queue.at_work {
            return;
        }
        let ctx = Arc::clone(self);
        let worker = std::thread::Builder::new()
            .name("point-marks".to_owned())
            .spawn(move || ctx.take_point_marks());
        match worker {
            Ok(_) => queue.at_work = true,
            // The points stay without code: the review says so.
            Err(e) => {
                queue.asked.clear();
                tracing::warn!(execution = %self.id, error = %e, "no thread for the code of the points");
            }
        }
    }

    fn take_point_marks(&self) {
        loop {
            let asked = {
                let mut queue = lock(&self.point_queue.queue);
                let Some(asked) = queue.asked.pop_front() else {
                    queue.at_work = false;
                    self.point_queue.idle.notify_all();
                    return;
                };
                asked
            };
            if let Err(e) = self.mark_point(&asked) {
                tracing::warn!(execution = %self.id, ?asked, error = %e, "the code of a point");
            }
        }
    }

    /// Waits until the snapshots already asked for are taken.
    pub fn settle_point_marks(&self) {
        let queue = lock(&self.point_queue.queue);
        let waited = self
            .point_queue
            .idle
            .wait_timeout_while(queue, LONGEST_WAIT, |queue| queue.at_work);
        if waited.is_ok_and(|(_, timeout)| timeout.timed_out()) {
            tracing::warn!(execution = %self.id, "the code of a point takes too long");
        }
    }

    fn mark_point(&self, asked: &Asked) -> Result<(), EngineError> {
        let (point, round) = (asked.point, asked.round);
        let known = self
            .journal
            .with_state(|state| state.point_marks.span(point, round).cloned());
        let started = known.as_ref().and_then(|span| span.start.as_ref());
        if asked.edge == PointEdge::Start && known.is_some() {
            return Ok(());
        }
        // It ends where it started, whoever says that it is done.
        let worktree = match &known {
            Some(span) => span.worktree.clone(),
            None => self
                .with_agent(&AgentId::from(asked.agent.as_str()), |e| {
                    e.place.worktree.clone()
                })
                .flatten(),
        };
        let name = point_checkpoint(point, round, asked.edge);
        // The folder may be gone, or Git not answer: the point ends all the same, without code.
        let taken = self
            .places_of(worktree.as_deref())
            .and_then(|places| Ok((marks::mark(&places, self.id.as_str(), &name)?, places)));
        let (repos, places) = taken.unwrap_or_else(|e| {
            tracing::warn!(execution = %self.id, point, error = %e, "the code of a point is lost");
            (Vec::new(), Vec::new())
        });
        let mut mark = PointMark {
            point,
            round,
            edge: asked.edge,
            repos,
            from: Vec::new(),
            mixed_with: Vec::new(),
            worktree,
        };
        if asked.edge == PointEdge::End {
            let since = match started {
                Some(start) => start.seq,
                None => {
                    let (seq, from) = self.last_mark(mark.worktree.as_deref());
                    let start = point_checkpoint(point, round, PointEdge::Start);
                    mark.from = keep(&places, self.id.as_str(), &from, &start)?;
                    seq
                }
            };
            mark.mixed_with = self.journal.with_state(|state| {
                let marks = &state.point_marks;
                marks.since(point, mark.worktree.as_deref(), since)
            });
        }
        self.append_while_here(ExecutionEvent::PointMarked(mark))?;
        forget_old_rounds(&places, self.id.as_str(), point, round)?;
        Ok(())
    }

    /// The last snapshot of a folder; the commit a worktree was made from when there is none.
    fn last_mark(&self, worktree: Option<&str>) -> (u64, Vec<RepoMark>) {
        self.journal.with_state(|state| {
            if let Some(last) = state.point_marks.last(worktree) {
                return (last.seq, last.repos.clone());
            }
            let record = state
                .worktrees
                .iter()
                .find(|w| Some(w.name.as_str()) == worktree);
            let repos = record.into_iter().flat_map(|w| &w.repos);
            let from = repos.map(|repo| RepoMark {
                repo: repo.name.clone(),
                git_ref: repo.base.clone(),
                head: Some(repo.base.clone()),
                branch: Some(repo.branch.clone()),
            });
            (0, from.collect())
        })
    }

    fn places_of(&self, worktree: Option<&str>) -> Result<Vec<Place>, EngineError> {
        let Some(name) = worktree else {
            return Ok(self.workspace.places());
        };
        let place = self
            .named_place(name)
            .map_err(|e| EngineError::Invalid(e.message))?;
        Ok(place.workspace.places())
    }

    /// Writes in the journal unless the run left the memory: another one may write in it then.
    fn append_while_here(&self, event: ExecutionEvent) -> Result<(), EngineError> {
        let executions = lock(&self.services.executions);
        let here = executions
            .get(&self.id)
            .is_some_and(|ctx| std::ptr::eq(Arc::as_ptr(ctx), self));
        if here {
            self.append(event)?;
        }
        Ok(())
    }
}
