//! The demo shows what each mockup of the guided review needs, and refuses what the service does.

use super::*;
use crate::{BoardClient, Judgement, PointsClient, ReviewWords, ServiceClient};
use RequestState::{Good, Redo, ToCheck, ToResume, Unchanged};

fn demo(case: MockGuide) -> (MockClient, TaskId, ExecutionId, RequestId) {
    let client = MockClient::new().with_guide(case);
    (client, TASK.into(), exec_id(TASK), REQUEST.into())
}

fn shown(case: MockGuide) -> ReviewGuide {
    let (client, _, run, request) = demo(case);
    client.review_guide(&run, Some(&request)).unwrap()
}

fn states(guide: &ReviewGuide) -> Vec<(u32, RequestState)> {
    let requests = guide.requests.iter();
    requests.map(|r| (r.number, r.state)).collect()
}

fn code<T: std::fmt::Debug>(result: ClientResult<T>) -> String {
    match result {
        Err(ClientError::Api { code, .. }) => code,
        other => panic!("{other:?}"),
    }
}

fn open(open: OpenChoice) -> ReviewDecision {
    ReviewDecision {
        open: Some(open),
        ..ReviewDecision::default()
    }
}

#[test]
fn the_first_review_shows_the_requests_and_the_rest_of_the_code() {
    let guide = shown(MockGuide::First);
    assert_eq!(
        states(&guide),
        [(11, Good), (12, ToCheck), (14, ToCheck), (16, ToCheck)]
    );
    let menu = &guide.requests[2];
    assert_eq!(menu.title, "Le menu reste ouvert après un choix");
    assert_eq!(
        menu.proof.as_deref(),
        Some("Test « ferme après la langue »")
    );
    let changed = |file: &EditedFile| (file.path.clone(), file.added, file.removed);
    let files: Vec<_> = menu.repos[0].files.iter().map(changed).collect();
    assert_eq!(
        files,
        [
            ("src/menu.tsx".into(), 6, 2),
            ("src/menu.test.tsx".into(), 12, 0)
        ]
    );
    let rest = &guide.rest;
    assert_eq!(
        (rest.core.len(), rest.tests.len(), rest.generated.len()),
        (1, 2, 2)
    );
    let batch = guide.batch.unwrap();
    assert_eq!((batch.number, batch.facts.files.unwrap().count), (4, 9));
    assert_eq!((batch.ended_at - batch.started_at).as_secs(), 28 * 60);
}

#[test]
fn the_diff_of_a_request_is_the_one_its_files_announce() {
    for case in [MockGuide::First, MockGuide::Mixed, MockGuide::Again] {
        let (client, _, run, _) = demo(case);
        let guide = client.review_guide(&run, None).unwrap();
        for request in &guide.requests {
            let since = request.since_agreed.iter().flatten();
            for code in request.repos.iter().chain(since) {
                let diff = client.request_diff(&run, code).unwrap();
                let shown = diff.files.iter().map(|f| (&f.path, f.added, f.removed));
                let said = code.files.iter().map(|f| (&f.path, f.added, f.removed));
                assert!(shown.eq(said), "{case:?} {request:?}");
            }
        }
    }
    let (client, _, run, _) = demo(MockGuide::First);
    assert_eq!(client.diff(&run).unwrap().files.len(), 9);
    let (client, task, run, _) = demo(MockGuide::Gone);
    let guide = client.review_guide(&run, None).unwrap();
    let lost = &guide.requests[2].repos[0];
    assert_eq!(code(client.request_diff(&run, lost)), "code_gone");
    assert!(guide.rest.core[0].by_hand);
    assert_eq!(client.review(&task).unwrap().title, TITLE);
}

#[test]
fn each_mockup_has_its_states() {
    let redo = shown(MockGuide::Redo);
    assert_eq!(states(&redo)[2], (14, Redo));
    assert_eq!(redo.requests[2].sent_back.as_deref(), Some(story::REFUSED));

    let approve = shown(MockGuide::Approve);
    assert_eq!(
        states(&approve),
        [(11, Good), (12, Good), (14, Good), (16, ToResume)]
    );
    assert_eq!(approve.open_points, [16]);

    let mixed = shown(MockGuide::Mixed);
    assert_eq!(mixed.requests[1].mixed_with, [14]);
    assert_eq!(mixed.requests[2].mixed_with, [12]);

    let bare = shown(MockGuide::WithoutPoints);
    assert!(bare.requests.is_empty() && bare.open_points.is_empty());
    let sum = |of: fn(&EditedFile) -> u32| -> u32 {
        let core = bare.rest.core.iter();
        core.map(|f| of(&f.file)).sum()
    };
    assert_eq!((sum(|f| f.added), sum(|f| f.removed)), (142, 38));
    assert_eq!(bare.rest.len(), 9);
}

#[test]
fn a_second_review_asks_only_for_what_moved() {
    let (client, task, run, _) = demo(MockGuide::Again);
    let guide = client.review_guide(&run, None).unwrap();
    assert!(guide.again && guide.rest.is_empty());
    assert_eq!(
        states(&guide),
        [(14, ToCheck), (12, ToCheck), (16, ToCheck), (11, Unchanged)]
    );
    let menu = &guide.requests[0];
    assert_eq!(
        (menu.round, menu.sent_back.as_deref()),
        (2, Some(story::REFUSED))
    );
    assert_eq!(guide.requests[1].since_agreed.as_ref().unwrap().len(), 1);
    // Found good again: nothing moved since.
    let good = Judgement {
        good: true,
        ..Judgement::default()
    };
    client.judge_point(&task, 12, &good).unwrap();
    let guide = client.review_guide(&run, None).unwrap();
    let twelve = guide.requests.iter().find(|r| r.number == 12).unwrap();
    assert_eq!((twelve.state, &twelve.since_agreed), (Good, &None));
}

#[test]
fn an_approval_needs_a_choice_for_the_points_still_open() {
    let point = |client: &MockClient, task: &TaskId, id: u64| {
        let points = client.board_task(task).unwrap().points;
        points.into_iter().find(|p| p.id == id).unwrap()
    };
    let (client, task, run, request) = demo(MockGuide::Approve);
    let silent = client.approve_review(&request, &ReviewDecision::default());
    assert_eq!(code(silent), "open_points");
    // The screens that do not know the choice are refused too.
    assert_eq!(
        code(client.answer(&request, Answer::Approve.into())),
        "open_points"
    );
    let decided = client.approve_review(&request, &open(OpenChoice::NewTask));
    let new = decided.unwrap().follow_up.unwrap();
    assert_eq!(point(&client, &task, 16).moved_to, Some(new.clone()));
    assert_eq!(client.board_task(&new).unwrap().points.len(), 1);
    assert_eq!(client.review_guide(&run, None).unwrap().request, None);

    let (client, task, _, request) = demo(MockGuide::Approve);
    let decided = client.approve_task(&task, &request, &open(OpenChoice::Accept));
    assert!(!decided.unwrap().resources.is_empty());
    assert_eq!(point(&client, &task, 16).state, PointState::Dropped);

    let (client, task, _, request) = demo(MockGuide::Approve);
    let decided = client.approve_task(&task, &request, &open(OpenChoice::SendBack));
    assert!(decided.unwrap().decided.goes_on());
    assert_eq!(point(&client, &task, 16).state, PointState::Doing);
    assert_eq!(point(&client, &task, 14).state, PointState::Good);
}

#[test]
fn an_approval_accepts_what_nobody_looked_at() {
    let (client, _, _, request) = demo(MockGuide::First);
    // The points 15 and 17 are kept for later: they are open.
    let decided = client.approve_review(&request, &open(OpenChoice::Accept));
    assert_eq!(decided.unwrap().accepted, 3);
}

#[test]
fn corrections_leave_with_the_draft_or_not_at_all() {
    let (client, task, _, request) = demo(MockGuide::Corrections);
    let draft = client.review_draft(&task).unwrap();
    assert_eq!(draft.comments.len(), 3);
    let mut decision = ReviewDecision {
        words: ReviewWords {
            message: Some(draft.message.clone()),
            comments: draft.comments.clone(),
            ..ReviewWords::default()
        },
        draft: Some(draft.revision - 1),
        ..ReviewDecision::default()
    };
    let sent = client.ask_corrections(&task, &request, None, &decision);
    assert_eq!(code(sent), "draft_changed");
    decision.draft = Some(draft.revision);
    client
        .ask_corrections(&task, &request, None, &decision)
        .unwrap();
    assert!(client.review_draft(&task).unwrap().is_empty());
    let points = client.board_task(&task).unwrap().points;
    let state = |id: u64| points.iter().find(|p| p.id == id).unwrap().state;
    // Those kept for the review left; the ones nobody looked at are still to check.
    assert_eq!(
        (state(15), state(17)),
        (PointState::Doing, PointState::Doing)
    );
    assert_eq!(
        (state(12), state(14)),
        (PointState::ToCheck, PointState::ToCheck)
    );

    let (client, task, _, request) = demo(MockGuide::First);
    let nothing = client.ask_corrections(&task, &request, None, &ReviewDecision::default());
    assert_eq!(code(nothing), "invalid_points");
}

#[test]
fn the_draft_of_the_demo_is_refused_once_then_kept() {
    let (client, task, ..) = demo(MockGuide::Unsaved);
    let draft = client.review_draft(&task).unwrap();
    assert_eq!(
        code(client.save_review_draft(&task, &draft)),
        "draft_too_long"
    );
    assert!(client.save_review_draft(&task, &draft).is_ok());
}
