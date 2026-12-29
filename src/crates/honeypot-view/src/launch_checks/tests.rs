use honeypot_client::mock::MockClient;
use honeypot_client::{
    LaunchPreview, LaunchPreviewClient, LaunchQuestion, LaunchRepo, ServiceClient, WorkMode,
};
use honeypot_core::LaunchEnd;

use super::*;

fn preview(projects: &[&str], recipe: &str, repos: &[&str]) -> LaunchPreview {
    MockClient::new()
        .launch_preview(&LaunchQuestion {
            harness: None,
            projects: projects.iter().map(|p| (*p).into()).collect(),
            orchestration: recipe.into(),
            mode: WorkMode::Worktree,
            repos: repos.iter().map(|r| r.to_string()).collect(),
        })
        .unwrap()
}

#[test]
fn the_preview_uses_the_selected_harness_quota() {
    let shown = MockClient::new()
        .launch_preview(&LaunchQuestion {
            harness: Some(honeypot_core::HarnessKind::Codex),
            projects: vec!["honeypot".into()],
            orchestration: "agent:dev".into(),
            mode: WorkMode::Worktree,
            repos: vec![],
        })
        .unwrap();
    assert_eq!(shown.quotas[0].quota, "codex");
    assert!(!shown.paused.iter().any(|q| q == "claude"));
}

#[test]
fn one_line_says_what_the_recipe_does() {
    honeypot_i18n::set_locale("en");
    let said = |recipe| effects(&preview(&["honeypot"], recipe, &[]).steps, None);
    assert_eq!(
        said("feature-standard"),
        "2 approvals · push · pull request"
    );
    assert_eq!(said("bugfix"), "1 approval · 1 command · pull request");
    assert_eq!(said("agent:dev"), "1 approval");
    assert_eq!(said("adversarial-review"), "no approval");
}

#[test]
fn the_list_unfolds_the_nested_recipes() {
    honeypot_i18n::set_locale("en");
    let rows = step_rows(&preview(&["honeypot"], "feature-standard", &[]), None);
    let lines: Vec<(u32, &str, &str)> = rows
        .iter()
        .map(|r| (r.depth, r.name.as_str(), r.what.as_str()))
        .collect();
    assert_eq!(
        lines[3..6],
        [
            (0, "review", "adversarial-review"),
            (1, "review-loop", "Loops, 3 rounds at most"),
            (2, "reviewer", "reviewer"),
        ]
    );
    assert!(rows.iter().all(|r| !r.fails && !r.left_out));
}

#[test]
fn a_step_that_cannot_work_closes_the_launch_until_an_end_is_accepted() {
    honeypot_i18n::set_locale("en");
    let blocked = preview(&["api-events"], "feature-standard", &[]);
    let found: Vec<(&str, &str)> = blocked
        .problems
        .iter()
        .map(|p| (p.step.as_str(), p.repo.as_str()))
        .collect();
    assert_eq!(
        found,
        [("push", "workers"), ("pr", "api"), ("pr", "workers")]
    );
    let end = LaunchEnd {
        at: "relecture-humaine".into(),
        omitted: vec!["push".into(), "pr".into()],
    };
    assert_eq!(gate(&blocked, None), Gate::Closed(Some(end.clone())));
    assert_eq!(gate(&blocked, Some(&end)), Gate::Open(Some(end.clone())));
    // The recipe changed since: the human is asked again.
    let old = LaunchEnd {
        omitted: vec!["pr".into()],
        ..end.clone()
    };
    assert_eq!(gate(&blocked, Some(&old)), Gate::Closed(Some(end.clone())));
    // What is left out is no longer an effect, and shows in the list.
    assert_eq!(effects(&blocked.steps, Some(&end)), "2 approvals");
    let rows = step_rows(&blocked, Some(&end));
    let gone = rows.iter().filter(|r| r.left_out).count();
    assert_eq!((gone, left_out(&end).as_str()), (2, "push, pr"));
    assert!(rows.last().unwrap().fails);

    // An end is of no use once nothing fails.
    let fine = preview(&["honeypot"], "feature-standard", &[]);
    assert_eq!(gate(&fine, Some(&end)), Gate::Open(None));
}

#[test]
fn a_recipe_without_a_review_before_offers_no_end() {
    let blocked = preview(&["honeypot"], "watch-ci", &["honeypot-ui"]);
    assert_eq!(blocked.problems.len(), 1);
    assert_eq!(gate(&blocked, None), Gate::Closed(None));
}

#[test]
fn a_paused_quota_only_makes_the_agents_wait() {
    honeypot_i18n::set_locale("en");
    let waiting = preview(&["honeypot"], "agent:dev", &[]);
    assert!(
        paused(&waiting, &AccountsView::default())
            .unwrap()
            .contains("Claude")
    );
    assert_eq!(gate(&waiting, None), Gate::Open(None));
    assert_eq!(
        paused(&LaunchPreview::default(), &AccountsView::default()),
        None
    );
}

#[test]
fn working_in_place_names_the_branch_of_each_repository() {
    honeypot_i18n::set_locale("en");
    let mut plan = preview(&["api-events"], "agent:dev", &[]);
    plan.repos.push(LaunchRepo {
        name: "new".into(),
        branch: None,
        commit: None,
    });
    assert!(branches(&plan, WorkMode::Worktree).is_empty());
    let pairs = branches(&plan, WorkMode::CurrentBranch);
    let said: Vec<(&str, &str)> = pairs.iter().map(|(r, b)| (&**r, &**b)).collect();
    assert_eq!(
        said,
        [
            ("api", "main"),
            ("workers", "develop"),
            ("new", "no branch")
        ]
    );
}

#[test]
fn the_demo_starts_a_shortened_run_only_once_accepted() {
    let client = MockClient::new();
    let task = client
        .kanban()
        .unwrap()
        .into_iter()
        .find(|t| t.project.as_str() == "api-events" && t.status.is_none())
        .expect("a task to do in the demo");
    let options = |end| honeypot_client::LaunchOptions {
        orchestration: "feature-standard".into(),
        end,
        ..Default::default()
    };
    let refused = client.start_execution(&task.id, options(None)).unwrap_err();
    // Each step and repository, not only the first.
    let text = refused.to_string();
    for part in ["push", "pr", "api", "workers", "git.example.org"] {
        assert!(text.contains(part), "{text}");
    }
    let end = preview(&["api-events"], "feature-standard", &[]).end;
    assert!(end.is_some());
    client.start_execution(&task.id, options(end)).unwrap();
}
