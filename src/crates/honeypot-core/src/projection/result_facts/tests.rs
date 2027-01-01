use super::*;
use crate::event::{
    AnswerDelivery, DocumentAnswerDelivery, DocumentQuestionAnswered, EventEnvelope,
    ExecutionEvent, RunOrigin, TaskEvent,
};
use crate::projection::Projection;
use crate::projection::test_util::{Agents, agent_journal, envelopes};
use crate::{AgentRef, DocumentQuestion};

/// The times of the runs and of the task are on one line: minutes after the start.
fn at(minutes: i64) -> Timestamp {
    Timestamp::from_second(1_800_000_000 + minutes * 60).unwrap()
}

/// A run whose events all happen at `minutes`.
fn run(minutes: i64, script: impl FnOnce(&mut Agents)) -> ExecutionState {
    let mut events: Vec<EventEnvelope<ExecutionEvent>> = agent_journal(script);
    for event in &mut events {
        event.ts = at(minutes);
    }
    ExecutionState::replay(&events)
}

fn over(minutes: i64, status: ExecutionStatus, script: impl FnOnce(&mut Agents)) -> ExecutionState {
    run(minutes, |r| {
        script(r);
        r.events.push(ExecutionEvent::StatusChanged {
            status,
            reason: Some("the tests never pass".into()),
        });
    })
}

struct Task(Vec<(i64, TaskEvent)>);

impl Task {
    fn new() -> Self {
        Self(vec![(
            0,
            TaskEvent::TaskCreated {
                task: "t".into(),
                title: "Task".into(),
                projects: vec![],
                groups: vec![],
                description: String::new(),
                success_criteria: vec![],
                ticket_url: None,
                external_content: false,
            },
        )])
    }

    fn launched(mut self, minutes: i64, id: &str, from: Option<&str>) -> Self {
        let event = TaskEvent::ExecutionCreated {
            chat: None,
            execution: id.into(),
            project: "p".into(),
            orchestration: "default".into(),
            origin: from.map(|from| RunOrigin {
                execution: from.into(),
                agent: "chief".into(),
                key: "k".into(),
                title: "Run".into(),
                prompt: String::new(),
            }),
        };
        self.0.push((minutes, event));
        self
    }

    fn document(
        self,
        minutes: i64,
        name: &str,
        kind: DocumentKind,
        version: u32,
        by: &str,
    ) -> Self {
        self.asking(minutes, name, kind, version, by, &[])
    }

    /// `by`: `e1/chief`, or `human`.
    fn asking(
        mut self,
        minutes: i64,
        name: &str,
        kind: DocumentKind,
        version: u32,
        by: &str,
        questions: &[&str],
    ) -> Self {
        let by = by.split_once('/').map_or(Actor::Human, |(run, agent)| {
            Actor::Agent(AgentRef {
                execution: run.into(),
                agent: agent.into(),
            })
        });
        let event = TaskEvent::DocumentPublished {
            document: name.into(),
            kind,
            title: name.to_uppercase(),
            summary: String::new(),
            version,
            by,
            items: vec![],
            execution: None,
            step: None,
            code: None,
            tries: vec![],
            questions: questions
                .iter()
                .map(|id| DocumentQuestion {
                    id: (*id).into(),
                    text: "Which one?".into(),
                    why: String::new(),
                    options: vec![],
                    recommended: None,
                })
                .collect(),
        };
        self.0.push((minutes, event));
        self
    }

    fn state(self) -> TaskState {
        let (minutes, events): (Vec<_>, Vec<_>) = self.0.into_iter().unzip();
        let mut events = envelopes(events);
        for (event, minutes) in events.iter_mut().zip(minutes) {
            event.ts = at(minutes);
        }
        TaskState::replay(&events)
    }
}

fn facts(state: &TaskState, target: Option<&str>, runs: &[(&str, ExecutionState)]) -> ResultFacts {
    versioned(state, target, None, runs)
}

fn versioned(
    state: &TaskState,
    target: Option<&str>,
    version: Option<u32>,
    runs: &[(&str, ExecutionState)],
) -> ResultFacts {
    let read: Vec<RunResult> = runs
        .iter()
        .map(|(id, state)| RunResult::of(&ExecutionId::from(*id), state))
        .collect();
    let status = |id: &ExecutionId| {
        let run = runs.iter().find(|(run, _)| *run == id.as_str());
        run.map(|(_, state)| state.lifecycle)
    };
    let leading = state.record.as_ref().unwrap().leading_execution(status);
    let leading = leading.map(|(id, _)| id.clone());
    let target = ResultTarget {
        task: "t".into(),
        execution: target.map(Into::into),
        version,
    };
    ResultFacts::of(state, target, &read, leading.as_ref(), None, |_| false)
}

fn shown(facts: &ResultFacts) -> Option<(&str, u32)> {
    let document = facts.document.as_ref()?;
    Some((&document.name, document.version))
}

fn works(minutes: i64) -> ExecutionState {
    run(minutes, |r| r.agent("chief", None))
}

#[test]
fn two_variants_at_once_are_two_results() {
    let state = Task::new()
        .launched(1, "a", None)
        .launched(1, "b", None)
        .document(5, "synthesis", DocumentKind::Report, 1, "a/chief")
        .document(6, "synthesis", DocumentKind::Report, 2, "b/chief")
        .document(7, "synthesis", DocumentKind::Report, 3, "a/chief")
        .state();
    let runs = [("a", works(5)), ("b", works(6))];
    assert_eq!(
        shown(&facts(&state, Some("a"), &runs)),
        Some(("synthesis", 3))
    );
    assert_eq!(
        shown(&facts(&state, Some("b"), &runs)),
        Some(("synthesis", 2))
    );
    // A version of the other variant is not a result of this one.
    assert_eq!(
        shown(&versioned(&state, Some("a"), Some(1), &runs)),
        Some(("synthesis", 1))
    );
    assert_eq!(shown(&versioned(&state, Some("a"), Some(2), &runs)), None);
    // Without a run asked for: the one that leads, named in the answer.
    let led = facts(&state, None, &runs);
    assert_eq!(led.target.execution, Some("b".into()));
    assert_eq!(shown(&led), Some(("synthesis", 2)));
}

#[test]
fn a_variant_without_a_document_shows_none_and_its_last_words() {
    let state = Task::new()
        .launched(1, "a", None)
        .launched(1, "b", None)
        .document(5, "synthesis", DocumentKind::Report, 1, "a/chief")
        .state();
    let quiet = run(5, |r| {
        r.agent("chief", None);
        r.says("chief", "The menu is fixed.");
        r.turn_over("chief");
    });
    let facts = facts(&state, Some("b"), &[("a", works(5)), ("b", quiet)]);
    assert_eq!((shown(&facts), facts.stale, facts.work), (None, None, None));
    assert_eq!(facts.said.unwrap().text, "The menu is fixed.");
}

#[test]
fn the_synthesis_of_the_chief_comes_before_the_papers_of_its_team() {
    let state = Task::new()
        .launched(1, "a", None)
        .launched(2, "below", Some("a"))
        .document(3, "plan", DocumentKind::Plan, 1, "a/chief")
        .document(4, "synthesis", DocumentKind::Report, 1, "a/chief")
        .document(5, "check", DocumentKind::Report, 1, "a/dev")
        .document(6, "details", DocumentKind::Report, 1, "below/chief")
        .state();
    let team = run(3, |r| {
        r.agent("chief", None);
        r.agent("dev", Some("chief"));
    });
    let runs = [("a", team), ("below", works(3))];
    assert_eq!(
        shown(&facts(&state, Some("a"), &runs)),
        Some(("synthesis", 1))
    );

    // Only a run it started published something.
    let state = Task::new()
        .launched(1, "a", None)
        .launched(2, "below", Some("a"))
        .document(6, "details", DocumentKind::Report, 1, "below/chief")
        .state();
    assert_eq!(
        shown(&facts(&state, Some("a"), &runs)),
        Some(("details", 1))
    );
}

#[test]
fn a_document_is_old_once_the_code_moved_under_it() {
    let state = Task::new()
        .launched(1, "a", None)
        .launched(1, "b", None)
        .document(10, "synthesis", DocumentKind::Report, 1, "a/chief")
        .launched(20, "c", None)
        .state();
    let writes = |minutes, files: &[&str]| {
        run(minutes, |r| {
            r.agent("chief", None);
            for file in files {
                r.write("chief", file);
            }
        })
    };
    let before = [
        ("a", writes(5, &["src/a.rs"])),
        ("b", writes(15, &["src/b.rs"])),
    ];
    let fresh = facts(&state, Some("a"), &before);
    assert_eq!(
        fresh.stale,
        Some(0),
        "a variant has its own copy of the code"
    );
    assert_eq!(fresh.work, Some(WorkKind::Correction));

    let after = [
        ("a", writes(12, &["src/a.rs", "synthesis.md"])),
        ("b", writes(15, &["src/b.rs"])),
        ("c", writes(21, &["src/a.rs", "src/c.rs"])),
    ];
    assert_eq!(facts(&state, Some("a"), &after).stale, Some(2));
}

#[test]
fn each_kind_of_work_shows_its_own_things_first() {
    let with = |kind| {
        Task::new()
            .launched(1, "a", None)
            .document(5, "doc", kind, 1, "a/chief")
            .state()
    };
    let work = |kind, run: ExecutionState| facts(&with(kind), Some("a"), &[("a", run)]).work;
    assert_eq!(
        work(DocumentKind::Report, works(3)),
        Some(WorkKind::Analysis)
    );
    assert_eq!(work(DocumentKind::Audit, works(3)), Some(WorkKind::Audit));
    assert_eq!(work(DocumentKind::Plan, works(3)), Some(WorkKind::Plan));
    let wrote = || {
        run(3, |r| {
            r.agent("chief", None);
            r.write("chief", "src/a.rs");
        })
    };
    assert_eq!(
        work(DocumentKind::Plan, wrote()),
        Some(WorkKind::Correction)
    );

    let failed = over(3, ExecutionStatus::Failed, |r| r.agent("chief", None));
    let facts = facts(&with(DocumentKind::Report), Some("a"), &[("a", failed)]);
    assert_eq!(facts.work, Some(WorkKind::Failure));
    let failure = facts.failure.unwrap();
    assert_eq!(failure.reason.as_deref(), Some("the tests never pass"));
    assert!(!failure.checkpoint);
}

#[test]
fn the_questions_of_the_other_variant_are_not_counted() {
    let state = Task::new()
        .launched(1, "a", None)
        .launched(1, "b", None)
        .asking(5, "one", DocumentKind::Report, 1, "a/chief", &["q1", "q2"])
        .asking(6, "two", DocumentKind::Report, 1, "b/chief", &["q1"])
        .state();
    let runs = [("a", works(5)), ("b", works(6))];
    assert_eq!(facts(&state, Some("a"), &runs).questions.open, 2);
    assert_eq!(facts(&state, Some("b"), &runs).questions.open, 1);
}

fn said(minutes: i64, state: Task, event: TaskEvent) -> Task {
    let mut state = state;
    state.0.push((minutes, event));
    state
}

#[test]
fn an_answer_taken_back_leaves_its_question_open() {
    let asked = Task::new().launched(1, "a", None).asking(
        5,
        "one",
        DocumentKind::Report,
        1,
        "a/chief",
        &["q1"],
    );
    let answered = said(
        6,
        asked,
        TaskEvent::DocumentQuestionAnswered(DocumentQuestionAnswered {
            document: "one".into(),
            question: "q1".into(),
            option: None,
            text: Some("Blue".into()),
            by: Actor::Human,
        }),
    );
    let removed = said(
        7,
        answered,
        TaskEvent::DocumentAnswerDelivery(DocumentAnswerDelivery {
            document: "one".into(),
            question: "q1".into(),
            to: AgentRef {
                execution: "a".into(),
                agent: "chief".into(),
            },
            message: "m".into(),
            status: AnswerDelivery::Removed,
            moving: false,
        }),
    );
    let state = removed.state();
    let count = facts(&state, Some("a"), &[("a", works(5))]).questions;
    assert_eq!((count.open, count.answered), (1, 0));
    assert_eq!(state.documents["one"].open_questions().count(), 1);
}

#[test]
fn a_run_keeps_its_result_and_its_questions_however_long_the_document_lives() {
    let mut task = Task::new()
        .launched(1, "a", None)
        .launched(1, "b", None)
        .asking(5, "one", DocumentKind::Report, 1, "a/chief", &["q1"]);
    for version in 2..=260 {
        let by = "b/chief";
        task = task.asking(6, "one", DocumentKind::Report, version, by, &["q1"]);
    }
    let state = task.state();
    let runs = [("a", works(5)), ("b", works(6))];
    let first = facts(&state, Some("a"), &runs);
    assert_eq!(shown(&first), Some(("one", 1)));
    assert_eq!(first.questions.open, 1);
    assert_eq!(facts(&state, Some("b"), &runs).questions.open, 0);
    let kept = &state.documents["one"].versions;
    assert_eq!((kept.len(), kept[1].version), (200, 62));
}
