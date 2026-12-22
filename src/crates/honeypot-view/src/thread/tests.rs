use super::work::{OUTPUT_LINES, output_text};
use super::*;
use honeypot_client::ServiceClient;
use honeypot_client::board::BoardClient;
use honeypot_client::board::TaskThread;
use honeypot_client::mock::MockClient;
use honeypot_client::mock::board::BIG_TASK;
use honeypot_core::{AgentRef, ExecutionId, ItemStatus, TaskId};

fn big() -> (MockClient, TaskId) {
    (MockClient::new(), TaskId::from(BIG_TASK))
}

fn at(text: &str) -> Timestamp {
    text.parse().unwrap()
}

#[test]
fn a_stamp_says_the_day_only_when_it_is_not_today() {
    let tz = TimeZone::UTC;
    let now = at("2026-12-03T10:00:00Z");
    let today = stamp_in(at("2026-12-03T09:14:00Z"), now, &tz);
    let before = stamp_in(at("2026-12-02T16:05:00Z"), now, &tz);
    assert!(before.len() > today.len());
    assert!(before.contains(&viewmodel::clock_text(16, 5)), "{before}");
    assert_eq!(today, viewmodel::clock_text(9, 14));
}

#[test]
fn agents_group_by_worktree_the_finished_ones_together() {
    let (mock, task) = big();
    let runs = mock.task_agents(&task).unwrap();
    let thread = mock.thread(&task).unwrap();
    let groups = agent_groups(&runs, &thread, Timestamp::now());
    let places: Vec<&Place> = groups.iter().map(|g| &g.place).collect();
    assert_eq!(
        places,
        [
            &Place::Shared,
            &Place::Worktree("perf-2/lot-5-demarrage".into()),
            &Place::Worktree("perf-2/lot-6-cache-sessions".into()),
            &Place::Finished,
        ]
    );
    assert_eq!(groups[3].count, 4);
    assert!(groups[3].starts_folded() && !groups[0].starts_folded());
    let shown: usize = groups.iter().map(|g| g.rows.len()).sum();
    assert_eq!(shown, runs[0].agents.len());
    // The agent of the question waits for the human, and comes first in the mailbox.
    let inbox = agent_inbox(&groups);
    assert_eq!(inbox[0].agent.agent, "lot-6");
    assert_eq!(inbox[0].state, AgentState::Asks);
    assert!(inbox.windows(2).skip(1).all(|w| w[0].at >= w[1].at));
}

#[test]
fn agents_of_older_runs_stay_apart() {
    let (mock, task) = big();
    let mut runs = mock.task_agents(&task).unwrap();
    let mut old = runs[0].clone();
    old.execution = ExecutionId::from("older");
    old.live = false;
    runs.insert(0, old);
    let groups = agent_groups(&runs, &TaskThread::default(), Timestamp::now());
    assert_eq!(groups.last().unwrap().place, Place::Earlier);
    assert_eq!(groups.last().unwrap().rows.len(), runs[0].agents.len());
}

#[test]
fn the_thread_opens_with_the_description_and_ends_with_the_question() {
    let (mock, task) = big();
    let runs = mock.task_agents(&task).unwrap();
    let thread = mock.thread(&task).unwrap();
    let now = Timestamp::now();
    let all = blocks(&thread, &runs, "Rendre la page rapide", now);
    assert!(matches!(&all[0], Block::Start { text, .. } if text == "Rendre la page rapide"));
    assert!(
        all.iter()
            .any(|b| matches!(b, Block::Document { name, .. } if name == "audit-performance"))
    );
    let ask = all.iter().find_map(|b| match b {
        Block::Ask { from, held, .. } => Some((from.clone(), held.clone())),
        _ => None,
    });
    let (from, held) = ask.unwrap();
    assert_eq!(agent_title(&runs, &from.unwrap()), "Lot 6, écrit le code");
    assert_eq!(held, None);
    let empty = blocks(&thread, &runs, " ", now);
    assert!(matches!(&empty[0], Block::Event { .. }));
}

#[test]
fn a_held_question_does_not_wait_for_the_human() {
    let (mock, task) = big();
    let runs = mock.task_agents(&task).unwrap();
    let mut thread = mock.thread(&task).unwrap();
    let now = Timestamp::now();
    let request = blocks(&thread, &runs, "", now)
        .into_iter()
        .find_map(|b| match b {
            Block::Ask { request, .. } => Some(request),
            _ => None,
        })
        .unwrap();
    thread
        .held
        .insert(request, now + jiff::SignedDuration::from_mins(2));
    let groups = agent_groups(&runs, &thread, now);
    let asks = groups
        .iter()
        .flat_map(|g| &g.rows)
        .filter(|r| r.state == AgentState::Asks);
    assert_eq!(asks.count(), 0);
    assert!(
        blocks(&thread, &runs, "", now)
            .iter()
            .any(|b| matches!(b, Block::Ask { held: Some(_), .. }))
    );
}

#[test]
fn tool_calls_in_a_row_fold_in_one_block() {
    let (mock, task) = big();
    let exec = mock.task_agents(&task).unwrap()[0].execution.clone();
    let entries = mock.transcript(&exec, "lot-6").unwrap().entries;
    let all = work(&entries, Timestamp::now());
    let tools: Vec<usize> = all
        .iter()
        .filter_map(|w| match w {
            Work::Tools { lines, title, .. } => {
                assert!(!title.is_empty());
                Some(lines.len())
            }
            _ => None,
        })
        .collect();
    assert_eq!(tools, [3, 2]);
}

#[test]
fn an_output_is_cut_and_says_so() {
    let long = (0..40)
        .map(|n| n.to_string())
        .collect::<Vec<_>>()
        .join("\n");
    let text = output_text(&serde_json::json!([{ "type": "text", "text": long }])).unwrap();
    assert_eq!(text.lines().count(), OUTPUT_LINES + 1);
    assert_eq!(output_text(&serde_json::json!("  ")), None);
    assert_eq!(output_text(&serde_json::json!({ "ok": true })), None);
}

#[test]
fn a_document_counts_and_filters_its_points() {
    let (mock, task) = big();
    let doc = mock.document(&task, "audit-performance").unwrap();
    let counts = doc.summary.counts;
    assert_eq!(item_segments(&counts).len(), counts.total);
    let kept = |f: ItemFilter| doc.items.iter().filter(|i| f.keeps(i.status)).count();
    assert_eq!(kept(ItemFilter::ToVerify), counts.done);
    assert_eq!(kept(ItemFilter::Open), counts.todo + counts.doing);
    for item in &doc.items {
        assert_eq!(item_note(item).is_empty(), item.status == ItemStatus::Todo);
    }
}

#[test]
fn the_steps_of_an_agent_read_as_segments() {
    let (mock, task) = big();
    let runs = mock.task_agents(&task).unwrap();
    let agent = AgentRef {
        execution: runs[0].execution.clone(),
        agent: "lot-6".into(),
    };
    let agent = find_agent(&runs, &agent).unwrap();
    let progress = agent.progress.as_ref().unwrap();
    assert_eq!(
        step_segments(progress, true),
        [
            Segment::Done,
            Segment::Done,
            Segment::Asking,
            Segment::Todo,
            Segment::Todo
        ]
    );
    assert_eq!(harness_title("claude · opus"), "Claude Opus");
}
