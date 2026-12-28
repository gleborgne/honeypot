//! The code of the points (spec §8 "Reviewing the result"): a snapshot when an agent starts one
//! and when it finishes it.
//!
//! The agent that says it does not wait: the snapshots are taken in the background, one at a time
//! for the run, in the order they were asked. What looks at the code as a whole (a gate, a
//! checkpoint, the end of the run) waits for those already asked, so that nothing that comes
//! after enters the code of a point.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use honeypot_core::{ExecutionEvent, PointEdge, PointMark, RepoMark};
use honeypot_workspace::lost::Traces;
use honeypot_workspace::marks::{self, Place};
use honeypot_workspace::point_marks::{forget_old_rounds, keep, point_checkpoint};
use tokio::sync::watch;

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

/// The snapshots asked for and not taken yet.
#[derive(Default)]
pub(crate) struct PointQueue {
    asked: Mutex<VecDeque<Asked>>,
    /// Somebody takes them out, one after the other. Only changes under the lock of `asked`.
    at_work: watch::Sender<bool>,
}

impl PointQueue {
    /// Waits until nothing is left to take. `false`: it takes too long.
    async fn settled(&self) -> bool {
        let mut at_work = self.at_work.subscribe();
        let idle = at_work.wait_for(|at_work| !at_work);
        tokio::time::timeout(LONGEST_WAIT, idle).await.is_ok()
    }
}

impl ExecutionCtx {
    /// `agent` starts a point or finished it. Returns at once.
    pub fn ask_point_mark(self: &Arc<Self>, agent: &str, point: u64, round: u32, edge: PointEdge) {
        let mut queue = lock(&self.point_queue.asked);
        queue.push_back(Asked {
            agent: agent.to_owned(),
            point,
            round,
            edge,
        });
        if *self.point_queue.at_work.borrow() {
            return;
        }
        let ctx = Arc::clone(self);
        let worker = std::thread::Builder::new()
            .name("point-marks".to_owned())
            .spawn(move || ctx.take_point_marks());
        match worker {
            Ok(_) => {
                self.point_queue.at_work.send_replace(true);
            }
            // The points stay without code: the review says so.
            Err(e) => {
                queue.clear();
                tracing::warn!(execution = %self.id, error = %e, "no thread for the code of the points");
            }
        }
    }

    fn take_point_marks(&self) {
        loop {
            let asked = {
                let mut queue = lock(&self.point_queue.asked);
                let Some(asked) = queue.pop_front() else {
                    self.point_queue.at_work.send_replace(false);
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
    pub async fn settle_point_marks(&self) {
        if !self.point_queue.settled().await {
            tracing::warn!(execution = %self.id, "the code of a point takes too long");
        }
    }

    fn mark_point(&self, asked: &Asked) -> Result<(), EngineError> {
        let (point, round) = (asked.point, asked.round);
        let known = self
            .journal
            .with_state(|state| state.point_marks.span(point, round).cloned());
        let started = known.as_ref().and_then(|span| span.start.as_ref());
        let works_in = self.with_agent(&AgentId::from(asked.agent.as_str()), |e| {
            e.place.worktree.clone()
        });
        if let Some(span) = &known
            && asked.edge == PointEdge::Start
        {
            // It goes on somewhere else: said, for its end to know. The first start stays.
            if let Some(worktree) = works_in.filter(|worktree| *worktree != span.worktree) {
                self.append(ExecutionEvent::PointMarked(PointMark {
                    point,
                    round,
                    edge: PointEdge::Start,
                    worktree,
                    repos: Vec::new(),
                    from: Vec::new(),
                    mixed_with: Vec::new(),
                }))?;
            }
            return Ok(());
        }
        // It ends where it started, whoever says that it is done.
        let worktree = match &known {
            Some(span) => span.worktree.clone(),
            None => works_in.clone().flatten(),
        };
        // Never the code of another folder: without the work itself, there is nothing to show.
        let whole = known.as_ref().is_none_or(|span| {
            let also = works_in.flatten();
            let is_whole = |state: &honeypot_core::ExecutionState| {
                state.point_marks.is_whole(span, also.as_deref())
            };
            self.journal.with_state(is_whole)
        });
        let name = point_checkpoint(point, round, asked.edge);
        // The folder may be gone, or Git not answer: the point ends all the same, without code.
        let taken = match whole {
            true => self.places_of(worktree.as_deref()),
            false => Err(EngineError::Invalid("done in another folder".to_owned())),
        }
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
        // The run may have left the memory: whoever opens its journal then shares it.
        self.append(ExecutionEvent::PointMarked(mark))?;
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
            return Ok(self.places());
        };
        let place = self
            .named_place(name)
            .map_err(|e| EngineError::Invalid(e.message))?;
        Ok(place.workspace.places(Traces {
            execution: self.id.as_str(),
            marks: &[],
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// On one thread: a wait that blocks it would never see the end of the snapshots.
    #[tokio::test]
    async fn what_waits_for_the_snapshots_leaves_the_others_work() {
        let queue = PointQueue::default();
        assert!(queue.settled().await);
        queue.at_work.send_replace(true);
        let (settled, ()) = tokio::join!(queue.settled(), async {
            queue.at_work.send_replace(false);
        });
        assert!(settled);
    }
}
