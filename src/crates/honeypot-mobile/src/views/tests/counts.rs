//! The Board, its compact list, the task bar and the phone count the same things.

use honeypot_client::VisitClient;
use honeypot_core::TaskId;
use honeypot_view::board::list::{self, Part};
use honeypot_view::board::{Group, Scene, since};
use jiff::Timestamp;

use super::*;

/// The ids of a list of rows, or of a list of names.
fn ids(list: &Value) -> Vec<String> {
    let list = list.as_array().expect("list").iter();
    list.map(|item| {
        let id = item.as_str().or_else(|| item["id"].as_str());
        id.expect("id").to_owned()
    })
    .collect()
}

fn names<'a>(tasks: impl IntoIterator<Item = &'a TaskId>) -> Vec<String> {
    tasks.into_iter().map(ToString::to_string).collect()
}

fn find<'a>(list: &'a Value, key: &str, value: &Value) -> &'a Value {
    let mut list = list.as_array().expect("list").iter();
    list.find(|item| &item[key] == value).expect("item")
}

fn sorted(mut ids: Vec<String>) -> Vec<String> {
    ids.sort();
    ids
}

#[tokio::test]
async fn the_board_the_list_and_the_phone_count_the_same() {
    let phone = Phone::on(MockClient::new()).await;
    let shown = phone.read("/api/board?lang=en").await;

    let (tasks, cards) = (phone.pc.board().unwrap(), phone.pc.kanban().unwrap());
    let (inbox, visit) = (phone.pc.inbox().unwrap(), phone.pc.visit().unwrap());
    let scene = Scene {
        tasks: &tasks,
        cards: &cards,
        inbox: &inbox,
        now: Timestamp::now(),
    };
    let visit = visit.as_ref();
    let _english = honeypot_i18n::use_locale_here("en");
    let board = scene.board(None);

    // The groups: the cards of the Board, those of the phone, and the sections of the list.
    let all = list::sections(&board, None, &scene, visit);
    let everything = find(&shown["filters"], "filter", &Value::Null);
    let groups = shown["groups"].as_array().expect("groups");
    // The tasks finished yesterday have a group only when there are some.
    let count = |kind: &str| -> Vec<String> {
        let group = groups.iter().find(|group| group["kind"] == kind);
        group.map_or_else(Vec::new, |group| ids(&group["rows"]))
    };
    let mut on_phone = [
        count("your_turn"),
        count("moving"),
        count("waiting"),
        count("later"),
        count("done_today"),
        [count("done_yesterday"), count("done_earlier")].concat(),
        count("closed"),
    ];
    // The tasks to watch are taken out of their group, on the PC and on the phone.
    let watched = board.watched();
    assert!(!watched.is_empty());
    assert_eq!(
        count("watch"),
        names(watched.iter().map(|row| &row.task.id))
    );
    for row in &watched {
        let group = Group::ALL.into_iter().position(|group| group == row.group);
        on_phone[group.expect("a group")].push(row.task.id.to_string());
    }
    for (group, on_phone) in Group::ALL.into_iter().zip(&mut on_phone) {
        let cards = names(board.rows(group).iter().map(|row| &row.task.id));
        let lines = (all.iter())
            .filter(|section| match section.part {
                Part::Of(part) => part == group,
                Part::Yesterday => group == Group::DoneEarlier,
                // Taken out of these two.
                Part::Watch => matches!(group, Group::Moving | Group::Waiting),
            })
            .flat_map(|section| {
                let rows = section.rows.iter().filter(|row| row.group == group);
                names(rows.map(|row| &row.task.id))
            })
            .collect();
        let cards = sorted(cards);
        assert_eq!(cards, sorted(lines), "{group:?} in the list");
        assert_eq!(
            cards,
            sorted(std::mem::take(on_phone)),
            "{group:?} on the phone"
        );
    }

    // The filters: the chips, what each one keeps, and its words.
    let filters = list::filters(&board, &scene, visit);
    let chips: Vec<&Value> = (shown["filters"].as_array().expect("filters").iter())
        .filter(|filter| filter["chip"] == true)
        .collect();
    assert_eq!(chips.len(), filters.len());
    for (chip, filter) in chips.into_iter().zip(&filters) {
        let name = filter.label();
        assert_eq!(chip["filter"], json!(filter.filter), "{name}");
        assert_eq!(chip["label"], json!(name));
        assert_eq!(chip["count"], json!(filter.count), "{name}");
        let title = list::title(&board, filter.filter, &scene, visit);
        assert_eq!(chip["title"], json!(title), "{name}");
        let sections = list::sections(&board, filter.filter, &scene, visit);
        let on_phone = chip["sections"].as_array().expect("sections");
        assert_eq!(on_phone.len(), sections.len(), "{name}");
        for (on_phone, section) in on_phone.iter().zip(&sections) {
            assert_eq!(on_phone["title"], json!(section.part.title()));
            assert_eq!(on_phone["count"], json!(section.count()));
            let rows = names(section.rows.iter().map(|row| &row.task.id));
            assert_eq!(ids(&on_phone["tasks"]), rows, "{name}");
        }
    }

    // The band of the visit counts like the filters.
    let band = since(&board, &scene, visit);
    let mut said = 0;
    for item in band.news.iter().chain(&band.standing) {
        let filter = find(&shown["filters"], "filter", &json!(item.filter));
        assert_eq!(filter["count"], json!(item.count), "{:?}", item.filter);
        said += 1;
    }
    assert!(said > 0);

    // "Your turn" is one number: on the Board, over the list, on the phone, on the task bar.
    let yours = find(&shown["filters"], "filter", &json!("yours"));
    assert_eq!(yours["count"], json!(board.your_turn.len()));
    assert_eq!(list::badge(&board), Some(board.your_turn.len()));
    assert_eq!(
        shown["title"],
        json!(list::badge_words(board.your_turn.len()))
    );
    assert_eq!(everything["nothing"], Value::Null);
}
