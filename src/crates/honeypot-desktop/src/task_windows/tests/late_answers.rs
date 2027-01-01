//! What comes back from the service never takes away what the person has open: a page an answer
//! opens waits for the dialog to close.

use core::prelude::v1::test;

use super::*;
use crate::screens::{new_task, points, prepare, project_sheet, settings};

type Opens = fn(&mut Shell, &mut Window, &mut Context<Shell>);
type IsOpen = fn(&Shell) -> bool;

/// What covers the page and holds words, or a choice.
const COVERS: [(&str, Opens, IsOpen); 6] = [
    ("new task", new_task::open, |shell| shell.new_task.is_open()),
    (
        "note",
        |shell, window, cx| points::note_at(shell, Some(BIG_TASK.into()), None, window, cx),
        |shell| shell.points.is_noting(),
    ),
    (
        "edit a task",
        |shell, _, cx| prepare::dialog::open(shell, BIG_TASK.into(), cx),
        |shell| shell.prepare.dialog_open(),
    ),
    (
        "edit a project",
        |shell, window, cx| settings::open_dialog(shell, "honeypot".into(), window, cx),
        |shell| shell.settings.dialog,
    ),
    (
        "sheet of a project",
        |shell, window, cx| project_sheet::open(shell, "honeypot".into(), window, cx),
        |shell| shell.sheets.is_open(),
    ),
    (
        "menu",
        |shell, window, cx| shell.open_project_menu(window, cx),
        |shell| shell.project_menu,
    ),
];

/// The answer of the service to something asked before: it opens the page of a task.
fn answer_opens(app: &mut Played<'_>, main: &Shown, task: &'static str) {
    app.on(main, |shell, window, cx| {
        shell.call(
            window,
            cx,
            |_| Ok(()),
            move |shell, (), window, cx| shell.open_task(&task.into(), window, cx),
        );
    });
    app.settle();
}

/// The main window on the Board, with `open` over it.
fn covered(app: &mut Played<'_>, open: Opens) -> Shown {
    let main = app.main();
    app.on(&main, |shell, window, cx| {
        shell.go(Route::Board, window, cx)
    });
    app.settle();
    app.on(&main, open);
    app.settle();
    main
}

fn type_words(app: &mut Played<'_>, main: &Shown, words: &str) {
    VisualTestContext::from_window(main.0, app.cx).simulate_input(words);
    app.settle();
}

#[gpui_kit::test]
fn an_answer_closes_nothing_and_its_page_comes_after(cx: &mut TestAppContext) {
    let mut app = Played::new(cx);
    for (name, open, is_open) in COVERS {
        let main = covered(&mut app, open);
        answer_opens(&mut app, &main, OTHER);
        app.on(&main, |shell, _, cx| {
            assert!(is_open(shell), "{name}: closed by an answer");
            assert_eq!(shell.route, Route::Board, "{name}: the page moved under it");
            assert!(shell.close_top_dialog(cx), "{name}");
            cx.notify();
        });
        app.settle();
        app.on(&main, |shell, _, _| {
            assert!(!is_open(shell), "{name}: still open");
            assert_eq!(shell.route, Route::Thread, "{name}: the page never came");
            assert_eq!(shell.cockpit.selected, Some(OTHER.into()), "{name}");
        });
    }
}

#[gpui_kit::test]
fn words_go_on_through_an_answer(cx: &mut TestAppContext) {
    let mut app = Played::new(cx);
    let main = covered(&mut app, COVERS[0].1);
    type_words(&mut app, &main, "abc");
    answer_opens(&mut app, &main, OTHER);
    type_words(&mut app, &main, "def");
    app.on(&main, |shell, _, cx| {
        assert_eq!(shell.new_task.written(cx), "abcdef");
        new_task::close(shell);
    });
    let main = covered(&mut app, COVERS[1].1);
    type_words(&mut app, &main, "abc");
    answer_opens(&mut app, &main, OTHER);
    type_words(&mut app, &main, "def");
    app.on(&main, |shell, _, cx| {
        assert_eq!(shell.points.note_text(cx).as_deref(), Some("abcdef"));
    });
}

#[gpui_kit::test]
fn the_person_goes_where_they_want(cx: &mut TestAppContext) {
    let mut app = Played::new(cx);
    let main = covered(&mut app, new_task::open);
    answer_opens(&mut app, &main, OTHER);
    // Another screen, asked for: the dialog is put away, and the page that waited is forgotten.
    app.on(&main, |shell, window, cx| {
        shell.go(Route::Projects, window, cx);
        assert!(!shell.new_task.is_open());
    });
    app.settle();
    app.on(&main, |shell, _, _| {
        assert_eq!(shell.route, Route::Projects)
    });
    // Nothing covers the page: the answer opens its own at once.
    answer_opens(&mut app, &main, OTHER);
    app.on(&main, |shell, _, _| assert_eq!(shell.route, Route::Thread));
}

#[gpui_kit::test]
fn an_answer_in_another_window_closes_nothing_in_the_main_one(cx: &mut TestAppContext) {
    let mut app = Played::new(cx);
    let beside = app.open(BIG_TASK);
    let main = covered(&mut app, new_task::open);
    answer_opens(&mut app, &beside, OTHER);
    app.on(&main, |shell, _, _| {
        assert!(shell.new_task.is_open());
        assert_eq!(shell.route, Route::Board);
    });
}
