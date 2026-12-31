use super::*;
use crate::board::AgentWords;
use honeypot_client::board::BoardClient;
use honeypot_client::board::{RunAgents, TaskThread};
use honeypot_client::mock::MockClient;
use honeypot_client::mock::board::BIG_TASK;
use honeypot_core::projection::{ThreadEntry, ThreadItem};
use honeypot_core::{
    AgentRef, AgentRunStatus, ExecutionId, ExecutionStatus, ItemCounts, ItemStatus, TaskId,
    TaskUpdateKind,
};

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
            // The last one launched comes first.
            &Place::Worktree("perf-2/lot-6-cache-sessions".into()),
            &Place::Worktree("perf-2/lot-5-demarrage".into()),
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
fn in_each_group_the_latest_agent_comes_first() {
    let (mock, task) = big();
    let mut runs = mock.task_agents(&task).unwrap();
    runs[0].agents.truncate(4);
    let now = Timestamp::now();
    let states = [
        (AgentRunStatus::Succeeded, 180),
        (AgentRunStatus::Running, 5),
        (AgentRunStatus::Succeeded, 1),
        (AgentRunStatus::Running, 9),
    ];
    for (ix, (agent, (status, minutes))) in runs[0].agents.iter_mut().zip(states).enumerate() {
        agent.id = format!("a{ix}");
        agent.worktree = None;
        agent.status = status;
        agent.last_activity_at = Some(now - jiff::SignedDuration::from_mins(minutes));
    }
    let groups = agent_groups(&runs, &TaskThread::default(), now);
    let rows: Vec<_> = groups[0].rows.iter().map(|r| &r.agent.agent[..]).collect();
    // Those at work keep the order of their launch, whatever they do.
    assert_eq!(rows, ["a3", "a1", "a2", "a0"]);
}

#[test]
fn archived_agents_leave_the_tree_and_inbox_but_live_agents_stay_visible() {
    let (mock, task) = big();
    let mut runs = mock.task_agents(&task).unwrap();
    // No worker here: only what the human archives leaves.
    runs[0].agents.iter_mut().for_each(|a| a.worker = false);
    let thread = mock.thread(&task).unwrap();
    let mut groups = agent_groups(&runs, &thread, Timestamp::now());
    let finished = groups.iter().find(|g| g.place == Place::Finished).unwrap();
    let first = &finished.rows[0].worktree;
    let mut saved: std::collections::BTreeSet<_> = finished
        .rows
        .iter()
        .filter(|row| row.worktree == *first)
        .map(|row| row.agent.clone())
        .collect();
    let none = std::collections::BTreeSet::new();
    let asks = agent_inbox(&groups)[0].agent.clone();
    saved.insert(asks.clone());
    let archive = take_archived(&mut groups, &saved, &none).unwrap();
    assert_eq!(archive.place, Place::Archived);
    assert!(archive.starts_folded());
    assert_eq!(archive.count, saved.len() - 1);
    assert_eq!(
        groups
            .iter()
            .find(|g| g.place == Place::Finished)
            .unwrap()
            .count,
        3
    );
    assert_eq!(agent_inbox(&groups)[0].agent, asks);
    assert!(
        agent_inbox(&groups)
            .iter()
            .all(|row| row.is_live() || !saved.contains(&row.agent))
    );
    let mut restored = agent_groups(&runs, &thread, Timestamp::now());
    saved.clear();
    assert!(take_archived(&mut restored, &saved, &none).is_none());
    assert_eq!(
        agent_inbox(&restored).len(),
        agent_inbox(&groups).len() + archive.count
    );
}

#[test]
fn a_worker_leaves_the_list_once_it_succeeds_and_stays_when_it_fails() {
    let (mock, task) = big();
    let mut runs = mock.task_agents(&task).unwrap();
    runs[0].agents.truncate(5);
    let states = [
        (AgentRunStatus::Succeeded, true),
        (AgentRunStatus::Failed, true),
        (AgentRunStatus::Running, true),
        (AgentRunStatus::Succeeded, false),
        (AgentRunStatus::Succeeded, true),
    ];
    for (ix, (agent, (status, worker))) in runs[0].agents.iter_mut().zip(states).enumerate() {
        agent.id = format!("a{ix}");
        agent.worktree = None;
        agent.requests = Default::default();
        (agent.status, agent.worker) = (status, worker);
    }
    let of = |agent: &str| honeypot_core::AgentRef {
        execution: runs[0].execution.clone(),
        agent: agent.into(),
    };
    let names = |rows: &[AgentRow]| -> std::collections::BTreeSet<String> {
        rows.iter().map(|row| row.agent.agent.clone()).collect()
    };
    let mut groups = agent_groups(&runs, &TaskThread::default(), Timestamp::now());
    // The human brought the last one back.
    let kept = [of("a4")].into();
    let archive = take_archived(&mut groups, &Default::default(), &kept).unwrap();
    assert_eq!(names(&archive.rows), ["a0".to_owned()].into());
    let left = ["a1", "a2", "a3", "a4"].map(str::to_owned);
    assert_eq!(names(&groups[0].rows), left.into());
}

#[test]
fn each_agent_says_what_it_does_in_the_words_of_the_preview() {
    let (mock, task) = big();
    let runs = mock.task_agents(&task).unwrap();
    let mut groups = agent_groups(&runs, &TaskThread::default(), Timestamp::now());
    let (first, second) = (runs[0].agents[2].clone(), "lot-5");
    let words = |id: &str, words: Option<&str>, since: Option<&str>, circles| AgentWords {
        execution: runs[0].execution.clone(),
        id: id.to_owned(),
        words: words.map(str::to_owned),
        since: since.map(str::to_owned),
        working: since.is_none(),
        asks: false,
        circles,
    };
    let done = groups[0].rows.iter().find(|row| !row.is_live());
    let done = done.unwrap().clone();
    let told = [
        words(&done.agent.agent, Some("Fini"), None, true),
        words(&first.id, Some("Attend Dev"), Some("4 min"), false),
        words(second, None, None, true),
    ];
    tell_agents(&mut groups, &told);
    let find = |id: &str| {
        let mut rows = groups.iter().flat_map(|g| &g.rows);
        rows.find(|row| row.agent.agent == id).unwrap()
    };
    // What is over says nothing more.
    assert_eq!(*find(&done.agent.agent), done);
    let waits = find(&first.id);
    assert_eq!(
        (waits.line.as_str(), waits.age.as_str()),
        ("Attend Dev", "4 min")
    );
    // Nothing known: its own progress stays.
    assert!(find(second).circles && !find(second).line.is_empty());
    // A run that is alive but only waits does not turn.
    let mut told = [words(
        second,
        Some("Attend ta réponse"),
        Some("4 min"),
        false,
    )];
    tell_agents(&mut groups, &told);
    let state = |groups: &[AgentGroup]| {
        let mut rows = groups.iter().flat_map(|g| &g.rows);
        rows.find(|row| row.agent.agent == second).unwrap().state
    };
    assert_eq!(state(&groups), AgentState::Asleep);
    told[0].asks = true;
    tell_agents(&mut groups, &told);
    assert_eq!(state(&groups), AgentState::Asks);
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
fn the_thread_opens_with_the_creation_and_ends_with_the_question() {
    let (mock, task) = big();
    let runs = mock.task_agents(&task).unwrap();
    let thread = mock.thread(&task).unwrap();
    let now = Timestamp::now();
    let all = blocks(&thread, &runs, now);
    assert!(matches!(&all[0], Block::Event { .. }));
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
    let empty = blocks(&thread, &runs, now);
    assert!(matches!(&empty[0], Block::Event { .. }));
}

#[test]
fn a_question_names_the_reports_nobody_wrote() {
    let (mock, task) = big();
    let runs = mock.task_agents(&task).unwrap();
    let mut thread = mock.thread(&task).unwrap();
    for item in &mut thread.entries {
        if let ThreadItem::Question { missing, .. } = &mut item.item {
            *missing = vec!["summary.md".into()];
        }
    }
    let ask = blocks(&thread, &runs, Timestamp::now())
        .into_iter()
        .find_map(|b| match b {
            Block::Ask { prompt, .. } => Some(prompt),
            _ => None,
        })
        .unwrap();
    assert_eq!(ask.matches("summary.md").count(), 1, "{ask}");
}

#[test]
fn an_update_reads_with_its_kind_and_those_it_stands_for() {
    let (mock, task) = big();
    let thread = mock.thread(&task).unwrap();
    let runs = mock.task_agents(&task).unwrap();
    let all = blocks(&thread, &runs, Timestamp::now());
    let updates: Vec<_> = all
        .iter()
        .filter_map(|b| match b {
            Block::Update { kind, earlier, .. } => Some((*kind, earlier.is_some())),
            _ => None,
        })
        .collect();
    assert_eq!(
        updates,
        [
            (TaskUpdateKind::Warning, false),
            (TaskUpdateKind::Milestone, true)
        ]
    );
}

#[test]
fn a_held_question_does_not_wait_for_the_human() {
    let (mock, task) = big();
    let runs = mock.task_agents(&task).unwrap();
    let mut thread = mock.thread(&task).unwrap();
    let now = Timestamp::now();
    let request = blocks(&thread, &runs, now)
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
        blocks(&thread, &runs, now)
            .iter()
            .any(|b| matches!(b, Block::Ask { held: Some(_), .. }))
    );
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
        step_segments(progress, Some(AgentState::Asks)),
        [
            Segment::Done,
            Segment::Done,
            Segment::Asking,
            Segment::Todo,
            Segment::Todo
        ]
    );
    // Finished: its last report is out of date.
    assert!(step_segments(progress, Some(AgentState::Done)).is_empty());
    assert!(!step_segments(progress, Some(AgentState::Failed)).contains(&Segment::Doing));
    let mut progress = progress.clone();
    progress.steps[0].result = Some("Checked the layout".into());
    let squares = crate::board::agent_squares(&progress, Some(AgentState::Asks));
    assert_eq!(squares.len(), 5);
    assert_eq!(
        squares[0].detail.result.as_deref(),
        Some("Checked the layout")
    );
    assert_eq!(squares[2].state, crate::board::StepState::Asks);
    assert_eq!(squares[2].tip[1], progress.steps[2].title);
    progress.steps.clear();
    progress.step = Some("Checking dates".into());
    let sparse = crate::board::agent_squares(&progress, Some(AgentState::Working));
    assert_eq!(sparse[2].tip[1], "Checking dates");
    assert_eq!(sparse[3].tip.len(), 1);
    assert_eq!(harness_title("claude · opus"), "Claude Opus");
}

#[test]
fn an_agent_without_a_label_has_a_readable_name() {
    let (client, task) = big();
    let mut agent = client
        .task_agents(&task)
        .unwrap()
        .remove(0)
        .agents
        .remove(0);
    agent.id = "dev-1".into();
    agent.label = Some("Azure sync".into());
    assert_eq!(agent.title(), "Azure sync");
    agent.label = Some("  ".into());
    assert_eq!(agent.title(), "Dev");
    agent.label = None;
    agent.id = "code-review-2".into();
    assert_eq!(agent.title(), "Code review 2");
    agent.id = "lot-11".into();
    assert_eq!(agent.title(), "Lot 11");
}

#[test]
fn the_counts_of_a_document_say_only_what_there_is() {
    let mut counts = ItemCounts {
        total: 2,
        todo: 2,
        ..Default::default()
    };
    assert_eq!(counts_text(&counts), handled_text(&counts));
    (counts.todo, counts.done) = (1, 1);
    let words = counts_text(&counts);
    assert!(words.starts_with(&format!("{}, ", handled_text(&counts))));
    assert!(!words.ends_with(", "), "{words}");
}

#[test]
fn corrections_with_points_say_them_as_the_human_knows_them() {
    use crate::board::tests::sample::both;
    use honeypot_core::HumanAnswer;
    let at = "2026-12-01T08:00:00Z".parse().unwrap();
    let mut point = honeypot_core::projection::TaskPoint::new(5, at, "Escape closes it", false);
    point.number = 2;
    let points = honeypot_core::projection::points_for_agent(&[&point]);
    let reject = |feedback: String| super::blocks::answer_text(&HumanAnswer::Reject { feedback });
    let [fr, _] = both(|| reject(format!("Only the search.\n\n{points}")));
    assert_eq!(
        fr,
        "À revoir · Only the search.\n\nPoint 2 : Escape closes it"
    );
    let [alone, _] = both(|| reject(points.clone()));
    assert_eq!(alone, "À revoir · Point 2 : Escape closes it");
}

/// The big task, its first run cut `times` times in a row, then what follows.
fn cut(times: i64, after: Vec<ThreadItem>) -> (Vec<RunAgents>, TaskThread, Timestamp) {
    let (mock, task) = big();
    let mut runs = mock.task_agents(&task).unwrap();
    let mut thread = mock.thread(&task).unwrap();
    let now = Timestamp::now();
    runs[0].live = false;
    let execution = runs[0].execution.clone();
    let items = (0..times).map(|_| ThreadItem::RunEnded {
        execution: execution.clone(),
        status: ExecutionStatus::Interrupted,
        reason: Some("the service stopped".into()),
    });
    let first = now - jiff::SignedDuration::from_secs(60);
    let items = items
        .chain(after)
        .enumerate()
        .map(|(ix, item)| ThreadEntry {
            id: format!("cut-{ix}"),
            ts: first + jiff::SignedDuration::from_secs(ix as i64),
            item,
        });
    thread.entries.extend(items);
    let last = first + jiff::SignedDuration::from_secs(times - 1);
    (runs, thread, last)
}

#[test]
fn an_agent_whose_run_was_cut_did_not_fail() {
    let (mut runs, thread, last) = cut(2, Vec::new());
    let agents = &mut runs[0].agents;
    for (agent, since) in agents
        .iter_mut()
        .zip([last, last - jiff::SignedDuration::from_mins(9)])
    {
        agent.status = AgentRunStatus::Failed;
        agent.pulse.status_since = Some(since);
    }
    let ids = [agents[0].id.clone(), agents[1].id.clone()];
    let groups = agent_groups(&runs, &thread, Timestamp::now());
    let rows = || groups.iter().flat_map(|g| &g.rows);
    let states = ids.map(|id| rows().find(|r| r.agent.agent == id).unwrap().state);
    // The second one had failed before.
    assert_eq!(states, [AgentState::Cut, AgentState::Failed]);
}

#[test]
fn a_worktree_with_a_failed_agent_stays_in_sight() {
    let (mock, task) = big();
    let mut runs = mock.task_agents(&task).unwrap();
    let thread = TaskThread::default();
    let folded = |runs: &[RunAgents]| {
        let groups = agent_groups(runs, &thread, Timestamp::now());
        let last = groups.into_iter().find(|g| g.place == Place::Finished);
        last.unwrap().rows
    };
    let done = folded(&runs)[0].clone();
    let agents = &mut runs[0].agents;
    let agent = agents
        .iter_mut()
        .find(|a| a.id == done.agent.agent)
        .unwrap();
    agent.status = AgentRunStatus::Failed;
    let left = folded(&runs);
    assert!(left.iter().all(|row| row.agent != done.agent));
}

#[test]
fn restarts_in_a_row_are_one_line_red_only_while_it_lasts() {
    let lines = |(runs, thread, _): &(Vec<RunAgents>, TaskThread, Timestamp)| {
        let all = blocks(thread, runs, Timestamp::now());
        let cuts = all.into_iter().filter_map(|block| match block {
            Block::Event { id, alert, .. } if id.starts_with("cut") => Some((id, alert)),
            _ => None,
        });
        cuts.collect::<Vec<_>>()
    };
    assert_eq!(lines(&cut(3, Vec::new())), [("cut-2".to_owned(), true)]);
    // The run goes on.
    let mut resumed = cut(3, Vec::new());
    resumed.0[0].live = true;
    assert_eq!(lines(&resumed), [("cut-2".to_owned(), false)]);
    // Something was done in between: both are told.
    let (runs, _, _) = cut(1, Vec::new());
    let from = AgentRef {
        execution: runs[0].execution.clone(),
        agent: "dev".into(),
    };
    let said = ThreadItem::AgentMessage {
        from,
        text: "Je reprends.".into(),
    };
    let again = ThreadItem::RunEnded {
        execution: runs[0].execution.clone(),
        status: ExecutionStatus::Interrupted,
        reason: None,
    };
    let told = lines(&cut(1, vec![said, again]));
    assert_eq!(
        told,
        [("cut-0".to_owned(), false), ("cut-2".to_owned(), true)]
    );
}

#[test]
fn an_agent_proposes_an_answer_only_when_it_does_not_work() {
    let (mock, task) = big();
    let mut runs = mock.task_agents(&task).unwrap();
    let execution = runs[0].execution.clone();
    let agent = &mut runs[0].agents[0];
    agent.pulse.suggestion = Some("push it".into());
    agent.status = AgentRunStatus::Succeeded;
    let of = AgentRef {
        execution,
        agent: agent.id.clone(),
    };
    assert_eq!(suggested_reply(&runs, &of).as_deref(), Some("push it"));
    runs[0].agents[0].status = AgentRunStatus::Running;
    assert_eq!(suggested_reply(&runs, &of), None);
}
