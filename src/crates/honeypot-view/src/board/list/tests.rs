use honeypot_client::mock::MockClient;
use honeypot_client::{BoardClient, ServiceClient, VisitClient};
use jiff::Timestamp;

use super::*;
use crate::board::since;

/// The Board of the demo, whatever the hour.
fn on_demo<T>(check: impl FnOnce(&Board, &Scene<'_>, Option<&Visit>) -> T) -> T {
    let client = MockClient::new();
    let (tasks, cards) = (client.board().unwrap(), client.kanban().unwrap());
    let (inbox, visit) = (client.inbox().unwrap(), client.visit().unwrap());
    let scene = Scene {
        tasks: &tasks,
        cards: &cards,
        inbox: &inbox,
        now: Timestamp::now(),
    };
    check(&scene.board(None), &scene, visit.as_ref())
}

fn ids(rows: &[Row]) -> Vec<TaskId> {
    rows.iter().map(|row| row.task.id.clone()).collect()
}

#[test]
fn the_counts_of_the_list_are_those_of_the_board() {
    on_demo(|board, scene, visit| {
        let filters = filters(board, scene, visit);
        let count = |filter| filters.iter().find(|f| f.filter == filter).unwrap().count;
        // Without a filter: the tasks of the cards, group by group.
        let sections = sections(board, None, scene, visit);
        for group in Group::ALL {
            let mut listed: Vec<TaskId> = (sections.iter())
                .filter(|s| match s.part {
                    Part::Of(part) => part == group,
                    Part::Watch => matches!(group, Group::Moving | Group::Waiting),
                })
                .flat_map(|s| s.rows.iter())
                .filter(|row| row.group == group)
                .map(|row| row.task.id.clone())
                .collect();
            let mut cards = ids(board.rows(group));
            listed.sort();
            cards.sort();
            assert_eq!(listed, cards, "{group:?}");
        }
        assert_eq!(count(Some(Filter::Yours)), board.your_turn.len());
        assert_eq!(count(Some(Filter::Yours)), badge(board).unwrap());
        assert!(count(None) >= board.open());
        // The band of the cards counts the same points.
        let band = since(board, scene, visit);
        let to_check = band
            .standing
            .iter()
            .find(|item| item.filter == Filter::PointsToCheck);
        assert_eq!(
            count(Some(Filter::PointsToCheck)),
            to_check.map_or(0, |i| i.count)
        );
        // Every new thing of the band is behind the dot of a task.
        let new = Filter::New.item(board, scene, visit).unwrap();
        for item in &band.news {
            assert!(item.tasks.iter().all(|task| new.tasks.contains(task)));
        }
        assert_eq!(count(Some(Filter::New)), new.tasks.len());
    });
}

#[test]
fn a_filter_shows_as_many_tasks_as_it_says() {
    on_demo(|board, scene, visit| {
        for FilterCount { filter, count } in filters(board, scene, visit) {
            let Some(filter) = filter else { continue };
            let shown = sections(board, Some(filter), scene, visit);
            let rows: Vec<&Row> = shown.iter().flat_map(|s| s.rows.iter()).collect();
            let sum: usize = rows.iter().map(|r| filter.count(r, scene, visit)).sum();
            assert_eq!(sum, count, "{filter:?}");
            if filter != Filter::PointsToCheck {
                assert_eq!(rows.len(), count, "{filter:?}");
            }
            if filter == Filter::New {
                assert!(rows.iter().all(|row| line(row, scene, visit).is_new));
            }
            for section in &shown {
                assert!(section.rows.len() <= section.total, "{:?}", section.part);
            }
        }
    });
}

#[test]
fn a_filter_gives_the_title_and_an_empty_one_leaves_it() {
    let _fr = honeypot_i18n::use_locale_here("fr");
    on_demo(|board, scene, visit| {
        let blocked = Some(Filter::Blocked);
        let count = Filter::Blocked.item(board, scene, visit).unwrap().count;
        let said = title(board, blocked, scene, visit);
        assert_eq!(said.unwrap(), format!("{count} tâches bloquées"));
        assert_eq!(nothing(board, blocked, scene, visit), None);
        let shown = sections(board, blocked, scene, visit);
        assert_eq!(
            shown[0].count(),
            format!("{} sur {}", shown[0].rows.len(), board.moving.len())
        );
        assert_eq!(
            sections(board, None, scene, visit)[0].count(),
            board.your_turn.len().to_string()
        );

        let empty = Board::default();
        assert_eq!(title(&empty, blocked, scene, visit), None);
        assert_eq!(
            nothing(&empty, blocked, scene, visit).as_deref(),
            Some("Aucune tâche bloquée")
        );
        assert_eq!(nothing(&empty, None, scene, visit), None);
        // A zero keeps its place.
        assert_eq!(filters(&empty, scene, visit).len(), 5);
    });
}

#[test]
fn only_a_permission_is_answered_on_the_line() {
    let _fr = honeypot_i18n::use_locale_here("fr");
    on_demo(|board, scene, visit| {
        let of = |id: &str| line(board.find(&TaskId::from(id)).unwrap(), scene, visit);
        assert!(of("t-dates").allows);
        assert!(!of("t-csv").allows && of("t-csv").others.is_none());
        // It asks for a permission or not, the work goes on: its answer is on its page.
        for row in &board.moving {
            assert!(!line(row, scene, visit).allows);
        }
        let finished = board.finished.iter();
        for row in finished {
            let said = line(row, scene, visit).measure;
            assert!(said.is_none_or(|said| said.contains("fichier")));
        }
    });
}

#[test]
fn the_arrows_go_from_line_to_line_and_stop_at_the_ends() {
    let shown = ["a", "b", "c"].map(TaskId::from);
    let go = |from: Option<&str>, up| {
        let from = from.map(TaskId::from);
        step(&shown, from.as_ref(), up).unwrap().to_string()
    };
    assert_eq!([go(None, false), go(None, true)], ["a", "c"]);
    assert_eq!([go(Some("a"), false), go(Some("c"), false)], ["b", "c"]);
    assert_eq!([go(Some("b"), true), go(Some("a"), true)], ["a", "a"]);
    // The chosen one left the screen.
    assert_eq!(go(Some("gone"), false), "a");
    assert_eq!(step(&[], None, false), None);
}

#[test]
fn the_badge_counts_what_waits_and_shows_nothing_at_zero() {
    on_demo(|board, _, _| {
        assert_eq!(badge(board), Some(board.your_turn.len()));
        let mut calm = board.clone();
        calm.your_turn.clear();
        assert_eq!(badge(&calm), None);
    });
    assert_eq!([3, 9, 10].map(badge_text), ["3", "9", "9+"]);
}

#[test]
fn intact_groups_borrow_their_rows() {
    on_demo(|board, _, _| {
        let sections = of_kept(board, board);
        assert!(
            sections
                .iter()
                .any(|s| matches!(s.rows, std::borrow::Cow::Borrowed(_)))
        );
    });
}

#[test]
#[ignore = "measure process memory with 1000 large task descriptions"]
fn measure_board_rows() {
    on_demo(|board, _, _| {
        let mut row = board.your_turn[0].clone();
        row.task.description = "x".repeat(32768);
        let all = Board {
            your_turn: vec![row; 1000],
            ..Default::default()
        };
        let owned = std::env::var_os("HP_BENCH_OWNED").is_some();
        let copy = owned.then(|| all.clone());
        let shown = copy.as_ref().unwrap_or(&all);
        let mut sections = of_kept(&all, shown);
        if owned {
            for section in &mut sections {
                section.rows.to_mut();
            }
        }
        let partition = owned.then(|| shown.clone().without_watched());
        std::thread::sleep(std::time::Duration::from_millis(100));
        std::hint::black_box((partition, sections));
    });
}
