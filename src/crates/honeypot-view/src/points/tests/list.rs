//! The groups, their order, and what each row says.

use honeypot_client::board::BoardTask;
use honeypot_client::points::When;
use honeypot_core::PrivatePoint;
use honeypot_core::projection::{PointCount, PointRound, PointState};

use super::sample::*;
use crate::points::*;

fn mine() -> Vec<PrivatePoint> {
    vec![PrivatePoint {
        id: "p-1".into(),
        at: ago(30),
        text: "Demander au client".into(),
        place: None,
    }]
}

fn sight(task: &BoardTask) -> Sight<'_> {
    Sight::new(task, noon())
}

#[test]
fn one_handled_point_is_said_in_the_singular() {
    assert_eq!(
        both(|| handled_words((1, 4))),
        ["1 traité sur 4", "1 handled out of 4"]
    );
}

#[test]
fn the_groups_come_in_the_order_the_human_acts() {
    let task = every_state();
    let (mine, route) = (mine(), route(When::EndOfTurn));
    let told = both(|| {
        let list = point_list(&Sight {
            private: &mine,
            route: Some(&route),
            ..sight(&task)
        });
        assert_eq!(list.empty, None);
        assert_eq!(list.add, Some(honeypot_i18n::tr("ui.points.add")));
        let mut lines = vec![format!("{} | {}", list.title, list.count.unwrap())];
        lines.extend((list.groups.iter()).map(|g| format!("{} {} | {}", g.title, g.count, g.why)));
        let closed = list.closed.unwrap();
        lines.push(format!("{} | {}", closed.title, closed.detail));
        lines
    });
    assert_eq!(
        told[0],
        [
            "Points | 2 traités sur 9",
            "À vérifier 1 | Un agent dit que c'est fait",
            "À reprendre 2 | Pas terminé, à redonner à un agent",
            "Envoyé 1 | Dev le lira à la fin de son tour",
            "En cours 1 | Un agent y travaille",
            "Disponibles 2 | Personne ne les a encore reçus",
            "Pour moi 1 | Aucun agent ne le voit",
            "2 traités | 1 vérifié, 1 écarté",
        ]
    );
    assert_eq!(
        told[1],
        [
            "Points | 2 handled out of 9",
            "To review 1 | An agent says it is done",
            "To resume 2 | Not finished, to give to an agent again",
            "Sent 1 | Dev will read it at the end of its turn",
            "In progress 1 | An agent is working on it",
            "Available 2 | Nobody has received them yet",
            "For me 1 | No agent sees it",
            "2 handled | 1 reviewed, 1 dropped",
        ]
    );
}

#[test]
fn each_row_says_what_is_known_since() {
    let task = every_state();
    let rows = both(|| {
        let rows = task.points.iter().map(|p| point_row(&sight(&task), p));
        rows.map(|r| (r.title, r.line, r.side, r.leaves))
            .collect::<Vec<_>>()
    });
    let line = |lang: usize, n: usize| rows[lang][n].1.clone().unwrap_or_default();
    assert_eq!(
        rows[0][0].0,
        "Le menu reste ouvert Quand on appuie sur Échap."
    );
    assert_eq!(
        line(0, 0),
        "Dev : Échap ferme le menu partout. Deuxième tour."
    );
    assert_eq!(
        line(1, 0),
        "Dev: Échap ferme le menu partout. Second round."
    );
    assert_eq!(line(0, 1), "À refaire : Encore floues sur la carte.");
    let [fr, en] = both(|| clock(ago(96)));
    assert_eq!(
        line(0, 2),
        format!("Dev s'est arrêté à {fr} : « Il me manque la largeur voulue. »")
    );
    assert_eq!(
        line(1, 2),
        format!("Dev stopped at {en}: “Il me manque la largeur voulue.”")
    );
    let [fr, _] = both(|| clock(ago(10)));
    assert_eq!(line(0, 3), format!("Envoyé à Dev, à {fr}"));
    assert_eq!(rows[0][4].2.as_deref(), Some("Dev, 6 min"));
    assert_eq!(rows[0][5].3.as_deref(), Some("Partira avec ta relecture"));
    assert_eq!(rows[1][5].3.as_deref(), Some("Leaves with your review"));
    assert_eq!([&rows[0][6].0, &rows[1][6].0], ["Une image", "A picture"]);
    assert_eq!(line(0, 7), "");
    assert_eq!(line(1, 8), "Dropped: Le client la garde.");
}

#[test]
fn only_what_can_leave_has_a_box() {
    let mut task = every_state();
    let ticks = |task: &BoardTask| {
        let rows = task.points.iter().map(|p| point_row(&sight(task), p));
        let ticked = rows.filter(|r| r.tick.is_some());
        ticked.map(|r| r.number.unwrap()).collect::<Vec<_>>()
    };
    assert_eq!(ticks(&task), [12, 13, 16, 17]);
    task.closed_at = Some(noon());
    assert_eq!(ticks(&task), [12, 13, 16, 17]);
    assert!(point_list(&sight(&task)).add.is_some());
}

#[test]
fn no_point_at_all_says_what_a_point_is() {
    let bare = task(Vec::new());
    let list = both(|| point_list(&sight(&bare)));
    assert_eq!((&list[0].count, &list[0].closed), (&None, &None));
    let titles = list.map(|list| list.empty.unwrap().title);
    assert_eq!(titles, ["Aucun point pour l'instant", "No points yet"]);
    // A point for the human alone is a point, in no count.
    let mine = mine();
    let list = point_list(&Sight {
        private: &mine,
        ..sight(&bare)
    });
    assert_eq!((list.empty, list.count, list.groups.len()), (None, None, 1));
}

#[test]
fn an_unknown_route_or_two_agents_promise_no_moment() {
    let mut task = every_state();
    let why = |task: &BoardTask, route| {
        both(|| {
            let sight = Sight {
                route,
                ..sight(task)
            };
            groups(&sight)[2].why.clone()
        })
    };
    let known = ["Dev ne l'a pas encore lu", "Dev has not read it yet"];
    assert_eq!(why(&task, None), known);
    let mut other = route(When::Now);
    other.to.agent.agent = "tests".into();
    assert_eq!(why(&task, Some(&other)), known);
    let mut second = super::sample::point(20, "Autre");
    second.rounds = vec![PointRound {
        agent: Some("tests".into()),
        received_at: None,
        ..received(5)
    }];
    task.points.push(view(&second));
    assert_eq!(why(&task, None), ["Pas encore lus", "Not read yet"]);
}

#[test]
fn an_answer_without_words_or_agent_is_still_a_sentence() {
    let mut bare = super::sample::point(1, "  \n");
    bare.item.status = honeypot_core::ItemStatus::Done;
    let mut stopped = super::sample::point(2, "Deux");
    stopped.rounds = vec![PointRound {
        agent: None,
        execution: Some("x-0".into()),
        ..received(5)
    }];
    let task = task(vec![bare, stopped]);
    let rows = both(|| {
        let rows = task.points.iter().map(|p| point_row(&sight(&task), p));
        rows.map(|r| (r.title, r.line.unwrap())).collect::<Vec<_>>()
    });
    assert_eq!(rows[0][0].0, "Point sans texte");
    assert_eq!(rows[0][0].1, "Un agent : c'est fait.");
    assert_eq!(rows[1][0].1, "An agent: it is done.");
    assert_eq!(rows[0][1].1, "Un agent s'est arrêté avant la fin.");
}

#[test]
fn the_board_and_the_tab_count_the_same() {
    let task = every_state();
    let count = PointCount {
        todo: 4,
        doing: 2,
        to_check: 1,
        closed: 2,
        ..PointCount::default()
    };
    assert_eq!(handled(&task), (2, 9));
    assert_eq!(handled_in(&count), (2, 9));
    assert_eq!(pending(&task), 4);
}

#[test]
fn the_menu_names_what_it_holds() {
    let task = every_state();
    let words = both(|| {
        let of = |ix: usize, phone| {
            let row = point_row(&sight(&task), &task.points[ix]);
            menu_words(&row.gestures.menu, phone)
        };
        [of(5, false), of(5, true), of(1, false), of(4, false)]
    });
    assert_eq!(
        words[0],
        [
            "Envoyer, et les autres actions",
            "Écarter ou supprimer",
            "Envoyer, et les autres actions",
            "Écarter"
        ]
    );
    assert_eq!(words[1][1], "Drop or delete");
}

#[test]
fn the_closed_section_says_first_what_the_human_checks() {
    let mut some = every_state();
    let said = both(|| drawer_words(&some).unwrap());
    assert!(
        said.iter()
            .all(|(words, waits)| words.contains('1') && *waits)
    );
    some.points.retain(|p| p.state != PointState::ToCheck);
    assert!(!drawer_words(&some).unwrap().1);
    some.points.clear();
    assert_eq!(drawer_words(&some), None);
}
