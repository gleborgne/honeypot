//! How many reads a screen costs: when it opens, when something happens, when nothing does. Counts
//! only, never durations.

use honeypot_api::changes::{Change, Topic};

use super::*;
use crate::mock::board::BIG_TASK;

/// What the page of a task asks for, with what surrounds it on every screen.
fn page(cached: &CachedClient, task: &TaskId) {
    let _ = cached.projects();
    let _ = cached.project_tree();
    let _ = cached.kanban();
    let _ = cached.board();
    let _ = cached.inbox();
    let _ = cached.accounts();
    let _ = cached.counters();
    let _ = cached.visit();
    let _ = cached.tries();
    let _ = cached.concierge();
    let _ = cached.orchestrations();
    let _ = cached.agents(None);
    let _ = cached.thread(task);
    let _ = cached.task_agents(task);
    let _ = cached.documents(task);
    let _ = cached.notes(task);
    let _ = cached.task_info(task);
    let _ = cached.execution(task);
    let _ = cached.places(task);
    let _ = cached.team(task, None);
}

struct Screen {
    cached: CachedClient,
    task: TaskId,
}

impl Screen {
    /// The page is open, and the service answers its events.
    fn open() -> Self {
        let cached = CachedClient::new(Arc::new(MockClient::new()));
        cached.shared.hear(&ServiceEvent::Connected);
        let screen = Self {
            cached,
            task: BIG_TASK.into(),
        };
        screen.reads();
        // Past the time two Git reads are kept apart.
        for entry in screen.cached.shared.state().entries.values_mut() {
            entry.fetched -= PLACES_APART;
        }
        screen
    }

    /// The reads the page asks for now, until it has no more to ask.
    fn reads(&self) -> u64 {
        let shared = &self.cached.shared;
        let before = shared.state().asked;
        loop {
            page(&self.cached, &self.task);
            let limit = Instant::now() + Duration::from_secs(10);
            loop {
                let state = shared.state();
                if state.queued.is_empty() {
                    break;
                }
                drop(state);
                assert!(Instant::now() < limit, "a read never ends");
                std::thread::sleep(Duration::from_millis(1));
            }
            let state = shared.state();
            let settled = state.asked;
            drop(state);
            page(&self.cached, &self.task);
            let state = shared.state();
            if state.queued.is_empty() && state.asked == settled {
                return settled - before;
            }
        }
    }

    /// The reads that follow an event.
    fn after(&self, change: Change) -> u64 {
        self.cached.shared.hear(&ServiceEvent::Touched(change));
        self.reads()
    }
}

#[test]
fn nothing_is_read_while_nothing_happens() {
    let screen = Screen::open();
    assert_eq!(screen.reads(), 0);
    // The event stream dropped: nobody says any more what changes.
    let lost = ServiceEvent::Disconnected("gone".into());
    screen.cached.shared.hear(&lost);
    for entry in screen.cached.shared.state().entries.values_mut() {
        entry.fetched -= TTL;
    }
    assert!(screen.reads() > 10);
}

#[test]
fn an_agent_of_another_task_costs_the_lists_only() {
    let screen = Screen::open();
    let other = |topics| Change::in_task("t-other".into(), topics);
    assert_eq!(screen.after(other(&[Topic::Talk])), 2, "both lists");
    assert_eq!(screen.after(other(&[Topic::Talk, Topic::Files])), 2);
    assert!(screen.after(other(&[Topic::Work])) <= 8);
    assert_eq!(screen.after(other(&[Topic::Glance])), 2);
}

#[test]
fn back_in_front_of_the_app_the_files_are_looked_at_again() {
    let screen = Screen::open();
    let before = screen.reads();
    assert_eq!(before, 0);
    screen.cached.look_at_files();
    let reads = screen.reads();
    assert!((1..=4).contains(&reads), "{reads} reads");
}

#[test]
fn a_visit_reads_only_the_visit() {
    let screen = Screen::open();
    assert_eq!(screen.after(Change::of(&[Topic::Visit])), 1);
    // A report that was read is no longer new: on the board, and in the documents.
    assert_eq!(
        screen.after(Change::of(&[Topic::Visit, Topic::Read])),
        3,
        "the visit, the board and the documents"
    );
}

#[test]
fn what_nobody_can_say_reads_everything_again() {
    let screen = Screen::open();
    let all = screen.after(Change::of(&[Topic::Everything]));
    assert_eq!(all, 20, "one for each value of the page");
    // A burst longer than what is remembered catches the reads on their way.
    let shared = &screen.cached.shared;
    let asked = shared.state().asks();
    let far = Change::in_task("t-other".into(), &[Topic::Files]);
    assert!(!shared.state().touched_since(&Key::Visit, asked));
    for _ in 0..=300 {
        shared.hear(&ServiceEvent::Touched(far.clone()));
    }
    assert!(shared.state().touched_since(&Key::Visit, asked));
}

/// The answer is the same, so no screen hears of it: the cache asks once more on its own.
#[test]
fn a_change_during_a_read_is_not_lost() {
    let hold = Arc::new(MockDown {
        hold: Some(Barrier::new(2)),
        ..MockDown::new(false)
    });
    let cached = CachedClient::new(Arc::clone(&hold) as Arc<dyn ServiceClient>);
    cached.shared.hear(&ServiceEvent::Connected);
    assert_eq!(cached.projects(), Err(ClientError::Loading));
    let gate = hold.hold.as_ref().unwrap();
    gate.wait();
    let change = Change::in_task(BIG_TASK.into(), &[Topic::Work]);
    cached.shared.hear(&ServiceEvent::Touched(change));
    gate.wait();
    let limit = Instant::now() + Duration::from_secs(10);
    while hold.asked.load(Ordering::Relaxed) < 2 || !cached.shared.state().queued.is_empty() {
        assert!(Instant::now() < limit, "it is not read again");
        thread::sleep(Duration::from_millis(1));
    }
    assert!(!cached.shared.state().entries[&Key::Projects].stale);
}

#[test]
fn files_wait_for_no_list_and_lists_for_no_file() {
    let mut state = State::default();
    let places = Key::Places(BIG_TASK.into());
    state.queue.extend([places.clone(), Key::Board]);
    assert_eq!(state.next(Lane::Rest), Some(Key::Board));
    assert_eq!(state.next(Lane::Rest), None);
    assert_eq!(state.next(Lane::Files), Some(places));
}
