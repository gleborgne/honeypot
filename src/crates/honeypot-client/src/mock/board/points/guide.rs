//! The guided review of the demo: one task ([`MockGuide`]) with a review in the state each mockup
//! shows. The states follow the points, so judging one changes what the review shows. What the
//! service refuses is refused here too, for every review of the demo.

use std::cmp::Reverse;

use honeypot_core::projection::PointState;
use honeypot_core::review_guide::{
    CriterionOpinion, PointVerdict, RequestCode, RequestState, RestFile, ReviewCriterion,
    ReviewGuide, ReviewRequest, ReviewRest, SinceAgreed, open_points, points_of, proof,
    request_state,
};
use honeypot_core::{EditedFile, ExecutionStatus, FileClass, OpenChoice, RequestId, StepId};

use super::*;
use crate::mock::sample::{activity, task};
use crate::review_guide::{ApprovedTask, Decided, GuideClient, ReviewDecision};

mod story;

const TASK: &str = "t-menu";
const REQUEST: &str = "req-menu";
const TITLE: &str = "Corriger le menu du téléphone";
/// Seconds since the last batch ended, and since the human answered the review before it.
const ENDED: i64 = 240;
const ANSWERED: i64 = 800;

/// The mockups of the guided review, and what they do not show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MockGuide {
    /// Four requests, one of them found good.
    First,
    /// The request 14 is to do again, with a note.
    Redo,
    /// A message, remarks on the code, a passage of the plan and points kept for the review.
    Corrections,
    /// Three requests found good, one no agent answered: the approval needs a choice.
    Approve,
    /// Two requests changed the same files at the same time.
    Mixed,
    /// No point: the batch and its code only.
    WithoutPoints,
    /// The second review of the same run.
    Again,
    /// The code of a request is no longer kept, and a file was changed by hand.
    Gone,
    /// The reviewing agent asks for changes.
    Changes,
    /// The first draft written is refused.
    Unsaved,
    /// A draft takes a long time to be kept: an answer waits for it.
    Slow,
}

impl MockGuide {
    pub fn of_screen(name: &str) -> Option<Self> {
        Some(match name {
            "review-guide" => Self::First,
            "review-guide-redo" => Self::Redo,
            "review-guide-corrections" => Self::Corrections,
            "review-guide-approve" | "dialog-approve-close-points" => Self::Approve,
            "review-guide-mixed" => Self::Mixed,
            "review-guide-no-points" => Self::WithoutPoints,
            "review-guide-again" => Self::Again,
            "review-guide-gone" => Self::Gone,
            "review-guide-changes" => Self::Changes,
            "review-guide-unsaved" => Self::Unsaved,
            "review-guide-held" => Self::Slow,
            _ => return None,
        })
    }

    /// When the human answered the review before this one.
    fn answered(self) -> Option<Timestamp> {
        (self == Self::Again).then(|| mock_ago(ANSWERED))
    }
}

fn is_story(execution: &ExecutionId) -> bool {
    *execution == exec_id(TASK)
}

/// The dates of the demo have the precision of a second or less: only their order counts.
fn before(at: Timestamp, answered: Option<Timestamp>) -> bool {
    answered.is_some_and(|answered| at <= answered)
}

fn changed(files: Vec<EditedFile>) -> RequestCode {
    RequestCode {
        repo: story::REPO.into(),
        from: Some("demo-from".into()),
        to: Some("demo-to".into()),
        files,
        ..RequestCode::default()
    }
}

fn request(
    case: MockGuide,
    point: &TaskPoint,
    live: impl Fn(&ExecutionId) -> bool,
) -> ReviewRequest {
    let state = honeypot_core::projection::point_state(point, live);
    let answered = case.answered();
    let opinion = point.opinion();
    // The fix of the point 14 touched the file of the point 12, found good before.
    let moved = case == MockGuide::Again
        && point.id == 12
        && state == PointState::Good
        && opinion.is_some_and(|o| before(o.at, answered));
    let since = match moved {
        true => SinceAgreed::Moved,
        false => SinceAgreed::Same,
    };
    let round = point.rounds.last();
    let answer = round.and_then(|round| round.answer.clone());
    let refused = point.rounds.iter().rev().filter_map(|r| r.opinion.as_ref());
    let refused = { refused }.find(|opinion| !opinion.good);
    let repos = match (&answer, case, point.id) {
        (None, ..) => Vec::new(),
        (_, MockGuide::Gone, 14) => vec![RequestCode {
            repo: story::REPO.into(),
            gone: true,
            ..RequestCode::default()
        }],
        _ => vec![changed(story::files_of(case, point.id))],
    };
    let criteria = (1..).zip(story::CRITERIA);
    ReviewRequest {
        point: point.id,
        number: point.number,
        title: point.item.title.clone(),
        round: u32::try_from(point.rounds.len()).unwrap_or(u32::MAX),
        state: request_state(point, state, answered, since),
        proof: answer
            .as_ref()
            .and_then(|a| a.text.as_deref())
            .and_then(proof),
        sent_back: refused.and_then(|opinion| opinion.note.clone()),
        criteria: criteria
            .filter(|(_, (_, points))| points.contains(&point.id))
            .map(|(id, _)| id)
            .collect(),
        verdict: answer.is_some().then(|| PointVerdict {
            id: point.id,
            passed: true,
            note: (point.id == 14).then(|| "Essayé au doigt et au clavier.".into()),
        }),
        repos,
        mixed_with: match (case, point.id) {
            (MockGuide::Mixed, 12) => vec![14],
            (MockGuide::Mixed, 14) => vec![12],
            _ => Vec::new(),
        },
        since_agreed: moved.then(|| {
            let mut files = story::files_of(case, 14);
            files.retain(|file| file.path == "src/menu.tsx");
            vec![changed(files)]
        }),
        answer,
    }
}

fn rest(case: MockGuide) -> ReviewRest {
    let classes = [FileClass::Core, FileClass::Tests, FileClass::Generated];
    let mut rest = ReviewRest::default();
    for (class, files) in classes.into_iter().zip(story::rest_of(case)) {
        for file in files {
            let file = RestFile {
                repo: story::REPO.into(),
                by_hand: case == MockGuide::Gone && class == FileClass::Core,
                file,
            };
            rest.add(class, file);
        }
    }
    rest
}

fn criteria(case: MockGuide) -> Vec<ReviewCriterion> {
    let criterion = |(id, (text, points)): (u32, (&str, &[u64]))| ReviewCriterion {
        id,
        text: text.into(),
        verdict: Some(CriterionOpinion {
            passed: true,
            note: None,
            by: story::REVIEWER.into(),
        }),
        points: match case {
            MockGuide::WithoutPoints => Vec::new(),
            _ => points.to_vec(),
        },
    };
    (1..).zip(story::CRITERIA).map(criterion).collect()
}

impl State {
    /// The review of a run that waits, when it ends the run.
    fn final_review(&self, request: &RequestId) -> Option<&Decision> {
        self.decisions.iter().find(|decision| {
            let last = matches!(
                decision.body,
                DecisionBody::DiffReview {
                    last_step: true,
                    ..
                }
            );
            last && decision.id == *request
        })
    }

    /// The points an approval of this review leaves behind.
    pub(in crate::mock) fn left_behind(&self, request: &RequestId) -> Vec<u64> {
        let Some(review) = self.final_review(request) else {
            return Vec::new();
        };
        let points = self.points.get(&review.task);
        let card = self.tasks.iter().find(|card| card.id == review.task);
        let known = points.zip(card);
        known.map_or_else(Vec::new, |(points, card)| {
            open_points(points.record(), |run| live(card, run))
        })
    }

    fn guide(&self, execution: &ExecutionId) -> Option<ReviewGuide> {
        let case = self.guide.filter(|_| is_story(execution))?;
        let request = RequestId::from(REQUEST);
        let waits = self.decisions.iter().any(|d| d.id == request);
        let card = self.tasks.iter().find(|card| card.id.as_str() == TASK)?;
        let points = self.points.get(&card.id)?;
        let requests = points_of(points.record(), execution).into_iter();
        let requests = requests.map(|point| self::request(case, point, |run| live(card, run)));
        let mut requests: Vec<ReviewRequest> = requests.collect();
        requests.sort_by_key(|request| match request.state {
            RequestState::Unchanged => (true, Reverse(false)),
            _ => (false, Reverse(request.round > 1)),
        });
        Some(ReviewGuide {
            open_points: self.left_behind(&request),
            request: waits.then_some(request),
            again: case == MockGuide::Again,
            batch: Some(story::batch(case)),
            requests,
            rest: rest(case),
            rest_gone: false,
            criteria: criteria(case),
        })
    }

    /// The files of the whole run of the guided review.
    fn guide_diff(&self) -> DiffData {
        let case = self.guide.unwrap_or(MockGuide::First);
        let [core, tests, generated] = story::rest_of(case);
        let mut files = [core, tests, generated].concat();
        let asked = match case {
            MockGuide::WithoutPoints => &[][..],
            // Everything is in the run, also what an earlier review saw.
            _ => &story::ASKED[..],
        };
        for file in asked.iter().flat_map(|id| story::files_of(case, *id)) {
            match files.iter_mut().find(|f| f.path == file.path) {
                Some(known) if known.added < file.added => *known = file,
                Some(_) => {}
                None => files.push(file),
            }
        }
        files.sort_by(|a, b| a.path.cmp(&b.path));
        story::diff_of(&files)
    }

    /// What the service would refuse: words of an older draft, about code that moved.
    fn check_answer(&mut self, task: &TaskId, revision: Option<u64>) -> ClientResult<()> {
        let kept = self.points.get(task).map_or(0, |p| p.draft.revision);
        match revision {
            Some(revision) if revision != kept => Err(client::refused("draft_changed")),
            _ if std::mem::take(&mut self.code_moved) => Err(client::refused("code_changed")),
            _ => Ok(()),
        }
    }

    fn draft_sent(&mut self, task: &TaskId, revision: Option<u64>) {
        if let (Some(revision), Some(points)) = (revision, self.points.get_mut(task)) {
            points.draft = ReviewDraft {
                revision: revision + 1,
                at: Some(Timestamp::now()),
                ..ReviewDraft::default()
            };
        }
    }
}

impl MockClient {
    /// Somebody changes the code of the guided review after it was read: the next answer is
    /// refused, once.
    pub fn move_code(&self) {
        self.lock().code_moved = true;
    }

    /// What becomes of a draft in the demos where keeping it does not go well.
    pub(super) fn keeps_draft(&self) -> ClientResult<()> {
        let mut state = self.lock();
        match state.guide {
            // Trying again works.
            Some(MockGuide::Unsaved) => {
                state.guide = Some(MockGuide::First);
                Err(client::refused("draft_too_long"))
            }
            Some(MockGuide::Slow) => {
                drop(state);
                std::thread::sleep(std::time::Duration::from_secs(30));
                Ok(())
            }
            _ => Ok(()),
        }
    }

    /// A demo with the task of the guided review, in the state of a mockup.
    pub fn with_guide(self, case: MockGuide) -> Self {
        let mut state = self.lock();
        let status = Some(ExecutionStatus::WaitingReview);
        let mut card = task(
            TASK,
            "honeypot",
            TITLE,
            "feature-standard",
            status,
            5,
            Some(6),
            vec![],
        );
        card.activity = activity(6, ENDED / 60, ENDED, 100);
        card.activity.execution = Some(exec_id(TASK));
        state.tasks.insert(0, card);
        let criteria = story::CRITERIA.map(|(text, _)| text.to_owned());
        let description = "Le menu du téléphone gêne tout le monde. Il faut le reprendre.";
        let id = TaskId::from(TASK);
        state
            .details
            .insert(id.clone(), (description.into(), criteria.to_vec()));
        let batch = story::batch(case);
        let text = batch.note.iter().flat_map(|n| n.note.done.first());
        state.decisions.insert(
            0,
            Decision {
                id: RequestId::from(REQUEST),
                execution: exec_id(TASK),
                task: id.clone(),
                task_title: TITLE.into(),
                project: "honeypot".into(),
                project_name: "HoneyPot".into(),
                step: StepId::from("relecture-humaine"),
                minutes_ago: u32::try_from(ENDED / 60).unwrap_or(0),
                asked_at: None,
                body: DecisionBody::DiffReview {
                    summary: text.cloned().collect(),
                    files: 9,
                    last_step: true,
                    unchanged: false,
                    verdict: Some(verdict(case)),
                },
                overdue: false,
                concierge_until: None,
                agent_at_work: false,
            },
        );
        let logbook = Logbook {
            entries: vec![batch],
            ..Logbook::default()
        };
        state.logbooks.insert(id.clone(), logbook);
        state.points.insert(id, story::points(case));
        state.guide = Some(case);
        drop(state);
        self
    }

    /// The changes of the run of the guided review; `None` for any other run.
    pub(in crate::mock) fn guide_run_diff(&self, execution: &ExecutionId) -> Option<DiffData> {
        let state = self.lock();
        let ours = state.guide.is_some() && is_story(execution);
        ours.then(|| state.guide_diff())
    }

    /// The parts of its review the guide does not hold.
    pub(in crate::mock) fn guide_review(&self, task: &TaskId, view: ReviewView) -> ReviewView {
        let state = self.lock();
        let Some(case) = state.guide.filter(|_| task.as_str() == TASK) else {
            return view;
        };
        let verdict = verdict(case);
        let entry = state.logbooks.get(task).and_then(|l| l.entries.last());
        let text = entry.and_then(|e| e.note.as_ref()?.note.done.first().cloned());
        ReviewView {
            summary_md: text.unwrap_or_default(),
            criteria: verdict.criteria.clone(),
            verdict: Some(verdict),
            worktrees: vec![Worktree {
                repo: story::REPO.into(),
                branch: Some("honeypot/menu-telephone".into()),
                path: "C:/Users/demo/HoneyPot/worktrees/menu-telephone".into(),
            }],
            diff: state.guide_diff(),
            ..view
        }
    }
}

fn verdict(case: MockGuide) -> VerdictView {
    let blocks = case == MockGuide::Changes;
    let criterion = |(text, _): (&str, &[u64])| CriterionView {
        text: text.into(),
        proof: Proof::VerifiedBy(story::REVIEWER.into()),
        checked: true,
        comment: None,
    };
    VerdictView {
        kind: match blocks {
            true => VerdictKind::ChangesRequested,
            false => VerdictKind::Approved,
        },
        agent: story::REVIEWER.into(),
        points: match blocks {
            true => vec!["Le menu reste ouvert quand on tourne le téléphone.".into()],
            false => Vec::new(),
        },
        criteria: story::CRITERIA.into_iter().map(criterion).collect(),
    }
}

fn gone(request: &RequestId) -> ClientError {
    ClientError::NotFound(request.to_string())
}

impl GuideClient for MockClient {
    fn review_guide(
        &self,
        execution: &ExecutionId,
        request: Option<&RequestId>,
    ) -> ClientResult<ReviewGuide> {
        let guide = self.lock().guide(execution).unwrap_or_default();
        match request {
            Some(asked) if guide.request.as_ref() != Some(asked) => Err(gone(asked)),
            _ => Ok(guide),
        }
    }

    fn request_diff(&self, _: &ExecutionId, code: &RequestCode) -> ClientResult<DiffData> {
        match code.gone {
            true => Err(client::refused("code_gone")),
            false => Ok(story::diff_of(&code.files)),
        }
    }

    fn approve_review(
        &self,
        request: &RequestId,
        decision: &ReviewDecision,
    ) -> ClientResult<Decided> {
        let (task, run, left) = {
            let mut state = self.lock();
            let mut all = state.decisions.iter();
            let review = all.find(|d| d.id == *request);
            let review = review.ok_or_else(|| gone(request))?.clone();
            state.check_answer(&review.task, decision.draft)?;
            let left = state.left_behind(request);
            (review.task.clone(), review.execution.clone(), left)
        };
        let choice = match decision.open {
            _ if left.is_empty() => None,
            None => return Err(client::refused("open_points")),
            choice => choice,
        };
        if choice == Some(OpenChoice::SendBack) {
            self.ask_corrections(&task, request, Some(&left), decision)?;
            return Ok(Decided {
                open: choice,
                ..Decided::default()
            });
        }
        // The answer first: it may be refused, and the points must not change then.
        let approval = AnswerRequest {
            words: decision.words.clone(),
            ..Answer::Approve.into()
        };
        self.answer_review(request, approval, true)?;
        let accepted = self.accept_unseen(&task, &run);
        let follow_up = match choice {
            Some(OpenChoice::NewTask) => Some(self.points_to_task(&task, &left, None)?),
            Some(OpenChoice::MarkDone) => {
                let mut state = self.lock();
                for id in left {
                    state.points.entry(task.clone()).or_default().change(
                        Timestamp::now(),
                        id,
                        PointChange::Judged {
                            good: true,
                            note: None,
                            seen: decision.words.seen.clone(),
                        },
                    );
                }
                state.changed();
                None
            }
            Some(OpenChoice::Accept) => {
                let reason = honeypot_i18n::translate("review.point_left_out", &[]);
                for id in left {
                    self.drop_point(&task, id, Some(&reason))?;
                }
                None
            }
            _ => None,
        };
        self.lock().draft_sent(&task, decision.draft);
        Ok(Decided {
            accepted,
            open: choice,
            follow_up,
        })
    }

    fn approve_task(
        &self,
        task: &TaskId,
        request: &RequestId,
        decision: &ReviewDecision,
    ) -> ClientResult<ApprovedTask> {
        let decided = self.approve_review(request, decision)?;
        let mut resources = Vec::new();
        if !decided.goes_on() {
            let project = {
                let mut state = self.lock();
                let card = state.task_mut(task)?;
                card.status = Some(ExecutionStatus::Succeeded);
                card.project.clone()
            };
            resources = self.close_task(&project, task)?;
        }
        Ok(ApprovedTask { decided, resources })
    }

    fn ask_corrections(
        &self,
        task: &TaskId,
        request: &RequestId,
        points: Option<&[u64]>,
        decision: &ReviewDecision,
    ) -> ClientResult<()> {
        let ids = {
            let mut state = self.lock();
            state.check_answer(task, decision.draft)?;
            let known = state.points.get(task);
            let redo = |known: &Points| {
                let points = points_of(known.record(), &exec_id(task.as_str()));
                let refused = |p: &&TaskPoint| p.opinion().is_some_and(|o| !o.good);
                let ids = points.into_iter().filter(refused).map(|p| p.id);
                ids.collect::<Vec<u64>>()
            };
            let ids = match points {
                Some(points) => points.to_vec(),
                None => known.map(redo).unwrap_or_default(),
            };
            let words = &decision.words;
            let said = words.message.as_ref().is_some_and(|m| !m.trim().is_empty());
            let sent = known.map(|known| known.with_promised(&ids, PointPromise::Review));
            if !said && words.comments.is_empty() && sent.is_none_or(|sent| sent.is_empty()) {
                return Err(client::refused("invalid_points"));
            }
            ids
        };
        let comment = decision.words.message.clone().unwrap_or_default();
        self.review_points(task, request, &ids, &comment, decision.words.clone())?;
        self.lock().draft_sent(task, decision.draft);
        Ok(())
    }
}

impl MockClient {
    /// The points nobody looked at are good with the work.
    fn accept_unseen(&self, task: &TaskId, run: &ExecutionId) -> u32 {
        let mut state = self.lock();
        let Some(points) = state.points.get_mut(task) else {
            return 0;
        };
        let unseen = |p: &&TaskPoint| {
            let state = honeypot_core::projection::point_state(p, |_| false);
            state == PointState::ToCheck
        };
        let asked = points_of(points.record(), run).into_iter();
        let ids: Vec<u64> = asked.filter(unseen).map(|p| p.id).collect();
        for id in &ids {
            points.judged(Timestamp::now(), *id, true, None);
        }
        state.changed();
        u32::try_from(ids.len()).unwrap_or(u32::MAX)
    }
}

#[cfg(test)]
mod tests;
