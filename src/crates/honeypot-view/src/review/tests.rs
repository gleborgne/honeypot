//! The review of the demo, in the state of each picture, in French and in English.

use std::collections::BTreeMap;

use honeypot_client::board::BoardTask;
use honeypot_client::mock::{MockClient, MockGuide};
use honeypot_client::{
    BoardClient, DecisionBody, GuideClient, Judgement, PointsClient, ReviewCode, ServiceClient,
    VerdictView,
};
use honeypot_core::review_guide::ReviewGuide;
use honeypot_core::{ExecutionId, RequestId, TaskId};
use jiff::Timestamp;

use super::*;
use crate::board::tests::sample::both;

mod asking;
mod code;
mod column;
mod deciding;
mod moving;
mod refusing;
mod request;
mod shown;
mod writing;

/// A review of the demo on the screen.
struct Shown {
    client: MockClient,
    task: TaskId,
    run: ExecutionId,
    request: RequestId,
    card: BoardTask,
    guide: ReviewGuide,
    verdict: Option<VerdictView>,
    documents: BTreeMap<String, u32>,
    code: Option<ReviewCode>,
    narrow: bool,
    writing: Writing,
}

impl Shown {
    fn new(case: MockGuide) -> Self {
        let client = MockClient::new().with_guide(case);
        let inbox = client.inbox().unwrap();
        let asked = inbox.into_iter().find(|d| d.task.as_str() == "t-menu");
        let asked = asked.unwrap();
        let DecisionBody::DiffReview { verdict, .. } = asked.body else {
            panic!("no review");
        };
        let guide = client
            .review_guide(&asked.execution, Some(&asked.id))
            .unwrap();
        let draft = client.review_draft(&asked.task).unwrap();
        Self {
            card: client.board_task(&asked.task).unwrap(),
            writing: Writing::open(&guide, draft),
            client,
            task: asked.task,
            run: asked.execution,
            request: asked.id,
            guide,
            verdict,
            documents: BTreeMap::new(),
            code: None,
            narrow: false,
        }
    }

    fn review(&self) -> Review<'_> {
        Review {
            guide: &self.guide,
            task: &self.card,
            writing: &self.writing,
            code: self.code.as_ref(),
            verdict: self.verdict.as_ref(),
            documents: &self.documents,
            rollback: true,
            narrow: self.narrow,
            now: Timestamp::now(),
        }
    }

    fn both<T>(&self, tell: impl Fn(&Review<'_>) -> T) -> [T; 2] {
        both(|| tell(&self.review()))
    }

    fn select(&mut self, point: u64) {
        self.writing.select(Selected::Request(point));
    }

    /// Reads all of it again, as after an event of the service.
    fn read_again(&mut self) {
        self.writing.asks();
        self.guide = self.client.review_guide(&self.run, None).unwrap();
        self.card = self.client.board_task(&self.task).unwrap();
        self.writing.settle(&self.guide);
    }

    fn judge(&mut self, point: u64, judgement: &Judgement) {
        self.client
            .judge_point(&self.task, point, judgement)
            .unwrap();
        self.writing.judgement_in(point);
        self.read_again();
    }

    fn good(&mut self, point: u64) {
        let judgement = self.writing.good(point, None);
        self.judge(point, &judgement);
    }

    fn redo(&mut self, point: u64, note: &str) {
        self.writing.type_note(point, note);
        let judgement = self.writing.redo(point, None);
        self.judge(point, &judgement);
    }
}
