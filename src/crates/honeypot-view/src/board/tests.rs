mod details;
mod landed;
mod measures;
mod phone;
mod pinned;
pub(crate) mod sample;
mod sentences;
mod signs;
mod snoozed;
mod squares;
mod told;
mod visits;
mod watch;

use super::row::last_words;
use super::*;
use honeypot_client::board::{BoardClient, BoardTask, TaskProgress};
use honeypot_client::mock::MockClient;
use honeypot_client::{Decision, DecisionBody, Links, ServiceClient, TaskCard};
use honeypot_core::{ExecutionStatus, KanbanColumn, TaskId};
use honeypot_i18n::{tr, trf, trn};
use jiff::Timestamp;

struct Data {
    tasks: Vec<BoardTask>,
    cards: Vec<TaskCard>,
    inbox: Vec<Decision>,
}

fn data() -> Data {
    let mock = MockClient::new();
    Data {
        tasks: mock.board().unwrap(),
        cards: mock.kanban().unwrap(),
        inbox: mock.inbox().unwrap(),
    }
}

fn view(data: &Data, project: Option<&str>) -> Board {
    let only = project.map(|id| Links::from(vec![id.into()]));
    board(
        &data.tasks,
        &data.cards,
        &data.inbox,
        only.as_ref(),
        Timestamp::now(),
    )
}

#[test]
fn selected_row_matches_the_unfiltered_board() {
    let data = data();
    let scene = Scene {
        tasks: &data.tasks,
        cards: &data.cards,
        inbox: &data.inbox,
        now: Timestamp::now(),
    };
    let board = scene.board(None);
    for task in scene.tasks {
        assert_eq!(scene.row(&task.id).as_ref(), board.find(&task.id));
    }
    assert!(scene.row(&TaskId::new()).is_none());
}

/// Compare the selected-task lookup with building the whole sidebar on every edit.
#[test]
#[ignore = "manual timing, run with --ignored --nocapture"]
fn measure_selected_row() {
    let data = data();
    for size in [10, 500] {
        let mut tasks = Vec::new();
        let mut cards = Vec::new();
        for n in 0..size {
            let mut task = data.tasks[n % data.tasks.len()].clone();
            task.id = TaskId::from(format!("task-{n}"));
            let mut card = data.cards[n % data.cards.len()].clone();
            card.id = task.id.clone();
            tasks.push(task);
            cards.push(card);
        }
        let scene = Scene {
            tasks: &tasks,
            cards: &cards,
            inbox: &[],
            now: Timestamp::now(),
        };
        let id = &tasks.last().unwrap().id;
        assert_eq!(scene.row(id).as_ref(), scene.board(None).find(id));
        for full in [true, false] {
            let mut samples = Vec::new();
            for _ in 0..101 {
                let start = std::time::Instant::now();
                let row = if full {
                    scene.board(None).find(id).cloned()
                } else {
                    scene.row(id)
                };
                std::hint::black_box(row);
                samples.push(start.elapsed());
            }
            samples.sort();
            eprintln!(
                "{size} tasks full={full} median={:?} p95={:?}",
                samples[50], samples[95]
            );
        }
    }
}

fn ids(rows: &[Row]) -> Vec<&str> {
    rows.iter().map(|r| r.task.id.as_str()).collect()
}

#[test]
fn a_title_gives_two_letters() {
    assert_eq!(initials("Refacto perf, vague 2"), "RP");
    assert_eq!(initials("l'écran"), "LÉ");
    assert_eq!(initials("cache"), "CA");
    assert_eq!(initials(" "), "?");
}

#[test]
fn a_draft_says_its_last_line() {
    let last = |text: &str| last_words(text);
    assert_eq!(last("One\n\n- [ ] Two\n").as_deref(), Some("Two"));
    assert_eq!(
        last("# Plan\n![capture 1](attachments/capture-1.png)").as_deref(),
        Some("Plan")
    );
    assert_eq!(last("![a](b.png)\n"), None);
}

#[test]
fn a_task_of_one_line_does_not_say_its_name_twice() {
    let mut data = data();
    let mut tasks = data.tasks.iter_mut();
    let task = tasks.find(|t| t.id.as_str() == "t-certificats").unwrap();
    task.description = format!("{}\n", task.title);
    let later = view(&data, None).later;
    let row = later.iter().find(|r| r.task.id.as_str() == "t-certificats");
    assert_eq!(row.unwrap().sentence, tr("ui.board.say.title_only"));
}

#[test]
fn a_draft_says_its_age_not_a_running_time() {
    let mut data = data();
    let id = TaskId::from("t-certificats");
    let at = data.tasks.iter().position(|t| t.id == id).unwrap();
    let now = Timestamp::now();
    let mut when = |seconds: i64| {
        data.tasks[at].updated_at = now - jiff::SignedDuration::from_secs(seconds);
        let b = board(&data.tasks, &data.cards, &data.inbox, None, now);
        let row = b.find(&id).unwrap();
        assert_eq!(row.group, Group::Later);
        row.when.clone()
    };
    assert_eq!(when(24), tr("ui.time.now"));
    assert_eq!(when(5 * 60), trn("ui.time.minutes_ago", 5u32));
    assert_eq!(when(2 * 86_400), trn("ui.time.days_ago", 2u32));
}

#[test]
fn every_task_is_in_one_group() {
    let data = data();
    let b = view(&data, None);
    let shown = b.open() + b.later.len() + b.finished.len();
    assert_eq!(shown, data.tasks.len());
    for row in b.your_turn.iter().chain(&b.moving).chain(&b.waiting) {
        assert!(!row.sentence.is_empty(), "{}", row.task.id);
        assert!(!row.progress.is_empty(), "{}", row.task.id);
    }
    assert!(b.later.iter().all(|r| r.task.status.is_none()));
    assert_eq!(b.proposals.len(), 3);
}

#[test]
fn a_request_puts_the_task_on_your_side_the_overdue_first() {
    let data = data();
    let b = view(&data, None);
    assert_eq!(b.your_turn[0].task.id.as_str(), "t-theme");
    let big = b.find(&TaskId::from("t-vague")).unwrap();
    assert_eq!(big.group, Group::YourTurn);
    assert!(matches!(
        big.decision.as_ref().unwrap().body,
        DecisionBody::Question { .. }
    ));
}

#[test]
fn a_stopped_task_takes_its_place_among_the_requests() {
    let mut data = data();
    // Nobody asks anything for it: what counts is how long it has not moved.
    let mut tasks = data.tasks.iter_mut();
    let stopped = tasks.find(|t| t.id.as_str() == "t-perf").unwrap();
    stopped.updated_at = Timestamp::now() - jiff::SignedDuration::from_mins(7);
    let board = view(&data, None);
    let waits: Vec<_> = (board.your_turn.iter())
        .filter_map(|row| row.decision.as_ref())
        .filter(|decision| !decision.overdue)
        .map(|decision| decision.minutes_ago)
        .collect();
    assert!(waits.is_sorted_by(|a, b| a >= b));
    let ids = ids(&board.your_turn);
    let place = |id: &str| ids.iter().position(|it| *it == id).unwrap();
    assert!(place("t-schema") < place("t-perf") && place("t-perf") < place("t-csv"));
}

#[test]
fn a_question_held_by_the_concierge_waits_for_nobody_yet() {
    let mut data = data();
    let id = TaskId::from("t-vague");
    for d in data.inbox.iter_mut().filter(|d| d.task == id) {
        d.concierge_until = Some(Timestamp::now() + jiff::Span::new().seconds(60));
    }
    assert_eq!(view(&data, None).find(&id).unwrap().group, Group::Moving);
    // The concierge ran out of time: the question is for the human.
    for d in data.inbox.iter_mut().filter(|d| d.task == id) {
        d.concierge_until = Some(Timestamp::now() - jiff::Span::new().seconds(1));
    }
    assert_eq!(view(&data, None).find(&id).unwrap().group, Group::YourTurn);
}

#[test]
fn a_task_whose_agent_works_again_moves_even_when_its_run_is_over() {
    let mut data = data();
    let id = TaskId::from("t-vague");
    for d in data.inbox.iter_mut().filter(|d| d.task == id) {
        d.agent_at_work = true;
    }
    use ExecutionStatus::{Failed, Interrupted, Running, Succeeded};
    for status in [Running, Succeeded, Failed, Interrupted].map(Some) {
        for task in data.tasks.iter_mut().filter(|t| t.id == id) {
            (task.status, task.column) = (status, KanbanColumn::of_task(status, true));
        }
        let b = view(&data, None);
        let row = b.find(&id).unwrap();
        assert_eq!((row.group, &row.decision), (Group::Moving, &None));
        let scene = Scene {
            tasks: &data.tasks,
            cards: &data.cards,
            inbox: &data.inbox,
            now: Timestamp::now(),
        };
        assert!(!task_head(row, &scene).alert, "{status:?}");
    }
}

#[test]
fn a_stuck_task_stays_with_the_moving_ones_on_top() {
    let data = data();
    let b = view(&data, None);
    let azure = b.find(&TaskId::from("t-azure")).unwrap();
    assert_eq!((azure.group, azure.tone), (Group::Moving, Tone::Alert));
    let alerts = b
        .moving
        .iter()
        .take_while(|r| r.tone == Tone::Alert)
        .count();
    assert!(b.moving[alerts..].iter().all(|r| r.tone == Tone::Plain));
}

#[test]
fn a_closed_task_has_its_own_group() {
    let mut data = data();
    let now = Timestamp::now();
    let ago = |hours: i64| now - jiff::Span::new().hours(hours);
    let ended: Vec<usize> = (0..data.tasks.len())
        .filter(|ix| data.tasks[*ix].column == KanbanColumn::Done)
        .take(2)
        .collect();
    data.tasks[ended[0]].closed_at = Some(ago(2));
    data.tasks[ended[1]].closed_at = Some(ago(1));
    let b = view(&data, None);
    // The last one closed comes first.
    let expected = [ended[1], ended[0]].map(|ix| data.tasks[ix].id.as_str());
    assert_eq!(ids(&b.closed), expected);
    assert!(b.finished.iter().all(|r| r.task.closed_at.is_none()));
}

#[test]
fn the_filter_keeps_every_linked_project() {
    let data = data();
    // Linked second to this project.
    assert!(ids(&view(&data, Some("inwink-ui")).your_turn).contains(&"t-vague"));
    // A task without a project shows without filter only.
    assert!(view(&data, None).find(&TaskId::from("t-idee")).is_some());
    assert!(
        view(&data, Some("inwink-ui"))
            .find(&TaskId::from("t-idee"))
            .is_none()
    );
}

#[test]
fn a_task_is_named_after_its_project_then_its_group() {
    let data = data();
    let id = TaskId::from(honeypot_client::mock::board::GROUP_TASK);
    let mut task = data.tasks.into_iter().find(|t| t.id == id).unwrap();
    assert_eq!(linked_text(&task), "inwink");
    task.own_projects = vec!["api".into()];
    task.project_name = Some(String::new());
    assert_eq!(linked_text(&task), "api +1");
    task.own_projects.clear();
    task.groups.clear();
    task.group_names.clear();
    assert_eq!(linked_text(&task), tr("ui.board.no_project"));
}

#[test]
fn the_filter_takes_a_group() {
    let data = data();
    let only = Links {
        projects: vec![],
        groups: vec!["g-inwink".into()],
    };
    let now = Timestamp::now();
    let b = board(&data.tasks, &data.cards, &data.inbox, Some(&only), now);
    let id = TaskId::from(honeypot_client::mock::board::GROUP_TASK);
    assert!(b.find(&id).is_some());
    assert_eq!(b.open() + b.later.len(), 1);
}

#[test]
fn a_blocked_draft_waits_for_the_human_a_planned_one_starts_alone() {
    let mut data = data();
    let id = data
        .tasks
        .iter()
        .find(|t| t.blocked && t.status.is_none())
        .expect("a blocked draft")
        .id
        .clone();
    let at = data.tasks.iter().position(|t| t.id == id).unwrap();
    data.tasks[at].scheduled = None;
    assert_eq!(view(&data, None).find(&id).unwrap().group, Group::Later);
    data.tasks[at].scheduled = Some(honeypot_client::board::Scheduled {
        at: Timestamp::now(),
    });
    assert_eq!(view(&data, None).find(&id).unwrap().group, Group::Waiting);
}

#[test]
fn the_progress_counts_steps_or_items() {
    let steps = TaskProgress {
        done: 1,
        total: 5,
        current: Some("plan".into()),
        steps: Vec::new(),
    };
    assert!(progress_text(&steps).contains('2') && progress_text(&steps).contains('5'));
    let last = TaskProgress { done: 5, ..steps };
    assert!(!progress_text(&last).contains('6'));
    let items = TaskProgress {
        done: 4,
        total: 7,
        current: None,
        steps: Vec::new(),
    };
    assert!(progress_text(&items).contains("57"));
}
