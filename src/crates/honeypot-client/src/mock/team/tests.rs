use super::*;
use crate::ServiceClient;
use crate::board::BoardClient;
use crate::team::PartModel;

fn story() -> TaskId {
    TASK.into()
}

#[test]
fn every_scene_has_its_task() {
    let scenes = [
        ("team-proposal", false),
        ("team-proposal-idle", false),
        ("team", true),
        ("team-three", true),
        ("team-failed", true),
        ("team-supervisor", true),
        ("team-versions", true),
        ("team-alone", true),
        ("team-over", true),
        ("team-none", false),
    ];
    for (name, team) in scenes {
        let case = MockTeam::of_screen(name).expect(name);
        let client = MockClient::new().with_team(case);
        let view = client.team(&story(), None).unwrap();
        assert_eq!(view.is_some(), team, "{name}");
        let offered = client.team_proposal(&story()).unwrap();
        let glance = client.board_task(&story()).unwrap().glance;
        assert_eq!(
            glance.team_offered,
            offered.map(|o| o.parts.len() as u32),
            "{name}"
        );
        let runs = client.task_agents(&story()).unwrap();
        assert_eq!(runs[0].agents.len(), if team { 4 } else { 1 }, "{name}");
    }
    assert_eq!(MockTeam::of_screen("team-nope"), None);
    // The other demos have no team.
    let other = MockClient::new();
    assert_eq!(other.team(&story(), None).unwrap(), None);
}

#[test]
fn a_team_starts_with_the_models_that_were_picked() {
    let client = MockClient::new().with_team(MockTeam::Proposal);
    let plan = client.team_proposal(&story()).unwrap().unwrap().document;
    let answer = TeamAnswer {
        start: true,
        document: Some(plan),
        version: Some(1),
        parts: vec![PartModel {
            id: "1".into(),
            model: "opus".into(),
        }],
        ..TeamAnswer::default()
    };
    // Another plan that is at its first version too.
    let mut other = answer.clone();
    other.document = Some("other-plan".into());
    let changed = client.answer_team(&story(), &other).unwrap_err();
    assert_eq!(changed, refused("team_plan_changed"));
    client.answer_team(&story(), &answer).unwrap();
    let view = client.team(&story(), None).unwrap().unwrap();
    assert_eq!(view.agents[2].agent.model.as_deref(), Some("opus"));
    assert_eq!(client.team_proposal(&story()).unwrap(), None);
    let again = client.answer_team(&story(), &answer).unwrap_err();
    assert_eq!(again, refused("no_team_proposal"));
}

#[test]
fn the_plan_and_the_agents_can_be_opened() {
    let offered = MockClient::new().with_team(MockTeam::Proposal);
    let plan = offered.team_proposal(&story()).unwrap().unwrap().document;
    assert!(offered.document(&story(), &plan).is_ok());
    let client = MockClient::new().with_team(MockTeam::Working);
    let view = client.team(&story(), None).unwrap().unwrap();
    for agent in &view.agents {
        let talk = client.transcript(&view.execution, &agent.id).unwrap();
        assert!(!talk.entries.is_empty(), "{}", agent.id);
    }
}

#[test]
fn an_agent_that_failed_is_settled_once() {
    let client = MockClient::new().with_team(MockTeam::Failed);
    let run = exec_id(TASK);
    let choose = |request: &str, choice| {
        let request = RequestId::from(request);
        client.choose_for_agent(&story(), &run, SERVICE, Some(&request), choice)
    };
    // The human read an older failure of the same agent.
    let older = choose("req-before", TeamChoice::Restart).unwrap_err();
    assert_eq!(older, refused("agent_not_down"));
    choose("req-service", TeamChoice::LetSupervisor).unwrap();
    assert_eq!(
        choose("req-service", TeamChoice::Restart).unwrap_err(),
        refused("agent_not_down")
    );
    let stopped = MockClient::new().with_team(MockTeam::SupervisorStopped);
    let failure = RequestId::from("req-superviseur");
    stopped
        .restart_supervisor(&story(), &run, Some(&failure))
        .unwrap();
    let view = stopped.team(&story(), None).unwrap().unwrap();
    assert_eq!(view.agents[0].status, AgentRunStatus::Running);
    let cards = stopped.kanban().unwrap();
    assert_eq!(cards[0].status, Some(ExecutionStatus::Running));
}

#[test]
fn the_human_unites_only_when_nobody_leads() {
    let request = RequestId::from(VERSIONS);
    let which = WhichVersions::Request(request.clone());
    let client = MockClient::new().with_team(MockTeam::TwoVersions);
    let settle = |action| client.settle_versions(&story(), &request, &action);
    assert!(client.versions(&story(), &which).unwrap().can_say);
    assert_eq!(
        settle(VersionAction::Unite).unwrap_err(),
        refused("supervisor_unites")
    );
    settle(VersionAction::Left).unwrap();
    let view = client.versions(&story(), &which).unwrap();
    assert!(!view.can_choose);
    assert_eq!(view.choice, Some(VersionChoice::Left));

    let client = MockClient::new().with_team(MockTeam::Alone);
    let settle = |action| client.settle_versions(&story(), &request, &action);
    assert!(client.versions(&story(), &which).unwrap().can_unite);
    let early = settle(VersionAction::United).unwrap_err();
    assert_eq!(early, refused("nothing_to_unite"));
    assert!(settle(VersionAction::Unite).unwrap().is_some());
    let marks = settle(VersionAction::United).unwrap_err();
    assert_eq!(marks, refused("versions_not_united"));
    assert_eq!(settle(VersionAction::United).unwrap(), None);
    assert!(client.team(&story(), None).unwrap().unwrap().over);
}
