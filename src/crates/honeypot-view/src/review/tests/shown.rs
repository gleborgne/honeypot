//! What an answer is about.

use honeypot_client::{ClientError, DiffKind, LastReview, RepoSince, ReviewBase, ReviewView};
use honeypot_core::NoteSide;

use super::*;
use crate::review_places::tests::{file, line, on};

#[test]
fn an_answer_never_goes_to_another_review_of_the_task() {
    let shown = Shown::new(MockGuide::First);
    let mut guide = shown.guide.clone();
    guide.request = Some(shown.request.clone());
    assert!(answers(&guide, Some(&shown.request)));
    assert!(!answers(&guide, Some(&"another".into())));
    assert!(!answers(&guide, None));
    guide.request = None;
    assert!(!answers(&guide, None));
}

#[test]
fn a_revision_read_apart_is_not_the_one_of_the_changes() {
    let of = |revision: &str| ReviewCode {
        revision: Some(revision.into()),
        ..ReviewCode::default()
    };
    assert!(same_code(&of("a"), &of("a")));
    assert!(!same_code(&of("a"), &of("b")));
    let next = ReviewCode {
        request: Some("next".into()),
        ..of("a")
    };
    assert!(!same_code(&of("a"), &next));
}

#[test]
fn the_versions_known_are_not_lost_and_none_is_never_said_for_unknown() {
    let known = BTreeMap::from([("plan.md".to_owned(), 3)]);
    let lost = || Err(ClientError::Unavailable("down".into()));
    assert_eq!(known_documents(Some(&known), lost()).unwrap(), known);
    assert_eq!(
        known_documents(None, Err(ClientError::Loading)),
        Err(ClientError::Loading)
    );
    let none = known_documents(None, Err(ClientError::NotFound("documents".into())));
    assert_eq!(none.unwrap(), BTreeMap::new());
    assert_eq!(
        known_documents(Some(&known), Ok(Vec::new())).unwrap(),
        BTreeMap::new()
    );
}

/// Two repositories: the last review of `web` is known, the one of `api` is gone.
fn second_review() -> ReviewView {
    let client = MockClient::new();
    let mut review = client.review(&TaskId::from("t-theme")).unwrap();
    let added = |text: &str| vec![line(DiffKind::Added, 0, 1, text)];
    let diff = |files| honeypot_client::DiffData { files };
    review.diff = diff(vec![
        file("web", "seen.rs", added("reviewed before")),
        file("api", "a.rs", added("all of it")),
    ]);
    let since = |repo: &str, base| RepoSince {
        repo: repo.into(),
        base,
    };
    review.code.last_review = Some(LastReview {
        at: Timestamp::now(),
        message: None,
        comments: Vec::new(),
        repos: vec![
            since("web", ReviewBase::LastReview),
            since("api", ReviewBase::Gone),
        ],
        diff: diff(vec![
            // Put back as it was before the run: only the last review tells it apart.
            file(
                "web",
                "back.rs",
                vec![line(DiffKind::Removed, 1, 0, "undone")],
            ),
            file("api", "a.rs", added("all of it")),
        ]),
    });
    review
}

#[test]
fn the_rest_of_the_code_is_compared_with_the_last_review() {
    let review = second_review();
    let files = |list: &[(&str, &str)]| {
        let list: Vec<_> = (list.iter())
            .map(|(repo, path)| ((*repo).to_owned(), (*path).to_owned()))
            .collect();
        code_of_files(&review, &list)
    };
    let back = files(&[("web", "back.rs"), ("api", "a.rs")]);
    let paths: Vec<_> = back.diff().files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(paths, ["back.rs", "a.rs"]);
    // A comment on the old side is on the code of the last review.
    let line = on("web/back.rs", NoteSide::Reviewed, 1, 1);
    assert_eq!(back.flat_line(&line), Some(1));
    assert!(files(&[("web", "seen.rs")]).diff().files.is_empty());

    let mut first = review.clone();
    first.code.last_review = None;
    let all = code_of_files(&first, &[("web".to_owned(), "seen.rs".to_owned())]);
    assert_eq!(all.diff().files.len(), 1);
}
