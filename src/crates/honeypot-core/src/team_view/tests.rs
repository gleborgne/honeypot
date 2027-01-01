use super::*;
use crate::event::team::{HandBack, TeamEvent, Versions};
use crate::projection::Projection;
use crate::projection::test_util::{Agents, agent_journal};
use crate::{Actor, AgentRef, FileVersion, ItemRecord, Progress, RunsOn};

const RUN: &str = "run";

fn item(id: &str, agent: &str, status: ItemStatus) -> ItemRecord {
    ItemRecord {
        id: id.into(),
        aliases: Vec::new(),
        title: format!("Do {id}"),
        severity: None,
        waits_for: Vec::new(),
        files: Vec::new(),
        status,
        agent: Some(AgentRef {
            execution: RUN.into(),
            agent: agent.into(),
        }),
        done_by: None,
        log: Vec::new(),
        updated_at: Timestamp::UNIX_EPOCH,
    }
}

fn plan(items: Vec<ItemRecord>) -> BTreeMap<String, DocumentRecord> {
    let record = DocumentRecord {
        kind: crate::DocumentKind::Plan,
        title: "Plan".into(),
        summary: String::new(),
        version: 1,
        author: Actor::Human,
        updated_by: Actor::Human,
        created_at: Timestamp::UNIX_EPOCH,
        updated_at: Timestamp::UNIX_EPOCH,
        items,
        added: 0,
        versions: Vec::new(),
        questions: Vec::new(),
        tries: Vec::new(),
    };
    BTreeMap::from([("plan".to_owned(), record)])
}

fn seen(
    items: Vec<ItemRecord>,
    script: impl FnOnce(&mut Agents),
) -> (Option<TeamView>, ExecutionState) {
    let events = agent_journal(script);
    let mut state = ExecutionState::default();
    for event in &events {
        state.apply(event);
    }
    let profiles = |name: &str| {
        Some(TeamAgent {
            profile: name.to_owned(),
            harness: Some(HarnessKind::Claude),
            model: Some("sonnet".into()),
        })
    };
    let now = Timestamp::from_second(1_900_000_000).unwrap();
    let run = ExecutionId::from(RUN);
    let view = TeamView::of(&run, &events, &state, &plan(items), &profiles, now);
    (view, state)
}

fn team(j: &mut Agents) {
    j.agent("dev-1", None);
    j.agent("dev-2", Some("dev-1"));
    j.agent("dev-3", Some("dev-1"));
}

fn fails(j: &mut Agents, agent: &str) {
    j.events.push(ExecutionEvent::Team(TeamEvent::Down {
        agent: agent.into(),
        reason: "The database does not answer".into(),
    }));
    j.events.push(ExecutionEvent::HumanRequested {
        step: "build".into(),
        request: format!("about-{agent}").into(),
        kind: HumanRequestKind::StepFailure,
        prompt: "What now?".into(),
        options: Vec::new(),
        agent: Some(agent.into()),
        missing: Vec::new(),
    });
}

fn chooses(j: &mut Agents, agent: &str, choice: TeamChoice) {
    j.events.push(ExecutionEvent::Team(TeamEvent::Chosen {
        agent: agent.into(),
        choice,
    }));
}

fn member<'a>(view: &'a TeamView, id: &str) -> &'a TeamMember {
    view.agents.iter().find(|a| a.id == id).unwrap()
}

#[test]
fn an_agent_alone_is_no_team() {
    assert_eq!(seen(Vec::new(), |j| j.agent("dev-1", None)).0, None);
}

#[test]
fn each_agent_has_its_items_and_what_it_does() {
    let items = vec![
        item("P1", "dev-2", ItemStatus::Done),
        item("P2", "dev-2", ItemStatus::Doing),
        item("P3", "dev-3", ItemStatus::Dropped),
        item("P4", "dev-3", ItemStatus::Doing),
    ];
    let (view, _) = seen(items, |j| {
        team(j);
        let step = Some("Runs the tests".to_owned());
        j.progress(
            "dev-3",
            Progress {
                finished: false,
                current: 1,
                step,
                total: None,
                steps: Vec::new(),
            },
        );
        j.events.push(ExecutionEvent::Team(TeamEvent::HandedBack {
            agent: "dev-2".into(),
            hand_back: HandBack {
                done: vec!["42 texts".into()],
                ..HandBack::default()
            },
        }));
    });
    let view = view.unwrap();
    assert_eq!(view.supervisor.as_deref(), Some("dev-1"));
    assert!(!view.planned && !view.over && !view.without_supervisor);
    let (two, three) = (member(&view, "dev-2"), member(&view, "dev-3"));
    assert_eq!((two.done, two.total), (1, 2));
    assert_eq!(two.current.as_deref(), Some("Do P2"));
    assert_eq!(two.agent.model.as_deref(), Some("sonnet"));
    let said = &two.hand_back.as_ref().unwrap().hand_back;
    assert_eq!(said.done, ["42 texts"]);
    assert_eq!((three.done, three.total), (0, 2));
    // What the agent says it does is closer than the title of its items.
    assert_eq!(three.current.as_deref(), Some("Runs the tests"));
    assert!(member(&view, "dev-1").leads && !two.leads);
}

#[test]
fn the_default_model_of_a_harness_is_not_the_one_of_the_profile() {
    let model = |runs_on: RunsOn, session: Option<HarnessKind>| {
        let (view, _) = seen(Vec::new(), |j| {
            team(j);
            j.agent("dev-4", Some("dev-1"));
            let at = j.events.len() - 2;
            if let ExecutionEvent::AgentRegistered { runs_on: r, .. } = &mut j.events[at] {
                *r = runs_on;
            }
            if let Some(harness) = session {
                j.session("dev-4", harness);
            }
        });
        member(&view.unwrap(), "dev-4").agent.model.clone()
    };
    let on = |harness| RunsOn {
        harness: Some(harness),
        ..RunsOn::default()
    };
    assert_eq!(model(on(HarnessKind::Codex), None), None);
    assert_eq!(model(RunsOn::default(), Some(HarnessKind::Codex)), None);
    // Nothing says it left its model.
    let profile = Some("sonnet".to_owned());
    assert_eq!(model(on(HarnessKind::Claude), None), profile);
    assert_eq!(model(RunsOn::default(), None), profile);
}

#[test]
fn a_failed_agent_leaves_three_choices_and_its_supervisor_two() {
    let items = || {
        vec![
            item("P1", "dev-2", ItemStatus::Done),
            item("P2", "dev-2", ItemStatus::Doing),
        ]
    };
    let down = |view: Option<TeamView>, id: &str| {
        let view = view.unwrap();
        member(&view, id).down.clone().unwrap()
    };
    let (view, _) = seen(items(), |j| {
        team(j);
        fails(j, "dev-2");
        fails(j, "dev-1");
    });
    let two = down(view.clone(), "dev-2");
    assert_eq!(two.remaining, 1);
    assert_eq!(two.request, Some("about-dev-2".into()));
    // Its supervisor failed too: nobody can take care of it.
    let without = [TeamChoice::Restart, TeamChoice::WithoutIt];
    assert_eq!(two.choices, without);
    assert_eq!(down(view, "dev-1").choices, without);

    let (view, _) = seen(items(), |j| {
        team(j);
        fails(j, "dev-2");
    });
    assert_eq!(down(view, "dev-2").choices.len(), 3);

    let (view, _) = seen(items(), |j| {
        team(j);
        fails(j, "dev-1");
        chooses(j, "dev-1", TeamChoice::WithoutIt);
    });
    assert!(view.as_ref().unwrap().without_supervisor);
    assert!(down(view, "dev-1").choices.is_empty());
}

#[test]
fn versions_are_open_until_the_human_chooses() {
    let found = |j: &mut Agents| {
        team(j);
        let side = |agent: Option<&str>| FileVersion {
            agent: agent.map(str::to_owned),
            rev: "abc".into(),
        };
        let versions = Versions {
            request: "v".into(),
            repo: "app".into(),
            path: "a.rs".into(),
            worktree: "two".into(),
            left: side(None),
            right: side(Some("dev-2")),
            base: None,
            alone: false,
        };
        let event = TeamEvent::VersionsFound(versions);
        j.events.push(ExecutionEvent::Team(event));
        j.events.push(ExecutionEvent::HumanRequested {
            step: "build".into(),
            request: "v".into(),
            kind: HumanRequestKind::AskHuman,
            prompt: "Two versions".into(),
            options: Vec::new(),
            agent: Some("dev-1".into()),
            missing: Vec::new(),
        });
    };
    let open = seen(Vec::new(), found).0.unwrap().versions;
    assert!(open[0].open);
    assert_eq!(open[0].right.as_deref(), Some("dev-2"));
    let chosen = seen(Vec::new(), |j| {
        found(j);
        let choice = VersionChoice::Right;
        let request = "v".into();
        let event = TeamEvent::VersionChosen { request, choice };
        j.events.push(ExecutionEvent::Team(event));
    });
    let chosen = chosen.0.unwrap().versions;
    assert!(!chosen[0].open);
    assert_eq!(chosen[0].choice, Some(VersionChoice::Right));
}

#[test]
fn the_last_supervisor_leads() {
    let (view, _) = seen(Vec::new(), |j| {
        for (id, parent) in [
            ("dev-2", None),
            ("dev-3", Some("dev-2")),
            ("dev-10", None),
            ("dev-11", Some("dev-10")),
        ] {
            j.agent(id, parent);
        }
    });
    assert_eq!(view.unwrap().supervisor.as_deref(), Some("dev-10"));
}
