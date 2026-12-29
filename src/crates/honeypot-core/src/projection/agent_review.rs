//! The review by an agent in the state of a task.

use jiff::Timestamp;

use super::TaskRecord;
use crate::agent_review::{
    AgentReview, AgentReviewState, HandledRemark, PastReview, Remark, ReviewOpinion, ReviewReader,
    ReviewedCriterion,
};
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
        let reader = ReviewReader {
            execution: run.clone(),
            agent: started.agent.clone(),
            state: AgentReviewState::Running,
            opinion: None,
            summary: None,
        };
        self.updated_at = at;
        let current = self.agent_review.as_mut();
        if let Some(first) = &started.beside
            && let Some(review) = current.filter(|r| r.execution == *first && r.is_running())
        {
            review.readers.push(reader);
            review.fallback = review.fallback.take().or(started.fallback.clone());
            return;
        }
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
            readers: vec![reader],
            instructions: started.instructions.clone(),
        });
    }

    fn agent_review_went_on(
        &mut self,
        at: Timestamp,
        run: &ExecutionId,
        change: &AgentReviewChange,
    ) {
        let current = self.agent_review.as_mut();
        let Some(review) = current.filter(|r| r.reader(run).is_some()) else {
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
        if !review.reader_ended(run, change) {
            return;
        }
        if let AgentReviewChange::Done(done) = change {
            let mut past = self.agent_reviews.iter_mut();
            if let Some(past) = past.rfind(|p| p.execution == *run) {
                past.tokens = done.tokens;
            }
        }
        if review.running().is_empty() {
            review.settle(at);
        }
        self.updated_at = at;
    }
}

impl AgentReview {
    /// One reader is over. `false`: it already was.
    fn reader_ended(&mut self, run: &ExecutionId, change: &AgentReviewChange) -> bool {
        let shared = self.is_shared();
        let mut readers = self.readers.iter_mut();
        let Some(reader) = readers.find(|r| r.execution == *run && r.is_running()) else {
            return false;
        };
        match change {
            AgentReviewChange::Done(done) => {
                reader.state = AgentReviewState::Done;
                reader.opinion = Some(done.opinion);
                reader.summary.clone_from(&done.summary);
                self.add_remarks(run, &done.remarks, shared);
                self.add_criteria(&done.criteria);
            }
            AgentReviewChange::Failed { reason } => {
                reader.state = AgentReviewState::Failed {
                    reason: reason.clone(),
                };
            }
            _ => reader.state = AgentReviewState::Stopped,
        }
        true
    }

    /// Each reviewer numbers its remarks from 1: those of the next ones go on after the last.
    fn add_remarks(&mut self, run: &ExecutionId, remarks: &[Remark], shared: bool) {
        let last = self.remarks.iter().map(|r| r.id).max().unwrap_or_default();
        self.remarks.extend(remarks.iter().map(|remark| Remark {
            id: last + remark.id,
            by: shared.then(|| run.clone()),
            ..remark.clone()
        }));
        self.remarks.sort_by_key(|r| (r.severity, r.id));
    }

    /// Met only when every reviewer says so; the notes of those who say no are kept.
    fn add_criteria(&mut self, criteria: &[ReviewedCriterion]) {
        for said in criteria {
            let Some(known) = self.criteria.iter_mut().find(|c| c.id == said.id) else {
                self.criteria.push(said.clone());
                continue;
            };
            match (known.passed, said.passed) {
                (_, true) => {}
                (true, false) => *known = said.clone(),
                (false, false) => {
                    let notes = known.note.iter().chain(&said.note).cloned();
                    let notes: Vec<String> = notes.collect();
                    known.note = (!notes.is_empty()).then(|| notes.join(" "));
                }
            }
        }
    }

    /// Everybody is over: one opinion is enough for a review, and one "no" for a "no".
    fn settle(&mut self, at: Timestamp) {
        self.ended_at = Some(at);
        let opinions: Vec<ReviewOpinion> = self.readers.iter().filter_map(|r| r.opinion).collect();
        if opinions.is_empty() {
            // A failure says more than a stop.
            let failed = |r: &&ReviewReader| matches!(r.state, AgentReviewState::Failed { .. });
            let failed = self.readers.iter().find(failed).map(|r| r.state.clone());
            self.state = failed.unwrap_or(AgentReviewState::Stopped);
            return;
        }
        self.state = AgentReviewState::Done;
        self.opinion = Some(match opinions.contains(&ReviewOpinion::ChangesRequested) {
            true => ReviewOpinion::ChangesRequested,
            false => ReviewOpinion::Approved,
        });
        if !self.is_shared() {
            self.summary = self.readers[0].summary.clone();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent_review::{RemarkOutcome, RemarkSeverity, ReviewFailure, ReviewScope};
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
            beside: None,
            instructions: None,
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
            by: None,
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
    fn beside(run: &str, first: &str) -> TaskEvent {
        let TaskEvent::AgentReview(mut event) = started(run) else {
            unreachable!()
        };
        if let AgentReviewChange::Started(started) = &mut event.change {
            started.beside = Some(first.into());
        }
        TaskEvent::AgentReview(event)
    }

    #[test]
    fn several_reviewers_make_one_review_that_ends_with_the_last() {
        let two = || vec![started("r1"), beside("r2", "r1")];
        let mut events = two();
        events.push(done("r2"));
        let review = read(events.clone()).agent_review.unwrap();
        assert!(review.is_running());
        assert_eq!(review.running(), ["r1".into()]);

        events.push(done("r1"));
        let record = read(events);
        let review = record.agent_review.as_ref().unwrap();
        assert_eq!(review.state, AgentReviewState::Done);
        assert_eq!(review.execution, "r1".into());
        // The numbers never meet, and each remark names its reviewer.
        let ids: Vec<u32> = review.remarks.iter().map(|r| r.id).collect();
        assert_eq!(ids, [2, 4, 1, 3]);
        assert_eq!(review.remark(4).unwrap().by, Some("r1".into()));
        assert_eq!(review.remark(1).unwrap().by, Some("r2".into()));
        assert_eq!(record.agent_reviews.len(), 2);
        assert!(record.agent_reviews.iter().all(|p| p.tokens.is_some()));

        // One opinion is enough; without any, the failure is told.
        let failed = |run: &str| {
            let reason = ReviewFailure::NoVerdict;
            change(run, AgentReviewChange::Failed { reason })
        };
        let mut events = two();
        events.extend([failed("r1"), done("r2")]);
        let review = read(events).agent_review.unwrap();
        assert_eq!(review.state, AgentReviewState::Done);
        let mut events = two();
        events.extend([change("r1", AgentReviewChange::Stopped), failed("r2")]);
        let review = read(events).agent_review.unwrap();
        assert!(matches!(review.state, AgentReviewState::Failed { .. }));
    }
}
