//! The review of a plan a team is offered for, as the real service gives it: nothing but the
//! offer tells it from the review of some code.
use super::*;
use honeypot_view::team::{is_plan_gate, offered};

const PLAN_SCRIPT: &str = r##"
turns:
  - events:
      - type: tool_call
        id: t1
        name: publish_document
        input:
          name: plan
          kind: plan
          title: Search the speakers
          summary: Two parts.
          content: "# Plan"
          items:
            - { id: "1", title: Screen, files: [screen.txt] }
            - { id: "2", title: Service, files: [service.txt] }
      - { type: message, text: "Plan written." }
"##;

#[test]
fn the_offer_of_a_team_names_the_review_of_its_plan() {
    let tmp = tempfile::tempdir().unwrap();
    let (root, layout) = prepare(tmp.path());
    let service = Running::playing(PLAN_SCRIPT, &root, layout.clone());
    let client = HttpClient::new(ServiceAddress {
        base_url: format!("http://{}", service.addr),
        token: None,
        token_file: Some(layout.api_token_file()),
    });
    let project = ProjectId::from(PROJECT);
    client.add_project(&project).unwrap();
    let task = new_task(&client, &project, "Speakers", "Search the speakers.");
    let options = LaunchOptions {
        orchestration: "agent:fake-analyst".into(),
        ..fake_flow()
    };
    client.start_execution(&task, options).unwrap();

    let review = poll("the review", || client.inbox().unwrap().into_iter().next());
    assert!(
        matches!(review.body, DecisionBody::DiffReview { .. }),
        "{review:?}"
    );
    let row = client.board_task(&task).unwrap();
    assert_eq!(offered(&row), Some(2), "{:?}", row.glance);
    let offer = client.team_proposal(&task).unwrap().expect("a team");
    assert!(is_plan_gate(&offer, &review.id), "{offer:?}");
    assert!(!is_plan_gate(&offer, &"req-other".into()));
}
