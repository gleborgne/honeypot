use honeypot_core::agent_review::{AgentReviewState, RemarkOutcome, ReviewFailure};
use honeypot_core::roles::{FallbackReason, TeamRole};

use super::*;
use crate::RolesClient;
use crate::visit::tests::{body_of, serve};

const REVIEW: &str = r#"{"execution":"r9","project":"p","reviewed":"r1","state":{"kind":"done"},
    "scope":"all","started_at":"2026-12-24T17:00:00Z","ended_at":"2026-12-24T17:06:00Z",
    "agent":{"harness":"claude","model":"opus"},"opinion":"changes_requested","summary":"One.",
    "criteria":[],"remarks":[{"id":1,"severity":"grave","title":"Accents","text":""}],
    "handled":[{"id":1,"at":"2026-12-24T17:07:00Z","outcome":{"kind":"point","point":7}}]}"#;

fn task() -> TaskId {
    "t 1".into()
}

fn codex() -> RoleModel {
    RoleModel {
        harness: HarnessKind::Codex,
        model: Some("gpt 5".into()),
        effort: None,
    }
}

#[test]
fn the_offer_says_who_what_and_how_much() {
    let body = r#"{"refused":null,"reviewed":"r1","files":{"all":12,"last_batch":null},
        "reviewer":{"harness":"claude","model":"opus"},
        "fallback":{"role":"reviewer","wanted":{"harness":"codex"},"reason":"no_quota"},
        "cost":{"low":1,"high":2,"samples":3},
        "models":[{"harness":"codex","model":"gpt-5","recommended":false,"cost":null}]}"#;
    let (client, server) = serve("200 OK", body);
    let offer = client.review_offer(&task()).unwrap().unwrap();
    assert_eq!((offer.files.all, offer.files.last_batch), (12, None));
    assert_eq!(offer.who.reviewer.unwrap().model.as_deref(), Some("opus"));
    assert_eq!(offer.who.fallback.unwrap().reason, FallbackReason::NoQuota);
    assert_eq!(offer.who.cost.unwrap().samples, 3);
    assert_eq!(offer.models[0].model.harness, HarnessKind::Codex);
    let asked = server.join().unwrap();
    assert!(asked.starts_with("GET /api/v1/tasks/t%201/agent-review "));

    let body = r#"{"on":true,"reviewer":null,"fallback":null,"cost":null}"#;
    let (client, server) = serve("200 OK", body);
    let option = client.review_at_launch(&"p".into()).unwrap().unwrap();
    assert!(option.on && option.who == Reviewer::default());
    let asked = server.join().unwrap();
    assert!(asked.starts_with("GET /api/v1/projects/p/agent-review "));
}

#[test]
fn an_unknown_price_stays_unknown() {
    let (client, server) = serve("200 OK", "null");
    let cost = client.review_cost(&task(), Some(&codex()));
    assert_eq!(cost.unwrap(), None);
    let asked = server.join().unwrap();
    let path = "GET /api/v1/tasks/t%201/agent-review/cost?harness=codex&model=gpt%205 ";
    assert!(asked.starts_with(path), "{asked}");
}

#[test]
fn a_review_starts_stops_and_its_remarks_are_decided() {
    let (client, server) = serve("201 Created", REVIEW);
    let scope = ReviewScope::LastBatch;
    let review = client.start_agent_review(
        &task(),
        &ReviewStart {
            readers: vec![codex(), codex()],
            scope,
            instructions: Some("Accents".into()),
        },
    );
    let review = review.unwrap();
    assert_eq!(review.state, AgentReviewState::Done);
    assert_eq!(review.open_remarks().count(), 0);
    let asked = server.join().unwrap();
    assert!(asked.starts_with("POST /api/v1/tasks/t%201/agent-review "));
    assert!(asked.contains(r#""scope":"last_batch""#), "{asked}");
    assert!(asked.contains(r#""instructions":"Accents""#), "{asked}");
    // The first one alone too, for an older service.
    assert_eq!(asked.matches(r#""harness":"codex""#).count(), 3, "{asked}");

    let (client, server) = serve("200 OK", REVIEW);
    client.stop_agent_review(&task(), &"r 9".into()).unwrap();
    let asked = server.join().unwrap();
    assert!(asked.starts_with("DELETE /api/v1/tasks/t%201/agent-review?review=r%209 "));

    let body = format!(r#"{{"review":{REVIEW},"points":[7],"sent":"launch","execution":"r2"}}"#);
    let (client, server) = serve("200 OK", &body);
    let done = client.decide_remarks(&task(), &"r9".into(), &[1], &RemarkAction::Fix);
    let done = done.unwrap();
    assert_eq!((done.sent, done.points), (Some(FixSent::Launch), vec![7]));
    let outcome = &done.review.handled[0].outcome;
    assert_eq!(*outcome, RemarkOutcome::Point { point: 7 });
    let asked = server.join().unwrap();
    assert!(asked.starts_with("POST /api/v1/tasks/t%201/agent-review/remarks "));
    let body = r#"{"action":"fix","ids":[1],"review":"r9"}"#;
    assert_eq!(body_of(&asked), body_of(body));

    let dismissed = json!(RemarkAction::Dismiss { reason: None });
    assert_eq!(dismissed, json!({ "action": "dismiss" }));
}

#[test]
fn a_failed_review_reads_with_its_reason() {
    let text = REVIEW.replace(
        r#"{"kind":"done"}"#,
        r#"{"kind":"failed","reason":{"kind":"no_verdict"}}"#,
    );
    let review: AgentReview = serde_json::from_str(&text).unwrap();
    let reason = ReviewFailure::NoVerdict;
    assert_eq!(review.state, AgentReviewState::Failed { reason });
}

#[test]
fn an_older_service_offers_nothing() {
    let (client, _server) = serve("404 Not Found", "");
    assert_eq!(client.review_offer(&task()).unwrap(), None);
    let (client, _server) = serve("404 Not Found", "");
    assert_eq!(client.roles().unwrap(), None);
    let unknown = r#"{"error":{"code":"unknown_task","message":"no"}}"#;
    let (client, _server) = serve("404 Not Found", unknown);
    assert!(client.review_offer(&task()).is_err());
}

#[test]
fn a_role_is_saved_alone() {
    let body = r#"{"roles":[{"role":"small_jobs","choice":{"harness":"codex","model":"gpt 5"},
        "fallback":null,"recommended":{"harness":"claude","model":"haiku"}}],"models":[]}"#;
    let (client, server) = serve("200 OK", body);
    let role = TeamRole::SmallJobs;
    let roles = client.choose_role(role, Some(&codex())).unwrap();
    assert_eq!(roles.role(role).unwrap().choice, Some(codex()));
    let asked = server.join().unwrap();
    assert!(asked.starts_with("PUT /api/v1/roles/small_jobs "));
    assert!(asked.ends_with(r#"{"harness":"codex","model":"gpt 5"}"#));

    let (client, server) = serve("200 OK", body);
    client.choose_role(role, None).unwrap();
    assert!(server.join().unwrap().ends_with("null"));
}
