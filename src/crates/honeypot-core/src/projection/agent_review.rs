//! The review by an agent in the state of a task.

use jiff::Timestamp;

use super::TaskRecord;
use crate::agent_review::{AgentReview, AgentReviewState, HandledRemark, PastReview};
use crate::event::{AgentReviewChange, AgentReviewEvent, ReviewStarted};
use crate::{ExecutionId, KanbanColumn};

impl TaskRecord {
    /// The column of the task, knowing the one its runs give it.
    pub fn column_with_review(&self, runs: KanbanColumn) -> KanbanColumn {
        let review = self.agent_review.as_ref();
        review.map_or(runs, |review| review.column(runs))
    }

    /// Whether `run` is a review by an agent: it is not among [`TaskRecord::executions`].
    pub fn is_review(&self, run: &ExecutionId) -> bool {
        self.agent_reviews.iter().any(|past| past.execution == *run)
    }

    pub(super) fn agent_review_changed(&mut self, at: Timestamp, event: &AgentReviewEvent) {
        let run = &event.execution;
        match &event.change {
            AgentReviewChange::Asked => self.agent_review_asked = Some(run.clone()),
            AgentReviewChange::Started(started) => self.agent_review_started(at, run, started),
            change => self.agent_review_went_on(at, run, change),
        }
    }

    fn agent_review_started(&mut self, at: Timestamp, run: &ExecutionId, started: &ReviewStarted) {
        // Any review uses up the one asked at the launch: never two in a row.
        self.agent_review_asked = None;
        self.agent_reviews.push(PastReview {
            execution: run.clone(),
            project: started.project.clone(),
            harness: started.agent.harness,
            model: started.agent.model.clone(),
            tokens: None,
        });
        self.agent_review = Some(AgentReview {
            execution: run.clone(),
            project: started.project.clone(),
            reviewed: started.reviewed.clone(),
            request: started.request.clone(),
            state: AgentReviewState::Running,
            scope: started.scope,
            started_at: at,
            ended_at: None,
            agent: started.agent.clone(),
            fallback: started.fallback.clone(),
            automatic: started.automatic,
            opinion: None,
            summary: None,
            criteria: Vec::new(),
            remarks: Vec::new(),
            handled: Vec::new(),
        });
        self.updated_at = at;
    }

    fn agent_review_went_on(
        &mut self,
        at: Timestamp,
        run: &ExecutionId,
        change: &AgentReviewChange,
    ) {
        let current = self.agent_review.as_mut();
        let Some(review) = current.filter(|r| r.execution == *run) else {
            return;
        };
        if let AgentReviewChange::Handled { remarks } = change {
            for remark in remarks {
                review.handled.retain(|h| h.id != remark.id);
                review.handled.push(HandledRemark {
                    id: remark.id,
                    at,
                    outcome: remark.outcome.clone(),
                });
            }
            return;
        }
        // The first end counts: a review the human stopped does not come back.
        if !review.is_running() {
            return;
        }
        review.ended_at = Some(at);
        match change {
            AgentReviewChange::Done(done) => {
                review.state = AgentReviewState::Done;
                review.opinion = Some(done.opinion);
                review.summary.clone_from(&done.summary);
                review.criteria.clone_from(&done.criteria);
                review.remarks.clone_from(&done.remarks);
                review.remarks.sort_by_key(|r| (r.severity, r.id));
                let mut past = self.agent_reviews.iter_mut();
                if let Some(past) = past.rfind(|p| p.execution == *run) {
                    past.tokens = done.tokens;
                }
            }
            AgentReviewChange::Failed { reason } => {
                review.state = AgentReviewState::Failed {
                    reason: reason.clone(),
                };
            }
            _ => review.state = AgentReviewState::Stopped,
        }
        self.updated_at = at;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent_review::{Remark, RemarkOutcome, RemarkSeverity, ReviewOpinion, ReviewScope};
    use crate::event::{DecidedRemark, ReviewDone, TaskEvent};
    use crate::projection::{Projection, TaskState, test_util::envelopes};
    use crate::roles::RoleModel;
    use crate::{HarnessKind, TokenUsage};

    fn change(run: &str, change: AgentReviewChange) -> TaskEvent {
        TaskEvent::AgentReview(AgentReviewEvent {
            execution: run.into(),
            change,
        })
    }

    fn started(run: &str) -> TaskEvent {
        let started = ReviewStarted {
            project: "web".into(),
            reviewed: "work".into(),
            request: None,
            scope: ReviewScope::All,
            agent: RoleModel {
                harness: HarnessKind::Claude,
                model: Some("opus".into()),
                effort: None,
            },
            fallback: None,
            automatic: false,
        };
        change(run, AgentReviewChange::Started(Box::new(started)))
    }

    fn done(run: &str) -> TaskEvent {
        let remark = |id, severity| Remark {
            id,
            severity,
            title: format!("remark {id}"),
            text: String::new(),
            place: None,
            criterion: None,
            point: None,
        };
        let done = ReviewDone {
            opinion: ReviewOpinion::ChangesRequested,
            summary: None,
            remarks: vec![
                remark(1, RemarkSeverity::Light),
                remark(2, RemarkSeverity::Grave),
            ],
            criteria: Vec::new(),
            tokens: Some(TokenUsage {
                input_tokens: 10,
                output_tokens: 1,
                cached_input_tokens: None,
            }),
        };
        change(run, AgentReviewChange::Done(Box::new(done)))
    }

    fn read(more: Vec<TaskEvent>) -> TaskRecord {
        let mut events = vec![TaskEvent::TaskCreated {
            task: "t".into(),
            title: "Search".into(),
            projects: vec!["web".into()],
            groups: vec![],
            description: String::new(),
            success_criteria: vec![],
            ticket_url: None,
            external_content: false,
        }];
        events.extend(more);
        TaskState::replay(&envelopes(events)).record.unwrap()
    }

    #[test]
    fn a_review_moves_the_task_and_its_remarks_are_counted_once() {
        use KanbanColumn as C;
        let record = read(vec![started("r1")]);
        assert_eq!(record.column_with_review(C::ToReview), C::InProgress);
        assert_eq!(
            record.column_with_review(C::WaitingAnswer),
            C::WaitingAnswer
        );
        let record = read(vec![started("r1"), done("r1")]);
        assert_eq!(record.column_with_review(C::Done), C::ToReview);
        let review = record.agent_review.as_ref().unwrap();
        // The gravest first, with the number the reviewer gave.
        let ids: Vec<u32> = review.remarks.iter().map(|r| r.id).collect();
        assert_eq!(ids, [2, 1]);

        let decided = |id, outcome| DecidedRemark { id, outcome };
        let handled = AgentReviewChange::Handled {
            remarks: vec![
                decided(1, RemarkOutcome::Dismissed { reason: None }),
                decided(2, RemarkOutcome::Point { point: 7 }),
            ],
        };
        let record = read(vec![started("r1"), done("r1"), change("r1", handled)]);
        assert_eq!(record.column_with_review(C::Done), C::Done);
        let review = record.agent_review.as_ref().unwrap();
        assert_eq!(review.open_remarks().count(), 0);
        assert_eq!(record.agent_reviews[0].tokens.unwrap().input_tokens, 10);
    }

    #[test]
    fn a_stopped_review_stays_stopped_and_an_old_one_says_nothing_of_the_new() {
        let record = read(vec![
            started("r1"),
            change("r1", AgentReviewChange::Stopped),
            done("r1"),
        ]);
        let review = record.agent_review.unwrap();
        assert_eq!(review.state, AgentReviewState::Stopped);
        assert!(review.remarks.is_empty());

        let record = read(vec![started("r1"), started("r2"), done("r1")]);
        assert!(record.agent_review.unwrap().is_running());
        assert_eq!(record.agent_reviews.len(), 2);
    }

    #[test]
    fn the_review_asked_at_the_launch_starts_once() {
        let asked = || change("work", AgentReviewChange::Asked);
        assert_eq!(read(vec![asked()]).agent_review_asked, Some("work".into()));
        assert_eq!(read(vec![asked(), started("r1")]).agent_review_asked, None);
    }
}
