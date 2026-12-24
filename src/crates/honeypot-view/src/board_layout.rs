//! How the Board fills its width: how many cards go side by side in each group, and what a large
//! card tells. The wider the window, the more columns; the fewer tasks move, the more each card
//! says. Widths in logical pixels.

use honeypot_client::board::{BoardTask, TaskProgress};
use honeypot_core::{PlanStatus, PlanStep};

use crate::board::Row;

/// The most cards that need an answer on one row.
pub const MOST_CARDS: usize = 5;

/// The most steps drawn one by one: with more, each would be a speck.
const MOST_SEGMENTS: usize = 24;

/// The characters kept of what was asked; the card cuts the rest at its own height.
const EXCERPT: usize = 600;

/// The space on each side of the page.
pub fn page_side(width: f32) -> f32 {
    if width < 1100. { 24. } else { 32. }
}

/// How many cards of work in progress fit side by side in `content`.
pub fn card_columns(content: f32) -> u16 {
    match content {
        w if w >= 3000. => 5,
        w if w >= 2300. => 4,
        w if w >= 1080. => 3,
        w if w >= 720. => 2,
        _ => 1,
    }
}

/// The same for `count` cards: a row not full gives its room to its cards, up to a third of the
/// width each.
pub fn filled_columns(content: f32, count: usize) -> u16 {
    let fit = card_columns(content);
    let count = u16::try_from(count).unwrap_or(u16::MAX);
    count.clamp(fit.min(3), fit)
}

/// The tasks that only need a line or two: waiting, finished, closed, kept for later.
pub fn small_columns(content: f32) -> u16 {
    match content {
        w if w >= 2300. => 4,
        w if w >= 1600. => 3,
        w if w >= 720. => 2,
        _ => 1,
    }
}

/// The columns of the large cards; `None`: too many tasks move, or the window is too narrow, and
/// they get the usual cards.
pub fn large_columns(content: f32, moving: usize) -> Option<u16> {
    let most = match content {
        w if w >= 2300. => 3,
        w if w >= 1080. => 2,
        _ => return None,
    };
    let moving = u16::try_from(moving).ok()?;
    (1..=most).contains(&moving).then_some(moving)
}

/// The step at work, with the one before and the one after.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NearSteps {
    pub before: Option<String>,
    pub now: Option<String>,
    pub after: Option<String>,
}

/// `None` when the names of the steps are not known, or when the sentence of the task has the only
/// one.
pub fn near_steps(row: &Row) -> Option<NearSteps> {
    let progress = row.task.progress.as_ref()?;
    if progress.steps.is_empty() {
        let now = progress.current.clone();
        let now = now.filter(|step| !row.sentence.contains(step.as_str()))?;
        return Some(NearSteps {
            now: Some(now),
            ..NearSteps::default()
        });
    }
    around(progress)
}

fn around(progress: &TaskProgress) -> Option<NearSteps> {
    let steps = &progress.steps;
    let is = |status: PlanStatus| move |s: &PlanStep| s.status == status;
    let title = |ix: usize| steps.get(ix).map(|s| s.title.clone());
    let now = steps.iter().position(is(PlanStatus::InProgress));
    // Between two steps: what was done last, then what comes.
    let done = &steps[..now.unwrap_or(steps.len())];
    let before = done.iter().rposition(is(PlanStatus::Completed));
    let from = now.map_or(0, |ix| ix + 1);
    let after = steps[from..]
        .iter()
        .position(is(PlanStatus::Pending))
        .map(|ix| from + ix);
    let near = NearSteps {
        before: before.and_then(title),
        now: now.and_then(title),
        after: after.and_then(title),
    };
    (near != NearSteps::default()).then_some(near)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Segment {
    Done,
    Now,
    Todo,
}

/// One piece of the bar for each step; `None`: too many, or their number is not known.
pub fn segments(progress: &TaskProgress) -> Option<Vec<Segment>> {
    if !(1..=MOST_SEGMENTS).contains(&progress.total) {
        return None;
    }
    let piece = |ix: usize| match ix {
        ix if ix < progress.done => Segment::Done,
        ix if ix == progress.done && progress.current.is_some() => Segment::Now,
        _ => Segment::Todo,
    };
    Some((0..progress.total).map(piece).collect())
}

/// What the human asked, as plain text: the description without its Markdown marks, pictures and
/// code. `None` when it says no more than the title.
pub fn asked(task: &BoardTask) -> Option<String> {
    let mut code = false;
    let mut text = String::new();
    for line in task.description.lines().map(str::trim) {
        if line.starts_with("```") {
            code = !code;
            continue;
        }
        if code || line.starts_with("![") {
            continue;
        }
        let line = line.trim_start_matches(['#', '>', '-', '*', '+', ' ']);
        let line = ["[ ] ", "[x] "]
            .iter()
            .find_map(|mark| line.strip_prefix(mark))
            .unwrap_or(line)
            .replace("**", "")
            .replace('`', "");
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if !text.is_empty() {
            text.push(' ');
        }
        text.push_str(line);
    }
    // The title is often the start of the description, cut with "…".
    let title = task.title.trim().trim_end_matches('…').trim_end();
    let more = text.strip_prefix(title).unwrap_or(&text);
    if !more.chars().any(char::is_alphanumeric) {
        return None;
    }
    Some(text.chars().take(EXCERPT).collect())
}

/// Who says what it does now, by the name the screens give it.
pub fn speaker(task: &BoardTask) -> Option<String> {
    let doing = task.doing.as_ref()?;
    if doing.text.trim().is_empty() {
        return None;
    }
    let name = task
        .worktree_list
        .iter()
        .flat_map(|tree| tree.agents.iter().zip(tree.agent_titles()))
        .find(|(agent, _)| agent.id == doing.agent)
        .map(|(_, title)| title);
    Some(name.unwrap_or_else(|| doing.agent.clone()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::{Group, Tone};
    use honeypot_client::BoardClient;
    use honeypot_client::mock::MockClient;
    use honeypot_client::mock::board::BIG_TASK;
    use honeypot_core::TaskId;

    fn task(title: &str, description: &str) -> BoardTask {
        let mut task = MockClient::new()
            .board_task(&TaskId::from(BIG_TASK))
            .unwrap();
        task.title = title.into();
        task.description = description.into();
        task
    }

    fn step(title: &str, status: PlanStatus) -> PlanStep {
        PlanStep {
            title: title.into(),
            status,
        }
    }

    /// The room for the cards in a window of this width.
    fn content(window: f32) -> f32 {
        window - 2. * page_side(window)
    }

    #[test]
    fn a_wider_window_has_more_columns() {
        let widths = [700., 900., 1440., 2560., 3413.].map(content);
        assert_eq!(widths.map(card_columns), [1, 2, 3, 4, 5]);
        assert_eq!(widths.map(small_columns), [1, 2, 2, 4, 4]);
        assert_eq!(usize::from(card_columns(f32::MAX)), MOST_CARDS);
    }

    #[test]
    fn a_row_not_full_gives_its_room_to_its_cards() {
        let wide = content(3413.);
        assert_eq!([1, 3, 4, 9].map(|n| filled_columns(wide, n)), [3, 3, 4, 5]);
        assert_eq!([1, 9].map(|n| filled_columns(content(900.), n)), [2, 2]);
    }

    #[test]
    fn few_tasks_in_progress_get_large_cards() {
        let (wide, laptop) = (content(3413.), content(1440.));
        assert_eq!(large_columns(wide, 1), Some(1));
        assert_eq!(large_columns(wide, 3), Some(3));
        assert_eq!(large_columns(wide, 5), None);
        assert_eq!(large_columns(laptop, 2), Some(2));
        assert_eq!(large_columns(laptop, 3), None);
        assert_eq!(large_columns(content(900.), 1), None);
    }

    #[test]
    fn the_steps_around_the_one_at_work() {
        let mut progress = TaskProgress {
            steps: vec![
                step("read", PlanStatus::Completed),
                step("write", PlanStatus::Completed),
                step("test", PlanStatus::InProgress),
                step("publish", PlanStatus::Pending),
            ],
            ..TaskProgress::default()
        };
        let near = around(&progress).unwrap();
        assert_eq!(near.before.as_deref(), Some("write"));
        assert_eq!(near.now.as_deref(), Some("test"));
        assert_eq!(near.after.as_deref(), Some("publish"));

        progress.steps[2].status = PlanStatus::Completed;
        let near = around(&progress).unwrap();
        assert_eq!(near.before.as_deref(), Some("test"));
        assert_eq!((near.now, near.after.as_deref()), (None, Some("publish")));

        assert_eq!(around(&TaskProgress::default()), None);
    }

    #[test]
    fn a_step_known_alone_is_said_once() {
        let mut task = task("a", "b");
        task.progress = Some(TaskProgress {
            done: 1,
            total: 3,
            current: Some("tests".into()),
            steps: Vec::new(),
        });
        let mut row = Row {
            task,
            group: Group::Moving,
            decision: None,
            more: 0,
            sentence: "No progress for 25 min".into(),
            tone: Tone::Alert,
            done: 0.3,
            progress: String::new(),
            when: String::new(),
        };
        assert_eq!(near_steps(&row).unwrap().now.as_deref(), Some("tests"));
        row.sentence = "Step “tests”".into();
        assert_eq!(near_steps(&row), None);
    }

    #[test]
    fn the_bar_has_one_piece_for_each_step() {
        let mut progress = TaskProgress {
            done: 1,
            total: 3,
            current: Some("test".into()),
            steps: Vec::new(),
        };
        use Segment::*;
        assert_eq!(segments(&progress), Some(vec![Done, Now, Todo]));
        progress.current = None;
        assert_eq!(segments(&progress), Some(vec![Done, Todo, Todo]));
        progress.total = 200;
        assert_eq!(segments(&progress), None);
        progress.total = 0;
        assert_eq!(segments(&progress), None);
    }

    #[test]
    fn what_was_asked_reads_as_plain_text() {
        let long = task(
            "Export",
            "# Export\n\n- [ ] Write the **CSV** file\n```\ncode\n```\n![](a.png)\n> with `;`",
        );
        assert_eq!(
            asked(&long).as_deref(),
            Some("Export Write the CSV file with ;")
        );
    }

    #[test]
    fn a_description_that_repeats_the_title_is_left_out() {
        assert_eq!(asked(&task("Fix the menu", "Fix the menu.")), None);
        assert_eq!(asked(&task("Fix the menu", "")), None);
        let cut = task("Fix the me…", "Fix the menu on phones");
        assert_eq!(asked(&cut).as_deref(), Some("Fix the menu on phones"));
    }

    #[test]
    fn the_agent_that_speaks_has_its_name() {
        let mut task = task("a", "b");
        let id = task.doing.as_ref().unwrap().agent.clone();
        assert!(speaker(&task).is_some());
        task.worktree_list.clear();
        assert_eq!(speaker(&task), Some(id));
        task.doing = None;
        assert_eq!(speaker(&task), None);
    }
}
