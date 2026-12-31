use super::*;
use crate::visit::tests::{body_of, serve};

fn task() -> TaskId {
    "t 1".into()
}

const TEAM: &str = r#"{"execution":"r1","planned":true,"over":false,
    "started_at":"2026-12-25T10:42:00Z","now":"2026-12-25T11:20:00Z","supervisor":"lead-1",
    "without_supervisor":false,"agents":[{"id":"dev-2","label":"Screen",
      "agent":{"profile":"dev","harness":"claude","model":"sonnet"},"leads":false,
      "parent":"lead-1","worktree":"part-2","status":"failed","done":1,"total":5,"current":null,
      "spans":[{"state":"waiting","reason":"children","on":["dev-3"],
                "from":"2026-12-25T11:07:00Z","to":null}],
      "hand_back":{"at":"2026-12-25T11:14:00Z","done":["It filters."]},
      "down":{"reason":"No answer","at":"2026-12-25T11:07:00Z","choice":null,"chosen_at":null,
              "choices":["restart","without_it"],"request":"q1","remaining":4}}],
    "shared":[{"repo":"app","path":"a.txt","agents":["dev-2","dev-3"],"same_copy":false,
               "told_at":"2026-12-25T11:02:00Z","united":false}],"versions":[]}"#;

#[test]
fn a_team_is_read() {
    let (client, server) = serve("200 OK", TEAM);
    let run = ExecutionId::from("r1");
    let view = client.team(&task(), Some(&run)).unwrap().unwrap();
    let agent = &view.agents[0];
    let down = agent.down.as_ref().unwrap();
    assert_eq!((&*down.what.reason, down.remaining), ("No answer", 4));
    assert_eq!(down.choices, [TeamChoice::Restart, TeamChoice::WithoutIt]);
    let hand_back = agent.hand_back.as_ref().unwrap();
    assert_eq!(hand_back.hand_back.done, ["It filters."]);
    assert_eq!(view.shared[0].file.path, "a.txt");
    let asked = server.join().unwrap();
    assert!(
        asked.starts_with("GET /api/v1/tasks/t%201/team?execution=r1 "),
        "{asked}"
    );
}

#[test]
fn a_service_without_teams_offers_none() {
    let (client, _server) = serve("200 OK", "null");
    assert_eq!(client.team_proposal(&task()).unwrap(), None);
    let (client, _server) = serve("404 Not Found", "");
    assert_eq!(client.team_proposal(&task()).unwrap(), None);
    let unknown = r#"{"error":{"code":"unknown_task","message":"no"}}"#;
    let (client, _server) = serve("404 Not Found", unknown);
    assert!(client.team(&task(), None).is_err());
}

#[test]
fn an_answer_holds_only_what_was_changed() {
    let (client, server) = serve("201 Created", r#"{"execution":"r2"}"#);
    let answer = TeamAnswer {
        start: true,
        parts: vec![PartModel {
            id: "4".into(),
            model: "haiku".into(),
        }],
        document: Some("plan-b".into()),
        version: Some(3),
        ..TeamAnswer::default()
    };
    assert_eq!(client.answer_team(&task(), &answer).unwrap(), "r2".into());
    let asked = server.join().unwrap();
    assert!(asked.starts_with("POST /api/v1/tasks/t%201/team-proposal "));
    let body =
        r#"{"document":"plan-b","parts":[{"id":"4","model":"haiku"}],"start":true,"version":3}"#;
    assert_eq!(body_of(&asked), body_of(body));
}

#[test]
fn what_a_phone_decides_says_which_phone() {
    let device = DeviceRef {
        id: "d1".into(),
        name: "Pixel".into(),
    };
    let (run, request) = (ExecutionId::from("r1"), RequestId::from("q1"));
    let signed = |asked: String| {
        let body = asked[asked.find('{').expect("a body")..].to_owned();
        assert!(
            body.contains(r#""device":{"id":"d1","name":"Pixel"}"#),
            "{body}"
        );
        assert!(!body.contains("null"), "{body}");
        body
    };
    let (client, server) = serve("201 Created", r#"{"execution":"r2"}"#);
    let answer = TeamAnswer {
        seen: Some("rev-1".into()),
        device: Some(device.clone()),
        ..TeamAnswer::default()
    };
    client.answer_team(&task(), &answer).unwrap();
    let body = signed(server.join().unwrap());
    assert!(body.contains(r#""seen":"rev-1""#), "{body}");

    let (client, server) = serve("204 No Content", "");
    let of = (&run, "dev-2");
    client
        .choose_for_agent_from(&device, &task(), of, &request, TeamChoice::Restart)
        .unwrap();
    let body = signed(server.join().unwrap());
    assert!(body.contains(r#""request":"q1""#), "{body}");

    let (client, server) = serve("200 OK", "null");
    client
        .settle_versions_from(&device, &task(), &request, &VersionAction::Left)
        .unwrap();
    let body = signed(server.join().unwrap());
    assert!(body.contains(r#""request":"q1""#), "{body}");
}

#[test]
fn a_choice_has_no_answer_to_read() {
    let (run, failure) = (ExecutionId::from("r1"), RequestId::from("q1"));
    let choose = |request| {
        let (client, server) = serve("204 No Content", "");
        let wanted = TeamChoice::LetSupervisor;
        client
            .choose_for_agent(&task(), &run, "dev-3", request, wanted)
            .unwrap();
        server.join().unwrap()
    };
    let asked = choose(Some(&failure));
    assert!(asked.starts_with("POST /api/v1/tasks/t%201/team/dev-3 "));
    let body = r#"{"action":"let_supervisor","execution":"r1","request":"q1"}"#;
    assert_eq!(body_of(&asked), body_of(body));
    // A service that does not name the failure is not told an empty one.
    let body = r#"{"action":"let_supervisor","execution":"r1"}"#;
    assert_eq!(body_of(&choose(None)), body_of(body));
    let (client, server) = serve("204 No Content", "");
    client
        .restart_supervisor(&task(), &run, Some(&failure))
        .unwrap();
    let asked = server.join().unwrap();
    assert!(asked.starts_with("POST /api/v1/tasks/t%201/team/supervisor/restart "));
    assert!(asked.ends_with(r#"{"execution":"r1","request":"q1"}"#));
}

#[test]
fn an_answer_is_about_its_own_versions_only() {
    let shown = WhichVersions::Request("q1".into());
    assert!(shown.is_settled_by(&"q1".into()));
    assert!(!shown.is_settled_by(&"q2".into()));
    let read = WhichVersions::Shared {
        execution: "r1".into(),
        repo: "app".into(),
        path: "a.txt".into(),
        between: None,
    };
    assert!(!read.is_settled_by(&"q1".into()));
}

#[test]
fn versions_are_settled_by_their_request() {
    let (client, server) = serve("200 OK", "null");
    let say = VersionAction::Say {
        text: "Both".into(),
    };
    let request = RequestId::from("q1");
    assert_eq!(client.settle_versions(&task(), &request, &say), Ok(None));
    let asked = server.join().unwrap();
    let body = r#"{"action":"say","request":"q1","text":"Both"}"#;
    assert_eq!(body_of(&asked), body_of(body));
    let (client, _server) = serve("200 OK", r#"{"file":"C:/x/a.txt"}"#);
    let file = client.settle_versions(&task(), &request, &VersionAction::Unite);
    assert_eq!(file.unwrap().unwrap().file.to_str(), Some("C:/x/a.txt"));
}

#[test]
fn a_shared_file_is_asked_by_its_place() {
    let body = r#"{"execution":"r1","repo":"web app","path":"a&b.txt","request":null,
        "left":{"agent":"dev-2","label":null,"said":null,"text":"a","binary":false,"cut":false},
        "right":{"agent":"dev-3","label":null,"said":null,"text":"b","binary":false,"cut":false,
                 "added":[{"from":1,"to":1}]},
        "can_choose":false,"can_say":false,"can_unite":false,"choice":null}"#;
    let (client, server) = serve("200 OK", body);
    let which = WhichVersions::Shared {
        execution: "r1".into(),
        repo: "web app".into(),
        path: "a&b.txt".into(),
        between: Some(("dev-2".into(), "dev-3".into())),
    };
    let view = client.versions(&task(), &which).unwrap();
    assert_eq!(view.right.added.len(), 1);
    let asked = server.join().unwrap();
    let query = "execution=r1&repo=web%20app&path=a%26b.txt&left=dev-2&right=dev-3 ";
    assert!(asked.contains(query), "{asked}");
}
