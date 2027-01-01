use serde_json::json;

use super::*;
use crate::event::{
    AnswerDelivery, DocumentAnswerDelivery, DocumentQuestion, DocumentQuestionAnswered,
    ExecutionEvent, HumanRequestKind, RunOrigin, TaskEvent,
};
use crate::projection::test_util::{Agents, agent_journal, envelopes};
use crate::projection::{ExecutionState, Projection, TASK_POINTS, TaskState};
use crate::{
    Actor, AgentRef, DocumentKind, ExecutionStatus, ItemSpec, ItemStatus, PlanStatus, PlanStep,
    Progress, StepState,
};

const OK: &str = "test result: ok. 12 passed; 0 failed; 0 ignored";
const KO: &str =
    "Exit code 101\nerror[E0308]: x\ntest result: FAILED. 3 passed; 2 failed; 0 ignored";

fn run(script: impl FnOnce(&mut Agents)) -> ExecutionState {
    ExecutionState::replay(&agent_journal(script))
}

/// The task as its journal and its runs tell it. `e1` was launched by the human, `e2` by an
/// agent of `e1`.
fn glance(task: Vec<TaskEvent>, runs: &[(&str, ExecutionState)]) -> TaskGlance {
    let launched = |id: &str| TaskEvent::ExecutionCreated {
        chat: None,
        execution: id.into(),
        project: "p".into(),
        orchestration: "default".into(),
        origin: (id == "e2").then(|| RunOrigin {
            execution: "e1".into(),
            agent: "chief".into(),
            key: "k".into(),
            title: "Run".into(),
            prompt: String::new(),
        }),
    };
    let mut events = vec![TaskEvent::TaskCreated {
        task: "t".into(),
        title: "Task".into(),
        projects: vec![],
        groups: vec![],
        description: String::new(),
        success_criteria: vec![],
        ticket_url: None,
        external_content: false,
    }];
    events.extend(task);
    events.extend(runs.iter().map(|(id, _)| launched(id)));
    let state = TaskState::replay(&envelopes(events));
    let record = state.record.unwrap();
    let states = runs
        .iter()
        .map(|(id, state)| (ExecutionId::from(*id), state));
    let seen = states
        .map(|(id, state)| RunGlance::of(&id, state))
        .collect();
    let status = |id: &ExecutionId| {
        let run = runs.iter().find(|(run, _)| *run == id.as_str());
        run.map(|(_, state)| state.lifecycle)
    };
    let leading = record.leading_execution(status).map(|(id, _)| id.clone());
    TaskGlance::of(&record, &state.documents, seen, leading.as_ref(), None)
}

fn of_run(script: impl FnOnce(&mut Agents)) -> TaskGlance {
    glance(vec![], &[("e1", run(script))])
}

fn steps(list: &[(&str, PlanStatus)]) -> Progress {
    let steps = list.iter().map(|(title, status)| PlanStep {
        result: None,
        title: (*title).into(),
        status: *status,
    });
    Progress::of_steps(steps.collect()).unwrap()
}

fn published(name: &str, kind: DocumentKind, items: &[&str]) -> TaskEvent {
    TaskEvent::DocumentPublished {
        document: name.into(),
        kind,
        title: format!("The {name}"),
        summary: String::new(),
        version: 1,
        by: dev(),
        items: items
            .iter()
            .map(|id| ItemSpec {
                id: (*id).into(),
                title: format!("Item {id}"),
                severity: None,
                waits_for: Vec::new(),
                files: Vec::new(),
            })
            .collect(),
        execution: None,
        step: None,
        code: None,
        questions: vec![],
        tries: vec![],
    }
}

fn item(document: &str, item: &str, status: ItemStatus, by: Actor) -> TaskEvent {
    TaskEvent::ItemUpdated {
        document: document.into(),
        item: item.into(),
        status,
        by,
        note: None,
        agent: None,
    }
}

fn dev() -> Actor {
    Actor::Agent(AgentRef {
        execution: "e1".into(),
        agent: "dev-1".into(),
    })
}

fn point(text: &str) -> TaskEvent {
    TaskEvent::PointAdded {
        text: text.into(),
        review: false,
        replaces: None,
        place: None,
        came_from: None,
        remark: None,
    }
}

#[test]
fn a_task_nobody_launched_knows_nothing() {
    assert_eq!(glance(vec![], &[]), TaskGlance::default());
}

#[test]
fn the_chief_leads_when_it_works_else_the_one_it_waits_for() {
    let start = |j: &mut Agents| {
        j.agent("chief", None);
        j.agent("dev-1", Some("chief"));
        let input = json!({ "command": "rg menu", "description": "Find the menu" });
        j.call("dev-1", "c1", "Bash", input);
    };
    let works = of_run(|j| {
        start(j);
        j.call("chief", "c2", "Read", json!({ "file_path": "a.rs" }));
    });
    assert_eq!(works.lead.unwrap().id, "chief");
    assert_eq!(works.action.unwrap().target.as_deref(), Some("a.rs"));
    assert_eq!(works.agents.len(), 2);

    let waits = of_run(|j| {
        start(j);
        j.call(
            "chief",
            "c2",
            "mcp__honeypot__wait_agent",
            json!({ "agent": "dev-1" }),
        );
    });
    assert_eq!(waits.lead.unwrap().id, "dev-1");
    let action = waits.action.unwrap();
    assert_eq!(action.purpose.as_deref(), Some("Find the menu"));
    let chief = &waits.agents[1];
    assert_eq!(
        (chief.id.as_str(), chief.wait),
        ("chief", Some(WaitReason::Children))
    );
    assert_eq!(chief.wait_for, ["dev-1"]);
    assert_eq!(chief.action, None);
}

#[test]
fn an_agent_that_waits_for_the_human_does_nothing() {
    let seen = of_run(|j| {
        j.agent("dev-1", None);
        j.call("dev-1", "c1", "mcp__honeypot__ask_human", json!({}));
        j.events.push(ExecutionEvent::HumanRequested {
            request: "r".into(),
            step: "build".into(),
            kind: HumanRequestKind::AskHuman,
            prompt: "?".into(),
            agent: Some("dev-1".into()),
            options: Vec::new(),
            missing: Vec::new(),
        });
    });
    assert_eq!(seen.agents[0].wait, Some(WaitReason::Human));
    assert_eq!(
        (seen.action, seen.lead.unwrap().id.as_str()),
        (None, "dev-1")
    );
}

#[test]
fn an_agent_that_ended_is_not_at_work_and_its_facts_stay() {
    let seen = of_run(|j| {
        j.agent("dev-1", None);
        j.agent("dev-2", None);
        j.shell("dev-1", "cargo test", OK, false);
        j.says("dev-1", "All is done.");
        j.write("dev-1", "a.rs");
        j.status("dev-1", AgentRunStatus::Succeeded);
    });
    let agents: Vec<_> = seen.agents.iter().map(|a| a.id.as_str()).collect();
    assert_eq!((agents, seen.more_agents), (vec!["dev-2"], 0));
    assert_eq!(seen.said.unwrap().agent, "dev-1");
    assert_eq!(seen.tests.unwrap().changes_since, 1);
    let files = seen.files.unwrap();
    assert_eq!((files.count, files.exact), (1, false));

    let over = of_run(|j| {
        j.agent("dev-1", None);
        j.events.push(ExecutionEvent::StatusChanged {
            status: ExecutionStatus::Succeeded,
            reason: None,
        });
    });
    assert_eq!((over.agents, over.lead), (vec![], None));
}

#[test]
fn the_latest_agent_end_survives_review_and_resumed_work() {
    let state = run(|j| {
        j.agent("dev", None);
        j.status("dev", AgentRunStatus::Succeeded);
        j.status("dev", AgentRunStatus::Running);
        j.status("dev", AgentRunStatus::Succeeded);
    });
    let last = state.updated_at.unwrap();
    let seen = glance(vec![], &[("e1", state)]);
    assert_eq!(seen.last_agent_end, Some(last));
}

#[test]
fn more_agents_are_only_counted() {
    let seen = of_run(|j| {
        for n in 0..11 {
            j.agent(&format!("dev-{n:02}"), None);
        }
    });
    assert_eq!(
        (seen.agents.len(), seen.more_agents),
        (MAX_GLANCE_AGENTS, 3)
    );
}

#[test]
fn a_test_is_old_when_any_agent_of_the_task_writes_after_it() {
    let one = run(|j| {
        j.agent("chief", None);
        j.write("chief", "a.rs");
        j.shell("chief", "cargo test", KO, true);
    });
    let other = run(|j| {
        j.agent("dev-1", None);
        (0..5).for_each(|_| j.says("dev-1", "Later."));
        j.write("dev-1", "b.rs");
        j.write("dev-1", "b.rs");
    });
    let seen = glance(vec![], &[("e1", one), ("e2", other)]);
    let test = seen.tests.unwrap();
    assert_eq!(
        (test.passed, test.failed, test.changes_since),
        (false, Some(2), 1)
    );
    assert_eq!(seen.files.unwrap().count, 2);
}

#[test]
fn a_hidden_exit_status_leaves_the_last_known_result() {
    let seen = of_run(|j| {
        j.agent("dev-1", None);
        j.shell("dev-1", "cargo test", OK, false);
        j.shell("dev-1", "cargo test || true", "some text", false);
        j.shell("dev-1", "cargo test | tail -1", "some text", false);
        j.shell("dev-1", "cargo test; echo end", "end", false);
    });
    assert_eq!(seen.tests.unwrap().count, Some(12));
    assert_eq!(seen.facts.len(), 1);
    let never = of_run(|j| {
        j.agent("dev-1", None);
        j.shell("dev-1", "cargo test || true", "some text", false);
    });
    assert_eq!((never.tests, never.facts), (None, vec![]));
}

#[test]
fn delegated_progress_beats_idle_plans_and_waiting_parent() {
    use PlanStatus::{Completed, InProgress, Pending};
    let state = run(|j| {
        j.agent("chief", None);
        j.agent("dev", Some("chief"));
        j.progress(
            "chief",
            steps(&[("read", Completed), ("launch", InProgress)]),
        );
        j.call(
            "chief",
            "c",
            "mcp__honeypot__wait_agent",
            json!({"agent":"dev"}),
        );
        j.progress(
            "dev",
            steps(&[
                ("one", Completed),
                ("two", Completed),
                ("three", Completed),
                ("edit", InProgress),
                ("verify", Pending),
            ]),
        );
    });
    let task = vec![
        published("old", DocumentKind::Plan, &["1", "2", "3", "4", "5", "6"]),
        published("other", DocumentKind::Plan, &["1", "2", "3"]),
    ];
    let seen = glance(task, &[("e1", state)]);
    let plan = &seen.plans[0];
    assert_eq!((plan.done, plan.total), (3, 5), "{:?}", seen.plans);
    assert_eq!(plan.current.as_deref(), Some("edit"));
}

#[test]
fn each_plan_keeps_its_own_count() {
    use PlanStatus::{Completed, InProgress, Pending};
    let state = run(|j| {
        j.agent("child", None);
        j.events.pop();
        j.events.pop();
        j.agent("chief", None);
        j.agent("a-child", Some("chief"));
        j.progress("a-child", steps(&[("x", InProgress), ("y", Pending)]));
        j.progress("chief", steps(&[("a", Completed), ("b", InProgress)]));
        j.progress(
            "chief",
            steps(&[("a", Completed), ("b", Completed), ("c", InProgress)]),
        );
    });
    let task = vec![
        published("audit", DocumentKind::Audit, &["F1", "F2"]),
        published("plan", DocumentKind::Plan, &["1", "2", "3"]),
        published("notes", DocumentKind::Report, &[]),
        item("plan", "1", ItemStatus::Done, dev()),
        item("plan", "2", ItemStatus::Doing, dev()),
        published("plan", DocumentKind::Plan, &["1", "4"]),
    ];
    let seen = glance(task, &[("e1", state)]);
    let counts: Vec<_> = seen
        .plans
        .iter()
        .map(|p| {
            (
                p.kind,
                p.owner.as_deref().unwrap(),
                p.done,
                p.doing,
                p.total,
                p.added,
            )
        })
        .collect();
    assert_eq!(
        counts,
        [
            (PlanKind::Plan, "plan", 1, 1, 4, 1),
            (PlanKind::Agent, "chief", 2, 1, 3, 1),
            (PlanKind::Agent, "a-child", 0, 1, 2, 0),
            (PlanKind::Audit, "audit", 0, 0, 2, 0),
        ]
    );
    assert_eq!(seen.plans[0].current.as_deref(), Some("Item 2"));
    assert_eq!(seen.plans[1].current.as_deref(), Some("c"));
}

#[test]
fn a_replaced_plan_starts_at_zero_again() {
    use PlanStatus::{Completed, InProgress, Pending};
    let seen = of_run(|j| {
        j.agent("chief", None);
        j.progress("chief", steps(&[("a", Completed), ("b", InProgress)]));
        j.progress(
            "chief",
            steps(&[("a", Completed), ("b", InProgress), ("c", Pending)]),
        );
        j.progress(
            "chief",
            steps(&[("x", InProgress), ("y", Pending), ("z", Pending)]),
        );
    });
    let plan = &seen.plans[0];
    assert_eq!((plan.done, plan.total, plan.added), (0, 3, 0));
}

#[test]
fn a_recipe_counts_when_several_of_its_steps_work() {
    let recipe = |steps: serde_json::Value| {
        let state = run(|j| {
            j.agent("dev-1", None);
            j.events.push(ExecutionEvent::Started {
                task: "t".into(),
                resolved_config: json!({ "root": { "name": "ship", "steps": steps } }),
            });
            j.events.push(ExecutionEvent::StepStateChanged {
                step: "plan".into(),
                state: StepState::Succeeded,
                reason: None,
            });
        });
        glance(vec![], &[("e1", state)]).plans
    };
    let agent = |id: &str| json!({ "id": id, "type": "agent" });
    let gate = json!({ "id": "review", "type": "human_gate" });
    let plans = recipe(json!([agent("plan"), agent("build"), gate]));
    let [plan] = plans.as_slice() else {
        panic!("{plans:?}");
    };
    assert_eq!(
        (plan.kind, plan.owner.as_deref()),
        (PlanKind::Recipe, Some("ship"))
    );
    assert_eq!((plan.done, plan.doing, plan.total), (1, 1, 3));
    assert_eq!(plan.current.as_deref(), Some("build"));
    assert_eq!(recipe(json!([agent("build"), gate])), []);
}

#[test]
fn points_are_counted_by_what_is_left_to_do() {
    let id = |n: u64| (n + 1).to_string();
    let mut task: Vec<_> = (1..=7).map(|n| point(&format!("Point {n}"))).collect();
    task.push(item(TASK_POINTS, &id(1), ItemStatus::Done, dev()));
    task.push(item(TASK_POINTS, &id(2), ItemStatus::Doing, dev()));
    task.push(item(TASK_POINTS, &id(3), ItemStatus::Dropped, Actor::Human));
    let count = |points: &PointCount| (points.todo, points.doing, points.to_check, points.closed);
    // Nobody works: the point an agent had begun is to be given again.
    let stopped = glance(task.clone(), &[]).points;
    assert_eq!(count(&stopped), (5, 0, 1, 1));
    let works = run(|j| j.agent("dev-1", None));
    let points = glance(task, &[("e1", works)]).points;
    assert_eq!(count(&points), (4, 1, 1, 1));
    let next: Vec<_> = points
        .next
        .iter()
        .map(|p| (p.number, p.text.as_str()))
        .collect();
    assert_eq!(next, [(4, "Point 4"), (5, "Point 5"), (6, "Point 6")]);
    assert_eq!(points.next[0].id, 5);
}

#[test]
fn the_latest_facts_come_first() {
    let state = run(|j| {
        j.agent("dev-1", None);
        j.shell("dev-1", "cargo test", OK, false);
        j.shell("dev-1", "cargo test", KO, true);
        j.shell("dev-1", "cargo test", KO, true);
        (0..10).for_each(|_| j.says("dev-1", "Later."));
        j.shell("dev-1", "cargo test", OK, false);
        j.shell("dev-1", "cargo test", OK, false);
    });
    let task = vec![
        point("The menu"),
        published("plan", DocumentKind::Plan, &["1"]),
        item("plan", "1", ItemStatus::Done, dev()),
        item(TASK_POINTS, "2", ItemStatus::Done, dev()),
        // What the human ticks is no news to them.
        item("plan", "1", ItemStatus::Verified, Actor::Human),
    ];
    let seen = glance(task, &[("e1", state)]);
    let kinds: Vec<_> = seen.facts.iter().map(|f| f.kind.clone()).collect();
    assert_eq!(kinds.len(), MAX_FACTS);
    assert_eq!(kinds[0], FactKind::TestsPassed { count: Some(12) });
    assert_eq!(kinds[1], FactKind::TestsFailed { failed: Some(2) });
    assert!(kinds.contains(&FactKind::PointDone {
        number: 1,
        text: "The menu".into()
    }));
    assert!(kinds.contains(&FactKind::StepDone {
        text: "Item 1".into()
    }));
    assert!(seen.facts.is_sorted_by(|a, b| a.at >= b.at));
}

#[test]
fn an_undone_step_is_no_fact() {
    let task = vec![
        published("plan", DocumentKind::Plan, &["1"]),
        item("plan", "1", ItemStatus::Done, dev()),
        item("plan", "1", ItemStatus::Todo, Actor::Human),
    ];
    let facts = glance(task, &[]).facts;
    assert!(
        matches!(facts.as_slice(), [f] if matches!(f.kind, FactKind::DocumentPublished { .. })),
        "{facts:?}"
    );
}

fn asks(document: &str, questions: &[&str]) -> TaskEvent {
    let mut event = published(document, DocumentKind::Report, &[]);
    if let TaskEvent::DocumentPublished { questions: q, .. } = &mut event {
        *q = questions
            .iter()
            .map(|text| DocumentQuestion {
                id: (*text).into(),
                text: format!(" {text} "),
                why: String::new(),
                options: vec![],
                recommended: None,
            })
            .collect();
    }
    event
}

fn answered(document: &str, question: &str) -> TaskEvent {
    TaskEvent::DocumentQuestionAnswered(DocumentQuestionAnswered {
        document: document.into(),
        question: question.into(),
        option: None,
        text: Some("Yes".into()),
        by: Actor::Human,
    })
}

fn sent(document: &str, question: &str, status: AnswerDelivery) -> TaskEvent {
    TaskEvent::DocumentAnswerDelivery(DocumentAnswerDelivery {
        document: document.into(),
        question: question.into(),
        to: AgentRef {
            execution: "e1".into(),
            agent: "dev-1".into(),
        },
        message: "m1".into(),
        status,
        moving: false,
    })
}

fn asked_by_dev(prompt: &str) -> ExecutionState {
    run(|j| {
        j.agent("dev-1", None);
        j.events.push(ExecutionEvent::HumanRequested {
            request: "r".into(),
            step: "build".into(),
            kind: HumanRequestKind::AskHuman,
            prompt: prompt.into(),
            agent: Some("dev-1".into()),
            options: Vec::new(),
            missing: Vec::new(),
        });
    })
}

#[test]
fn the_questions_of_the_documents_count_until_they_are_answered() {
    let ask = || {
        vec![
            asks("audit", &["Keep it?", "Which icons?"]),
            asks("plan", &["Now or later?"]),
        ]
    };
    let count = |more: Vec<TaskEvent>| {
        let mut events = ask();
        events.extend(more);
        glance(events, &[]).questions
    };
    let all = count(vec![]);
    assert_eq!((all.count, all.first.as_deref()), (3, Some("Keep it?")));
    let left = count(vec![answered("audit", "Keep it?")]);
    assert_eq!(
        (left.count, left.first.as_deref()),
        (2, Some("Which icons?"))
    );
    // Taken back before an agent read it: it waits again.
    let with = |status| {
        count(vec![
            answered("plan", "Now or later?"),
            sent("plan", "Now or later?", status),
        ])
    };
    assert_eq!(with(AnswerDelivery::Waiting).count, 2);
    assert_eq!(with(AnswerDelivery::Removed).count, 3);
    // The last version does not ask them any more.
    assert_eq!(count(vec![asks("audit", &[])]).count, 1);
}

#[test]
fn a_question_also_asked_in_the_conversation_is_only_a_request() {
    let seen = |prompt: &str| {
        let ask = vec![asks("audit", &["Keep it?", "Which icons?"])];
        glance(ask, &[("e1", asked_by_dev(prompt))]).questions
    };
    let left = seen("keep  it\nIt weighs 40 KB.");
    assert_eq!(
        (left.count, left.first.as_deref()),
        (1, Some("Which icons?"))
    );
    assert_eq!(seen("Something else?").count, 2);
}

#[test]
fn the_question_of_a_step_is_not_the_one_of_a_document() {
    let step = run(|j| {
        j.events.push(ExecutionEvent::HumanRequested {
            request: "r".into(),
            step: "build".into(),
            kind: HumanRequestKind::Question,
            prompt: "Keep it?".into(),
            agent: None,
            options: Vec::new(),
            missing: Vec::new(),
        });
    });
    let ask = vec![asks("audit", &["Keep it?"])];
    assert_eq!(glance(ask, &[("e1", step)]).questions.count, 1);
}

#[test]
fn an_agent_that_talks_again_after_the_end_is_at_work() {
    let seen = of_run(|j| {
        j.agent("dev-1", None);
        j.agent("dev-2", None);
        j.events.push(ExecutionEvent::StatusChanged {
            status: ExecutionStatus::Succeeded,
            reason: None,
        });
        j.status("dev-1", AgentRunStatus::Running);
        j.events.push(ExecutionEvent::HumanRequested {
            request: "r".into(),
            step: "build".into(),
            kind: HumanRequestKind::AskHuman,
            prompt: "?".into(),
            agent: Some("dev-1".into()),
            options: Vec::new(),
            missing: Vec::new(),
        });
    });
    let agents: Vec<_> = seen.agents.iter().map(|a| a.id.as_str()).collect();
    assert_eq!(agents, ["dev-1"]);
    assert_eq!(seen.agents[0].wait, Some(WaitReason::Human));
}

#[test]
fn a_question_answered_without_a_plan_keeps_the_one_of_before() {
    let steps_done = |answered: bool, new_plan: bool| {
        let seen = of_run(|j| {
            j.agent("dev-1", None);
            let list = [
                ("Read", PlanStatus::Completed),
                ("Test", PlanStatus::Completed),
            ];
            j.progress("dev-1", steps(&list));
            j.events.push(ExecutionEvent::AgentPlanReset {
                step: "s".into(),
                agent: "dev-1".into(),
                message: "m1".into(),
            });
            if new_plan {
                j.progress("dev-1", steps(&[("Fix", PlanStatus::Completed)]));
            }
            if answered {
                j.events.push(ExecutionEvent::AgentTurnCompleted {
                    step: "s".into(),
                    agent: "dev-1".into(),
                    usage: None,
                });
            }
        });
        seen.plans.first().map(|plan| (plan.done, plan.total))
    };
    assert_eq!(steps_done(false, false), None, "it reads the question");
    assert_eq!(steps_done(true, false), Some((2, 2)));
    assert_eq!(steps_done(true, true), Some((1, 1)));
}

/// Before version 4, no event finishes a plan: the last step stays the current one.
#[test]
fn the_success_of_an_agent_finishes_its_plan_only_in_an_older_journal() {
    let done = |new_request: bool| {
        let seen = of_run(|j| {
            j.agent("dev-1", None);
            if new_request {
                j.events.push(ExecutionEvent::AgentPlanReset {
                    step: "s".into(),
                    agent: "dev-1".into(),
                    message: "m1".into(),
                });
            }
            let list = [
                ("Read", PlanStatus::Completed),
                ("Test", PlanStatus::InProgress),
            ];
            j.progress("dev-1", steps(&list));
            j.status("dev-1", AgentRunStatus::Succeeded);
            j.events.push(ExecutionEvent::StatusChanged {
                status: ExecutionStatus::Succeeded,
                reason: None,
            });
        });
        (seen.plans[0].done, seen.plans[0].doing)
    };
    assert_eq!(done(false), (2, 0));
    assert_eq!(done(true), (1, 1), "this turn was cut");
}
