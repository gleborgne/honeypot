use honeypot_client::link::{LinkState, LinkView};
use honeypot_client::machine::Trouble;
use jiff::Timestamp;

use super::*;
use crate::board::tests::sample::{One, both, noon};
use crate::points::For;

fn task(id: &str) -> BoardTask {
    let mut task = One::running().task;
    task.id = id.into();
    task
}

fn closed(id: &str) -> BoardTask {
    let mut task = task(id);
    task.closed_at = Some(noon());
    task
}

fn shelf(machine: Option<&str>, name: &str, projects: &[(&str, &str)]) -> Shelf {
    Shelf {
        machine: machine.map(Into::into),
        name: name.into(),
        trouble: None,
        projects: projects
            .iter()
            .map(|(id, name)| ((*id).into(), (*name).into()))
            .collect(),
    }
}

fn shelves() -> Vec<Shelf> {
    let here = shelf(
        None,
        "",
        &[("front", "Inwink Front"), ("api", "API Événements")],
    );
    let office = shelf(Some("m1"), "PC du bureau", &[("site", "Site vitrine")]);
    vec![here, office]
}

fn spot(machine: Option<&str>, project: &str) -> Spot {
    Spot {
        machine: machine.map(Into::into),
        project: Some(project.into()),
    }
}

#[test]
fn words_kept_stay_for_whom_they_were_written() {
    // A shared note was written elsewhere since.
    assert_eq!(opening_reader(Some(For::Me), false), For::Me);
    assert_eq!(opening_reader(Some(For::Task), true), For::Task);
    assert_eq!(opening_reader(None, true), For::Me);
    assert_eq!(opening_reader(None, false), For::Task);
}

#[test]
fn the_window_opens_on_a_point_unless_words_were_kept_or_no_task_is_open() {
    let open = [task("a")];
    assert_eq!(opening_mode(None, &open), Mode::Point);
    assert_eq!(opening_mode(Some(Mode::Task), &open), Mode::Task);
    assert_eq!(opening_mode(None, &[closed("a")]), Mode::Task);
    assert_eq!(opening_mode(None, &[]), Mode::Task);
    // Words kept for a point stay a point, even when its task is gone.
    assert_eq!(opening_mode(Some(Mode::Point), &[]), Mode::Point);
    assert_eq!(Mode::Point.other(), Mode::Task);
    assert_eq!(Mode::Task.other(), Mode::Point);
}

#[test]
fn the_project_proposed_is_that_of_the_task_shown_until_one_is_picked() {
    let shelves = shelves();
    let shown = Some(spot(Some("m1"), "site"));
    let picked = spot(None, "api");
    assert_eq!(
        proposed(None, shown.clone(), &shelves),
        spot(Some("m1"), "site")
    );
    assert_eq!(proposed(Some(&picked), shown.clone(), &shelves), picked);
    // "No project" picked by hand stays.
    let none = Spot::default();
    assert_eq!(proposed(Some(&none), shown.clone(), &shelves), none);
    // A project that left is not replaced by another one without a word.
    let gone = spot(None, "gone");
    assert_eq!(proposed(Some(&gone), shown, &shelves), gone);
}

#[test]
fn a_note_whose_project_left_asks_for_another() {
    let mut shelves = shelves();
    let gone = spot(None, "gone");
    let [fr, en] = both(|| destination(&gone, &shelves));
    assert_eq!(fr.name, "Projet introuvable");
    assert_eq!(en.name, "Project not found");
    let why = "Le projet de cette note est introuvable. Choisis-en un autre.";
    assert_eq!(fr.trouble.as_deref(), Some(why));
    assert!(fr.gone && fr.pickable && !fr.project);
    // Its machine was removed, or no project is left at all.
    assert!(destination(&spot(Some("m2"), "site"), &shelves).gone);
    let none = destination(&gone, &[shelf(None, "", &[])]);
    assert!(none.gone && none.pickable && none.trouble.is_some());
    // A silent machine may not say its projects: that is what is wrong.
    shelves[1].trouble = Some("Ne répond pas".into());
    let silent = destination(&spot(Some("m1"), "other"), &shelves);
    assert_eq!(
        silent.trouble.as_deref(),
        Some("PC du bureau · Ne répond pas")
    );
    // "No project" is a choice, not a project that left.
    assert!(!destination(&Spot::default(), &shelves).gone);
}

#[test]
fn the_project_on_screen_is_kept_with_the_words_once_it_is_known() {
    let shelves = shelves();
    let (picked, shown) = (spot(None, "api"), spot(None, "front"));
    let keep = |picked, shelves: &[Shelf], known| spot_to_keep(picked, &shown, shelves, known);
    assert_eq!(keep(Some(&picked), &shelves, true), Some(picked.clone()));
    assert_eq!(keep(Some(&picked), &[], false), Some(picked.clone()));
    assert_eq!(keep(None, &shelves, true), Some(shown.clone()));
    // Not read yet: "no project" would be kept for good.
    assert_eq!(keep(None, &shelves, false), None);
    assert_eq!(keep(None, &[shelf(None, "", &[])], true), None);
}

#[test]
fn a_note_whose_task_left_asks_for_another() {
    let board = [task("a"), closed("b")];
    let lost = |id: &str| both(|| lost_task(&board, Some(&id.into())));
    assert_eq!(lost("a"), [None, None]);
    let [fr, en] = lost("b").map(Option::unwrap);
    assert_eq!(fr.ask, "Choisis une tâche");
    assert_eq!(
        fr.why,
        "La tâche de cette note est fermée. Choisis-en une autre."
    );
    assert_eq!(
        en.why,
        "The task of this note is closed. Choose another one."
    );
    let [fr, _] = lost("c").map(Option::unwrap);
    assert_eq!(
        fr.why,
        "La tâche de cette note est introuvable. Choisis-en une autre."
    );
    // The tasks are not read yet, or none was chosen.
    assert_eq!(lost_task(&[], Some(&"c".into())), None);
    assert_eq!(lost_task(&board, None), None);
}

#[test]
fn without_a_task_shown_only_a_lone_project_is_proposed() {
    assert_eq!(proposed(None, None, &shelves()), Spot::default());
    assert_eq!(proposed(None, None, &[]), Spot::default());
    let one = [shelf(None, "", &[("front", "Inwink Front")])];
    assert_eq!(proposed(None, None, &one), spot(None, "front"));
    // A task in no project proposes none.
    let alone = Some(spot(None, "-"));
    assert_eq!(proposed(None, alone, &one), Spot::default());
    assert!(Spot::default().links().is_empty());
    assert_eq!(spot(None, "front").links().projects.len(), 1);
}

#[test]
fn the_field_names_the_machine_that_is_not_this_one() {
    let shelves = shelves();
    let [fr, en] = both(|| destination(&Spot::default(), &shelves).name);
    assert_eq!([fr, en], ["Sans projet", "No project"]);
    let to = destination(&spot(Some("m1"), "site"), &shelves);
    assert_eq!(to.name, "Site vitrine");
    assert_eq!(to.machine.as_deref(), Some("PC du bureau"));
    assert!(to.project && to.pickable && to.trouble.is_none());
    let here = destination(&spot(None, "front"), &shelves);
    assert_eq!(here.machine, None);
    // No project anywhere: nothing to open.
    let empty = destination(&Spot::default(), &[shelf(None, "", &[])]);
    assert!(!empty.pickable && !empty.project);
}

#[test]
fn a_silent_machine_is_a_line_of_the_list_and_takes_nothing() {
    let view = LinkView {
        state: LinkState::Broken(Trouble::Silent),
        heard: Some(noon()),
        machine: None,
        next_try: None,
    };
    let [fr, en] = both(|| shelf_trouble(&view, Timestamp::now()).unwrap());
    assert_eq!(
        [fr.as_str(), en.as_str()],
        ["Ne répond pas", "Does not answer"]
    );
    let mut shelves = shelves();
    shelves[1].trouble = Some(fr);
    let rows = both(|| project_rows(&shelves, ""))[0].clone();
    assert_eq!(rows.len(), 4);
    assert_eq!(
        rows[2],
        ProjectRow::Away("PC du bureau · Ne répond pas".into())
    );
    assert_eq!(rows[2].spot(), None);
    // The task shown is there: its project is still proposed, with why nothing can be made.
    let to = destination(&spot(Some("m1"), "site"), &shelves);
    assert_eq!(to.name, "Site vitrine");
    assert_eq!(to.trouble.as_deref(), Some("PC du bureau · Ne répond pas"));
}

#[test]
fn the_list_ends_with_no_project_and_is_searched_by_project_and_machine() {
    let shelves = shelves();
    let [fr, _] = both(|| project_rows(&shelves, ""));
    let names: Vec<&str> = fr
        .iter()
        .map(|row| match row {
            ProjectRow::Project { name, .. } => name.as_str(),
            ProjectRow::Away(line) | ProjectRow::NoProject(line) => line.as_str(),
        })
        .collect();
    assert_eq!(
        names,
        [
            "Inwink Front",
            "API Événements",
            "Site vitrine",
            "Sans projet"
        ]
    );
    assert_eq!(fr[3].spot(), Some(Spot::default()));
    assert_eq!(project_rows(&shelves, "bureau").len(), 1);
    assert_eq!(project_rows(&shelves, "api évé").len(), 1);
    assert!(project_rows(&shelves, "zzz").is_empty());
}

#[test]
fn what_is_said_after_names_the_project_and_the_task() {
    let shelves = shelves();
    let long = "a long title ".repeat(12);
    let to = destination(&spot(Some("m1"), "site"), &shelves);
    let [fr, en] = both(|| created(&to, &long, false));
    assert_eq!(fr.line, "Tâche créée dans Site vitrine · PC du bureau");
    assert_eq!(en.line, "Task created in Site vitrine · PC du bureau");
    // The screen cuts it.
    assert_eq!(fr.title.as_deref(), Some(long.as_str()));
    let [fr, _] = both(|| created(&destination(&Spot::default(), &shelves), "Menu", false));
    assert_eq!(fr.line, "Tâche créée sans projet");
    let [fr, en] = both(|| created(&to, "Menu", true));
    assert_eq!(
        fr.line,
        "Tâche « Menu » créée, mais il lui manque des fichiers"
    );
    assert_eq!(
        en.line,
        "Task \"Menu\" created, but files are missing from it"
    );
    assert!(fr.missing && fr.title.is_none());
}

#[test]
fn every_word_of_the_two_sides_exists_in_both_languages() {
    for words in both(words) {
        let all = [
            &words.window,
            &words.group,
            &words.point,
            &words.task,
            &words.into,
            &words.change_project,
            &words.search,
            &words.placeholder,
            &words.create,
            &words.foot,
            &words.no_task,
            &words.no_match,
            &words.unsaved,
        ];
        for word in all {
            assert!(!word.starts_with("ui."), "{word}");
        }
    }
}
