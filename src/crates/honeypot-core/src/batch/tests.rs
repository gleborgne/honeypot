use jiff::{SignedDuration, Timestamp};
use serde_json::json;

use super::*;
use crate::event::BatchClosed;
use crate::projection::{Projection, TASK_POINTS, TaskPoint, TaskState, points_for_agent};
use crate::{
    Actor, AgentRef, AgentRole, AgentRunStatus as Agent, EventEnvelope, ExecutionEvent,
    ExecutionStatus as Run, HumanAnswer, HumanRequestKind, ItemStatus, MessageDelivery,
    PointsSending, PointsTo, RunOrigin, TaskEvent,
};

const GROUP: SignedDuration = SignedDuration::from_secs(30);

fn at(second: i64) -> Timestamp {
    Timestamp::from_second(1_800_000_000 + second).unwrap()
}

/// The journal of a run, told second by second.
struct Journal {
    run: ExecutionId,
    events: Vec<EventEnvelope<ExecutionEvent>>,
}

impl Journal {
    /// Launched at `second`: running, with `agents` at work.
    fn started(run: &str, second: i64, agents: &[&str]) -> Self {
        let mut journal = Self {
            run: run.into(),
            events: Vec::new(),
        };
        journal.add(
            second,
            ExecutionEvent::Started {
                task: "t".into(),
                resolved_config: json!(null),
            },
        );
        journal.run(second, Run::Running);
        for agent in agents {
            journal.agent(second, agent, None);
        }
        journal
    }

    fn copy(&self) -> Self {
        Self {
            run: self.run.clone(),
            events: self.events.clone(),
        }
    }

    fn add(&mut self, second: i64, event: ExecutionEvent) {
        self.events.push(EventEnvelope {
            v: 2,
            seq: self.events.len() as u64 + 1,
            ts: at(second),
            event,
        });
    }

    fn run(&mut self, second: i64, status: Run) {
        self.add(
            second,
            ExecutionEvent::StatusChanged {
                status,
                reason: None,
            },
        );
    }

    fn agent(&mut self, second: i64, agent: &str, parent: Option<&str>) {
        self.add(
            second,
            ExecutionEvent::AgentRegistered {
                step: "build".into(),
                agent: agent.into(),
                name: agent.trim_end_matches("-1").into(),
                role: AgentRole::StepAgent,
                repo: None,
                parent: parent.map(str::to_owned),
                label: None,
                worktree: None,
                key: None,
                prompt: None,
                optional: false,
                early_result: false,
                worker: false,
                runs_on: Default::default(),
            },
        );
        self.is(second, agent, Agent::Running);
    }

    fn is(&mut self, second: i64, agent: &str, status: Agent) {
        self.add(
            second,
            ExecutionEvent::AgentStatusChanged {
                step: "build".into(),
                agent: agent.into(),
                status,
            },
        );
    }

    fn writes(&mut self, second: i64, agent: &str, path: &str) {
        let call = format!("call-{}", self.events.len());
        self.add(
            second,
            ExecutionEvent::ToolCall {
                step: "build".into(),
                agent: agent.into(),
                tool: "Edit".into(),
                input: json!({ "file_path": path }),
                call_id: Some(call.clone()),
            },
        );
        self.add(
            second,
            ExecutionEvent::ToolResult {
                step: "build".into(),
                agent: agent.into(),
                call_id: call,
                output: json!("ok"),
                is_error: false,
                attachments: vec![],
            },
        );
    }

    fn says(&mut self, second: i64, agent: &str, text: &str) {
        self.add(
            second,
            ExecutionEvent::AgentMessage {
                step: "build".into(),
                agent: agent.into(),
                text: text.into(),
            },
        );
    }

    fn told(&mut self, second: i64, agent: &str, text: &str) {
        let id = format!("m{second}");
        self.add(
            second,
            ExecutionEvent::HumanMessage {
                step: "build".into(),
                agent: agent.into(),
                id,
                text: text.into(),
                attachments: vec![],
                delivery: MessageDelivery::Immediate,
                by: Actor::Human,
            },
        );
    }

    fn asks(&mut self, second: i64, kind: HumanRequestKind, agent: Option<&str>) {
        self.add(
            second,
            ExecutionEvent::HumanRequested {
                request: format!("r{second}").as_str().into(),
                step: "build".into(),
                kind,
                prompt: "Which one?".into(),
                agent: agent.map(str::to_owned),
                options: vec![],
                missing: vec![],
            },
        );
    }

    fn answered(&mut self, second: i64, asked: i64, answer: HumanAnswer) {
        self.add(
            second,
            ExecutionEvent::HumanAnswered {
                request: format!("r{asked}").as_str().into(),
                answer,
                by: Actor::Human,
                source: None,
                device: None,
                message: None,
            },
        );
    }

    /// The agent is done and the run shows its work.
    fn review_asked(&mut self, second: i64, agent: &str) {
        self.is(second, agent, Agent::Succeeded);
        self.asks(second, HumanRequestKind::Review, None);
    }
}

struct Task(Vec<EventEnvelope<TaskEvent>>);

impl Task {
    fn new(external: &str) -> Self {
        let mut task = Self(Vec::new());
        task.add(
            0,
            TaskEvent::TaskCreated {
                task: "t".into(),
                title: "Greeting".into(),
                projects: vec!["p".into()],
                groups: vec![],
                description: external.into(),
                success_criteria: vec![],
                ticket_url: None,
                external_content: false,
            },
        );
        task
    }

    fn add(&mut self, second: i64, event: TaskEvent) {
        self.0.push(EventEnvelope {
            v: 2,
            seq: self.0.len() as u64 + 1,
            ts: at(second),
            event,
        });
    }

    fn launched(&mut self, second: i64, run: &str, above: Option<&str>) {
        self.add(
            second,
            TaskEvent::ExecutionCreated {
                chat: None,
                execution: run.into(),
                project: "p".into(),
                orchestration: "o".into(),
                origin: above.map(|above| RunOrigin {
                    execution: above.into(),
                    agent: "lead-1".into(),
                    key: run.into(),
                    title: run.into(),
                    prompt: String::new(),
                }),
            },
        );
    }

    fn item(&mut self, second: i64, document: &str, item: &str, run: &str, status: ItemStatus) {
        self.add(
            second,
            TaskEvent::ItemUpdated {
                document: document.into(),
                item: item.into(),
                status,
                by: Actor::Agent(AgentRef {
                    execution: run.into(),
                    agent: "dev-1".into(),
                }),
                note: None,
                agent: None,
            },
        );
    }

    fn cut(&self, runs: Vec<Journal>, after: Option<i64>) -> Vec<BatchClosed> {
        self.cut_after(runs, after.map(at))
    }

    fn cut_after(&self, runs: Vec<Journal>, after: Option<Timestamp>) -> Vec<BatchClosed> {
        let state = TaskState::replay(&self.0);
        let runs: Vec<_> = runs.into_iter().map(|j| (j.run, j.events)).collect();
        let family = Family {
            record: state.record.as_ref().unwrap(),
            task: &self.0,
            runs: &runs,
            asked_chars: ASKED_CHARS,
        };
        cut(&family, GROUP, after)
    }
}

fn one_run() -> Task {
    let mut task = Task::new("Print hello");
    task.launched(1, "a", None);
    task
}

fn count(batch: &BatchClosed) -> Option<u32> {
    batch.facts.files.map(|f| f.count)
}

#[test]
fn a_launch_then_the_work_make_one_batch() {
    let mut run = Journal::started("a", 1, &["dev-1"]);
    run.writes(10, "dev-1", "src/a.rs");
    run.writes(100, "dev-1", "src/a.rs");
    run.writes(200, "dev-1", "src/b.rs");
    run.says(210, "dev-1", "It says hello.");
    run.review_asked(211, "dev-1");
    let batches = one_run().cut(vec![run], None);
    let [batch] = &batches[..] else {
        panic!("{batches:#?}");
    };
    assert_eq!(batch.batch, BatchId::from("a-1"));
    assert_eq!(batch.batch.execution(), "a".into());
    assert_eq!((batch.started_at, batch.ended_at), (at(1), at(211)));
    assert_eq!(batch.asked, ["Print hello"]);
    assert_eq!(batch.outcome, BatchOutcome::Ended);
    let files = batch.facts.files.unwrap();
    assert_eq!((files.count, files.exact), (2, false));
    assert_eq!(batch.facts.paths, ["src/a.rs", "src/b.rs"]);
    assert_eq!(batch.facts.agents, ["dev"]);
    assert_eq!(batch.last_words.as_ref().unwrap().text, "It says hello.");
}

#[test]
fn the_agents_of_one_request_end_together() {
    let mut task = one_run();
    task.launched(20, "below", Some("a"));
    let mut run = Journal::started("a", 1, &["lead-1"]);
    run.agent(10, "dev-1", Some("lead-1"));
    run.agent(10, "test-1", Some("lead-1"));
    run.is(11, "lead-1", Agent::Asleep);
    run.writes(50, "dev-1", "src/a.rs");
    run.is(60, "dev-1", Agent::Succeeded);
    run.writes(200, "test-1", "src/b.rs");
    run.says(201, "test-1", "A child speaks.");
    run.is(202, "test-1", Agent::Succeeded);
    // Between two agents nobody works for a long time, and the chief has not read them yet.
    run.is(300, "lead-1", Agent::Running);
    run.says(301, "lead-1", "All done.");
    run.is(302, "lead-1", Agent::Succeeded);
    let mut below = Journal::started("below", 20, &["other-1"]);
    below.writes(400, "other-1", "src/c.rs");
    below.is(401, "other-1", Agent::Succeeded);
    below.run(402, Run::Succeeded);
    run.run(403, Run::Succeeded);
    let batches = task.cut(vec![run, below], None);
    assert_eq!(batches.len(), 1, "{batches:#?}");
    assert_eq!(count(&batches[0]), Some(3));
    assert_eq!(batches[0].facts.agents, ["dev", "test", "lead", "other"]);
    assert_eq!(batches[0].last_words.as_ref().unwrap().text, "All done.");
}

#[test]
fn a_message_during_the_work_stays_in_the_batch_and_one_after_opens_another() {
    let mut run = Journal::started("a", 1, &["dev-1"]);
    run.told(20, "dev-1", "In blue");
    run.writes(30, "dev-1", "a");
    run.review_asked(40, "dev-1");
    run.told(100, "dev-1", "Now in red");
    run.is(101, "dev-1", Agent::Running);
    run.writes(200, "dev-1", "a");
    run.is(201, "dev-1", Agent::Succeeded);
    let batches = one_run().cut(vec![run], None);
    assert_eq!(batches.len(), 2, "{batches:#?}");
    assert_eq!(batches[0].asked, ["Print hello", "In blue"]);
    assert_eq!(batches[1].asked, ["Now in red"]);
    assert_eq!(batches[1].started_at, at(100));
    // The same file, changed again.
    assert_eq!(count(&batches[1]), Some(1));
}

#[test]
fn a_refused_review_opens_a_batch_and_an_approved_one_goes_on_with_the_same_request() {
    let mut run = Journal::started("a", 1, &["dev-1"]);
    run.writes(30, "dev-1", "a");
    run.review_asked(40, "dev-1");
    let feedback = "Not that".to_owned();
    run.answered(500, 40, HumanAnswer::Reject { feedback });
    run.agent(501, "dev-2", None);
    run.writes(600, "dev-2", "a");
    run.review_asked(601, "dev-2");
    run.answered(900, 601, HumanAnswer::Approve { comment: None });
    run.agent(901, "merge-1", None);
    run.writes(950, "merge-1", "a");
    run.is(951, "merge-1", Agent::Succeeded);
    run.run(952, Run::Succeeded);
    let batches = one_run().cut(vec![run], None);
    let asked: Vec<_> = batches.iter().map(|b| b.asked.clone()).collect();
    assert_eq!(asked, [["Print hello"], ["Not that"], ["Not that"]]);
}

#[test]
fn a_plain_question_changes_nothing() {
    let mut run = Journal::started("a", 1, &["dev-1"]);
    run.says(10, "dev-1", "It is in main.rs.");
    run.is(11, "dev-1", Agent::Succeeded);
    run.run(12, Run::Succeeded);
    let batches = one_run().cut(vec![run], None);
    assert_eq!(batches.len(), 1);
    assert!(batches[0].facts.is_empty());
}

#[test]
fn the_answer_to_a_question_goes_on_with_the_batch() {
    let mut run = Journal::started("a", 1, &["dev-1"]);
    run.writes(30, "dev-1", "a");
    run.asks(40, HumanRequestKind::AskHuman, Some("dev-1"));
    let waiting = run.events.clone();
    let text = "Blue".to_owned();
    run.answered(9000, 40, HumanAnswer::Reply { text });
    run.writes(9010, "dev-1", "b");
    run.review_asked(9020, "dev-1");
    let held = Journal {
        run: "a".into(),
        events: waiting,
    };
    assert_eq!(one_run().cut(vec![held], None), []);
    let batches = one_run().cut(vec![run], None);
    assert_eq!(batches.len(), 1);
    assert_eq!(
        (batches[0].started_at, batches[0].ended_at),
        (at(1), at(9020))
    );
    assert_eq!(batches[0].asked, ["Print hello"]);
    assert_eq!(count(&batches[0]), Some(2));
}

#[test]
fn a_stop_a_quota_and_an_error_interrupt() {
    type End = fn(&mut Journal);
    let ends: [End; 5] = [
        |run| run.is(40, "dev-1", Agent::WaitingMessage),
        |run| run.run(40, Run::PausedQuota),
        |run| run.run(40, Run::Cancelled),
        // The stop of the service, written at its next start.
        |run| run.run(40, Run::Interrupted),
        |run| {
            run.is(40, "dev-1", Agent::Failed);
            run.asks(40, HumanRequestKind::StepFailure, None);
        },
    ];
    for end in ends {
        let mut run = Journal::started("a", 1, &["dev-1"]);
        run.writes(30, "dev-1", "a");
        end(&mut run);
        let batches = one_run().cut(vec![run], None);
        assert_eq!(batches.len(), 1);
        assert_eq!(batches[0].outcome, BatchOutcome::Interrupted);
        assert_eq!(batches[0].ended_at, at(40));
    }
}

#[test]
fn work_that_goes_on_soon_after_is_the_same_batch() {
    let work = |again: i64| {
        let mut run = Journal::started("a", 1, &["dev-1"]);
        run.writes(30, "dev-1", "a");
        run.review_asked(40, "dev-1");
        run.told(again, "dev-1", "And this");
        run.is(again, "dev-1", Agent::Running);
        run.writes(again + 1, "dev-1", "b");
        run.is(again + 2, "dev-1", Agent::Succeeded);
        one_run().cut(vec![run], None).len()
    };
    assert_eq!((work(69), work(70)), (1, 2));
}

#[test]
fn what_is_in_the_logbook_is_never_counted_again() {
    let journal = || {
        let mut run = Journal::started("a", 1, &["dev-1"]);
        run.writes(30, "dev-1", "a");
        run.review_asked(40, "dev-1");
        run.told(50, "dev-1", "And this");
        run.is(51, "dev-1", Agent::Running);
        run.writes(100, "dev-1", "b");
        run.is(110, "dev-1", Agent::Succeeded);
        run
    };
    let whole = one_run().cut(vec![journal()], None);
    assert_eq!(
        (whole.len(), whole.clone()),
        (1, one_run().cut(vec![journal()], None))
    );
    assert_eq!(one_run().cut(vec![journal()], Some(110)), []);
    // The first part was closed on its own: the rest comes, without it.
    let rest = one_run().cut(vec![journal()], Some(40));
    assert_eq!(rest.len(), 1);
    assert_eq!((rest[0].batch.as_str(), count(&rest[0])), ("a-9", Some(1)));
    // Closed in the middle of the work.
    let rest = one_run().cut(vec![journal()], Some(51));
    assert_eq!(rest[0].asked, ["Print hello", "And this"]);
    assert_eq!(rest[0].started_at, at(100));
}

/// The logbook with its first batch, then the run goes on while the clock is an hour back.
#[test]
fn work_done_after_the_clock_went_back_is_in_the_logbook() {
    let mut task = one_run();
    let mut run = Journal::started("a", 5000, &["dev-1"]);
    run.writes(5010, "dev-1", "a");
    run.is(5020, "dev-1", Agent::Succeeded);
    run.run(5020, Run::Paused);
    let first = task.cut(vec![run.copy()], None).remove(0);
    assert_eq!(first.upto, [("a".into(), run.events.len() as u64)].into());
    task.add(5060, TaskEvent::BatchClosed(Box::new(first.clone())));

    run.told(1400, "dev-1", "And this");
    run.is(1401, "dev-1", Agent::Running);
    run.writes(1410, "dev-1", "b");
    run.writes(1420, "dev-1", "c");
    task.item(1430, "plan", "i1", "a", ItemStatus::Done);
    run.is(1440, "dev-1", Agent::Succeeded);
    let state = TaskState::replay(&task.0);
    let found = task.cut_after(vec![run.copy()], Some(first.ended_at));
    let [second] = &found[..] else {
        panic!("{found:#?}");
    };
    assert_eq!(second.asked, ["And this"]);
    assert_eq!(count(second), Some(2));
    assert_eq!(second.facts.items.len(), 1);
    assert!(second.ended_at > first.ended_at);

    // It enters the logbook, and is not found again.
    task.add(1470, TaskEvent::BatchClosed(Box::new(second.clone())));
    let after = TaskState::replay(&task.0);
    assert_eq!(after.logbook.len(), state.logbook.len() + 1);
    assert_eq!(task.cut_after(vec![run], Some(second.ended_at)), []);
}

/// A logbook of one batch, and the run that made it; the clock is right until then.
fn one_batch() -> (Task, Journal, Timestamp) {
    let mut task = one_run();
    let mut run = Journal::started("a", 5000, &["dev-1"]);
    run.writes(5010, "dev-1", "a");
    run.is(5020, "dev-1", Agent::Succeeded);
    run.run(5020, Run::Paused);
    let first = task.cut(vec![run.copy()], None).remove(0);
    let ended = first.ended_at;
    task.add(5060, TaskEvent::BatchClosed(Box::new(first)));
    (task, run, ended)
}

#[test]
fn many_items_done_at_once_after_the_clock_went_back_all_count() {
    let (mut task, mut run, ended) = one_batch();
    run.told(1400, "dev-1", "And this");
    run.is(1400, "dev-1", Agent::Running);
    for item in 0..50 {
        task.item(1400, "plan", &format!("i{item}"), "a", ItemStatus::Done);
    }
    run.is(1400, "dev-1", Agent::Succeeded);
    let found = task.cut_after(vec![run], Some(ended));
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].facts.items[0].count, 50);
}

#[test]
fn a_clock_set_back_in_the_middle_of_the_work_loses_no_item() {
    let (mut task, mut run, ended) = one_batch();
    run.told(5100, "dev-1", "And this");
    run.is(5100, "dev-1", Agent::Running);
    for item in 0..50 {
        task.item(1400, "plan", &format!("i{item}"), "a", ItemStatus::Done);
    }
    run.is(1400, "dev-1", Agent::Succeeded);
    let found = task.cut_after(vec![run], Some(ended));
    assert_eq!(found.len(), 1, "{found:#?}");
    assert_eq!(found[0].facts.items[0].count, 50);
}

#[test]
fn a_batch_written_before_it_said_what_it_counts_still_ends_at_its_time() {
    let mut task = one_run();
    let mut run = Journal::started("a", 1, &["dev-1"]);
    run.writes(30, "dev-1", "a");
    run.review_asked(40, "dev-1");
    let mut first = task.cut(vec![run.copy()], None).remove(0);
    first.upto.clear();
    task.add(80, TaskEvent::BatchClosed(Box::new(first)));
    run.told(90, "dev-1", "And this");
    run.is(91, "dev-1", Agent::Running);
    run.writes(100, "dev-1", "b");
    run.is(110, "dev-1", Agent::Succeeded);
    let rest = task.cut(vec![run], Some(40));
    assert_eq!((rest.len(), count(&rest[0])), (1, Some(1)));
}

#[test]
fn two_variants_keep_their_own_facts() {
    let mut task = one_run();
    task.launched(1, "b", None);
    task.item(20, "plan", "P1", "a", ItemStatus::Done);
    task.item(20, "plan", "P2", "a", ItemStatus::Done);
    task.item(21, "plan", "P2", "a", ItemStatus::Doing);
    task.item(22, "plan", "P1", "b", ItemStatus::Done);
    task.item(23, "plan", "P3", "b", ItemStatus::Dropped);
    let run = |id: &str| {
        let mut run = Journal::started(id, 1, &["dev-1"]);
        run.review_asked(40, "dev-1");
        run
    };
    let of = |id: &str| task.cut(vec![run(id)], None)[0].facts.items.clone();
    let plan = |count| {
        vec![BatchItems {
            document: "plan".into(),
            count,
        }]
    };
    assert_eq!((of("a"), of("b")), (plan(1), plan(2)));
}

#[test]
fn the_points_sent_with_a_launch_are_what_was_asked() {
    let mut task = one_run();
    let point = |text: &str| TaskEvent::PointAdded {
        text: text.into(),
        review: false,
        replaces: None,
        place: None,
        came_from: None,
        remark: None,
    };
    task.add(2, point("Not sent"));
    task.add(2, point("Bigger title"));
    let id = task.0.last().unwrap().seq;
    let intent = PointsSending {
        key: "k".into(),
        ids: vec![id],
        to: PointsTo::Launch {
            project: "p".into(),
            orchestration: "o".into(),
        },
    };
    let sent = |ids, sending, settles: Option<&str>| TaskEvent::PointsSubmitted {
        ids,
        execution: "b".into(),
        sending,
        settles: settles.map(str::to_owned),
    };
    task.add(50, sent(vec![], Some(intent), None));
    task.launched(51, "b", None);
    task.add(52, sent(vec![id], None, Some("k")));
    task.item(60, TASK_POINTS, &id.to_string(), "b", ItemStatus::Done);
    let mut run = Journal::started("b", 51, &["dev-1"]);
    run.review_asked(70, "dev-1");
    let batches = task.cut(vec![run], None);
    assert_eq!(batches[0].asked, ["Bigger title"]);
    // The second point of the task.
    assert_eq!(batches[0].facts.points, [2]);
    assert!(batches[0].facts.items.is_empty());
}

/// A message that gives points says them as the human wrote them.
#[test]
fn the_points_sent_to_an_agent_are_what_was_asked() {
    let mut task = one_run();
    for text in ["Bigger title", "Blue logo"] {
        let point = TaskEvent::PointAdded {
            text: text.into(),
            review: false,
            replaces: None,
            place: None,
            came_from: None,
            remark: None,
        };
        task.add(2, point);
    }
    let points: Vec<TaskPoint> = {
        let ids = task.0.iter().rev().take(2).map(|e| e.seq);
        let at = task.0[0].ts;
        ids.map(|id| TaskPoint::new(id, at, "any", false)).collect()
    };
    let mut run = Journal::started("a", 1, &["dev-1"]);
    let list: Vec<&TaskPoint> = points.iter().collect();
    run.told(5, "dev-1", &points_for_agent(&list));
    run.review_asked(40, "dev-1");
    let asked = task.cut(vec![run], None).remove(0).asked;
    assert_eq!(asked[1..], ["Bigger title", "Blue logo"]);
}

#[test]
fn long_requests_are_cut_and_the_first_one_stays() {
    let mut run = Journal::started("a", 1, &["dev-1"]);
    for second in 2..30 {
        run.told(second, "dev-1", &format!("{second} {}", "é".repeat(900)));
    }
    run.review_asked(40, "dev-1");
    let asked = one_run().cut(vec![run], None).remove(0).asked;
    assert_eq!(asked.len(), MAX_ASKED);
    assert_eq!(asked[0], "Print hello");
    assert!(asked[1..].iter().all(|a| a.chars().count() == ASKED_CHARS));
    assert!(asked[9].starts_with("29 "));
}

#[test]
fn the_words_of_a_batch_say_who_leads() {
    let mut run = Journal::started("a", 1, &["lead-1"]);
    run.agent(5, "dev-1", Some("lead-1"));
    run.says(10, "lead-1", "Before");
    run.says(20, "dev-1", "Child");
    run.says(30, "lead-1", "  Chief ");
    run.says(40, "lead-1", "After");
    let runs = [(run.run, run.events)];
    let words = words(&runs, at(15), at(35));
    let seen: Vec<_> = words.iter().map(|w| (w.text.as_str(), w.chief)).collect();
    assert_eq!(seen, [("Child", false), ("Chief", true)]);
}
