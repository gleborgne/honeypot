use super::*;
use honeypot_client::mock::MockClient;
use honeypot_client::mock::board::GROUP_TASK;
use honeypot_client::{BoardClient, GroupsClient, Links, ServiceClient};
use jiff::Timestamp;

struct Data {
    tree: ProjectTree,
    projects: Vec<ProjectSummary>,
    board: Board,
}

fn data(mock: &MockClient) -> Data {
    let (tasks, cards) = (mock.board().unwrap(), mock.kanban().unwrap());
    let inbox = mock.inbox().unwrap();
    Data {
        tree: mock.project_tree().unwrap(),
        projects: mock.projects().unwrap(),
        board: board(
            &Scene {
                tasks: &tasks,
                cards: &cards,
                inbox: &inbox,
                now: Timestamp::now(),
            },
            Sort::Oldest,
        ),
    }
}

fn opened(nodes: &[&str]) -> BTreeMap<String, bool> {
    nodes.iter().map(|n| ((*n).to_owned(), true)).collect()
}

/// One word per line: what it is, after its depth.
fn drawn(data: &Data, query: &str, running_only: bool, open: &BTreeMap<String, bool>) -> String {
    let look = Look {
        query,
        running_only,
        open,
    };
    lines(&data.tree, &data.projects, &data.board, look)
        .iter()
        .filter(|line| !matches!(line.kind, Kind::Worktree(_)))
        .map(|line| {
            let text = match &line.kind {
                Kind::Head(head) => head.node.key(),
                Kind::Task(task) => format!("task/{}", task.row.task.id),
                Kind::Finished { count, .. } => format!("finished/{count}"),
                Kind::Empty(_) => "empty".into(),
                Kind::Worktree(_) => unreachable!(),
            };
            format!("{}{text}", "  ".repeat(line.depth))
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn head(data: &Data, key: &str, open: &BTreeMap<String, bool>) -> Head {
    let look = Look {
        query: "",
        running_only: false,
        open,
    };
    lines(&data.tree, &data.projects, &data.board, look)
        .into_iter()
        .find_map(|line| match line.kind {
            Kind::Head(head) if head.node.key() == key => Some(head),
            _ => None,
        })
        .unwrap()
}

#[test]
fn the_worktrees_are_under_their_task_and_counted_on_its_project() {
    let data = data(&MockClient::new());
    let open = opened(&["project/inwink-front"]);
    let look = Look {
        query: "",
        running_only: false,
        open: &open,
    };
    let lines = lines(&data.tree, &data.projects, &data.board, look);
    let at = lines
        .iter()
        .position(|l| matches!(&l.kind, Kind::Task(t) if t.row.task.worktree_list.len() == 3))
        .unwrap();
    let names: Vec<_> = lines[at + 1..]
        .iter()
        .map_while(|line| match &line.kind {
            Kind::Worktree(w) => Some(w.worktree.name.as_deref()),
            _ => None,
        })
        .collect();
    assert_eq!(names, [Some("images"), Some("refacto-hooks"), None]);
    assert!(head(&data, "project/inwink-front", &open).worktrees >= 3);
}

#[test]
fn the_groups_come_first_and_the_projects_are_folded() {
    let data = data(&MockClient::new());
    let text = drawn(&data, "", false, &BTreeMap::new());
    let place = |what: &str| {
        text.lines()
            .position(|line| line == what)
            .unwrap_or_else(|| panic!("{what} in\n{text}"))
    };
    assert!(place("group/g-inwink") < place("  group/g-sites"));
    assert!(place("  group/g-sites") < place("  project/inwink-front"));
    assert!(place("  project/inwink-front") < place("group/g-perso"));
    assert!(place("group/g-perso") < place("project/api"));
    assert_eq!(text.lines().last(), Some("loose"));
    // A task of the whole group is under the group itself.
    assert!(place(&format!("  task/{GROUP_TASK}")) < place("  group/g-sites"));
}

#[test]
fn a_group_counts_a_shared_task_once() {
    let mock = MockClient::new();
    let task = mock
        .board()
        .unwrap()
        .into_iter()
        .find(|t| t.own_projects == [ProjectId::from("inwink-front")])
        .unwrap()
        .id;
    let none = BTreeMap::new();
    let total = |head: &Head| {
        let c = head.counts;
        c.your_turn + c.moving + c.waiting + c.later
    };
    let before = data(&mock);
    let both = vec!["inwink-front".into(), "api-events".into()];
    mock.link_task(&task, Links::from(both)).unwrap();
    let after = data(&mock);
    let group = |d: &Data| total(&head(d, "group/g-inwink", &none));
    let api = |d: &Data| total(&head(d, "project/api-events", &none));
    assert_eq!(group(&after), group(&before));
    assert_eq!(api(&after), api(&before) + 1);

    let open = opened(&["project/api-events"]);
    let look = Look {
        query: "",
        running_only: false,
        open: &open,
    };
    let also = lines(&after.tree, &after.projects, &after.board, look)
        .into_iter()
        .find_map(|line| match line.kind {
            Kind::Task(line) if line.row.task.id == task => Some(line.also),
            _ => None,
        });
    assert_eq!(also.unwrap().len(), 1);
}

#[test]
fn previews_follow_the_board_cards_in_the_selected_order() {
    let mock = MockClient::new();
    let scene = Scene {
        tasks: &mock.board().unwrap(),
        cards: &mock.kanban().unwrap(),
        inbox: &mock.inbox().unwrap(),
        now: Timestamp::now(),
    };
    let mut expected = scene.board(None);
    sort_by_held(&mut expected.your_turn, scene.tasks);
    let actual = board(&scene, Sort::Unblocks);
    assert_eq!(actual.your_turn.len(), expected.your_turn.len());
    for (row, card) in actual.your_turn.iter().zip(expected.your_turn) {
        assert_eq!(row.task.id, card.task.id);
        assert_eq!(row.sentence, sentence(&card, &scene).whole());
    }
}

#[test]
fn a_folded_project_says_its_most_pressing_task() {
    let data = data(&MockClient::new());
    let key = "project/inwink-front";
    let folded = head(&data, key, &BTreeMap::new());
    assert!(!folded.open && folded.live());
    let first = data
        .board
        .your_turn
        .iter()
        .find(|row| {
            row.task
                .own_projects
                .contains(&ProjectId::from("inwink-front"))
        })
        .unwrap();
    let news = folded.news.unwrap();
    assert_eq!(&news.text[news.emphasis.unwrap()], first.task.title);
    assert!(news.text.ends_with(&first.sentence));
    let expanded = head(&data, key, &opened(&[key]));
    assert_eq!(expanded.news, None);
    assert_eq!(expanded.counts, folded.counts);
    assert_eq!(head(&data, "project/api", &BTreeMap::new()).news, None);
}

#[test]
fn heading_counts_distinct_projects_and_handles_unassigned_tasks() {
    let Data {
        projects,
        mut board,
        ..
    } = data(&MockClient::new());
    let total = projects.len();
    let all = trn("ui.tree.projects", total);
    board.your_turn.truncate(2);
    board.your_turn[0].task.own_projects = vec![projects[0].id.clone(), projects[1].id.clone()];
    board.your_turn[1].task.own_projects = vec![projects[1].id.clone()];
    assert_eq!(
        title(&projects, &board),
        (
            trn("ui.tree.title.yours", 2),
            trf(
                "ui.tree.title.in",
                &[
                    ("projects", trn("ui.tree.projects", 2)),
                    ("total", total.to_string())
                ]
            )
        )
    );
    board.your_turn[1].task.own_projects.clear();
    assert_eq!(title(&projects, &board).1, all);
    board.your_turn.clear();
    assert_eq!(title(&projects, &board), (all, tr("ui.tree.title.quiet")));
}

#[test]
fn a_search_opens_what_holds_the_task_and_hides_the_rest() {
    let data = data(&MockClient::new());
    let text = drawn(&data, "certificats", false, &BTreeMap::new());
    assert_eq!(text, format!("group/g-inwink\n  task/{GROUP_TASK}"));
    // The name of a group shows all of it, as it was folded.
    let text = drawn(&data, "SITES", false, &BTreeMap::new());
    assert_eq!(
        text,
        "group/g-inwink\n  group/g-sites\n    project/site-web"
    );
    assert_eq!(drawn(&data, "zzz", false, &BTreeMap::new()), "");
}

#[test]
fn only_what_is_under_way_hides_the_drafts_and_the_finished_tasks() {
    let data = data(&MockClient::new());
    let every = nodes(&data.tree, &data.projects);
    let open: BTreeMap<String, bool> = every.iter().map(|n| (n.key(), true)).collect();
    let look = Look {
        query: "",
        running_only: true,
        open: &open,
    };
    let lines = lines(&data.tree, &data.projects, &data.board, look);
    assert!(!lines.is_empty());
    for line in lines {
        match line.kind {
            Kind::Head(head) => assert!(head.live(), "{}", head.name),
            Kind::Task(task) => assert!(is_live(task.row), "{}", task.row.task.id),
            Kind::Worktree(_) => {}
            Kind::Finished { .. } | Kind::Empty(_) => panic!("nothing finished or empty"),
        }
    }
}

#[test]
fn an_empty_group_says_so() {
    let mock = MockClient::new();
    mock.create_group("Neuf", None, &[]).unwrap();
    let text = drawn(&data(&mock), "neuf", false, &BTreeMap::new());
    assert!(text.ends_with("\n  empty"), "{text}");
}

#[test]
fn everything_folds_at_once() {
    let data = data(&MockClient::new());
    let every = nodes(&data.tree, &data.projects);
    assert!(any_open(&every, &BTreeMap::new()));
    let folded: BTreeMap<String, bool> = every.iter().map(|n| (n.key(), false)).collect();
    assert!(!any_open(&every, &folded));
}
