//! The main window and the windows of its tasks, with the mock service.

// `gpui_kit::*` has a `test` of its own.
use core::prelude::v1::test;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use honeypot_client::ServiceClient;
use honeypot_client::mock::MockClient;
use honeypot_client::mock::board::BIG_TASK;
use honeypot_view::appearance::Appearance;

use super::*;
use crate::app::Route;
use crate::screens::thread::{Leave, pretend_command};
use crate::service_process::ServiceState;
use crate::store::tests::{Asked, MAIN_ONLY, counters, has};

mod late_answers;
mod motion;

const OTHER: &str = "t-theme";

/// The preferences are those of the process.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

struct Played<'a> {
    cx: &'a mut TestAppContext,
    _alone: MutexGuard<'static, ()>,
}

impl<'a> Played<'a> {
    /// The app, its main window on the page of the big task.
    fn new(cx: &'a mut TestAppContext) -> Self {
        let alone = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);
        crate::prefs::keep_in_memory();
        cx.update(|cx| {
            gpui_kit::init(cx);
            let themes = appearance::mock_library(None);
            appearance::start(Appearance::Light, themes, cx);
            cx.set_global(crate::updates::demo::updater(None));
            let client: Arc<dyn ServiceClient> = Arc::new(MockClient::new());
            cx.set_global(crate::Config {
                client,
                route: Route::Board,
                task: Some((BIG_TASK.into(), None)),
                service: Supervisor::fixed(ServiceState::Running { managed: false }, None),
                ready: false,
                screen: None,
                window: size(px(1360.), px(860.)),
            });
            crate::show_window(cx);
        });
        let mut played = Self { cx, _alone: alone };
        played.settle();
        played
    }

    /// Two seconds: every window reads its lists again.
    fn settle(&mut self) {
        for _ in 0..9 {
            self.cx.executor().advance_clock(Duration::from_millis(250));
            self.cx.run_until_parked();
        }
    }

    fn main(&mut self) -> Shown {
        self.cx
            .update(|cx| crate::main_shell(cx))
            .expect("the main window")
    }

    fn of(&mut self, task: &str) -> Option<Shown> {
        let task = Of::Task(task.into());
        let known = self.cx.update(|cx| {
            let known = cx.default_global::<TaskWindows>().0.get(&task).cloned();
            known.and_then(|(handle, shell)| Some((handle, shell.upgrade()?)))
        });
        known.filter(|(handle, _)| self.cx.windows().contains(handle))
    }

    fn on<R>(
        &mut self,
        (handle, shell): &Shown,
        act: impl FnOnce(&mut Shell, &mut Window, &mut Context<Shell>) -> R,
    ) -> R {
        let done = self.cx.update_window(*handle, |_, window, cx| {
            shell.update(cx, |shell, cx| act(shell, window, cx))
        });
        self.cx.run_until_parked();
        done.expect("the window")
    }

    /// The action of the head of the task, in the main window.
    fn open(&mut self, task: &str) -> Shown {
        let (main, id) = (self.main(), TaskId::from(task));
        self.on(&main, |shell, window, cx| show(shell, &id, window, cx));
        self.settle();
        self.of(task).expect("the window of the task")
    }

    fn open_project(&mut self, project: &str) -> Shown {
        let (main, id) = (self.main(), ProjectId::from(project));
        self.on(&main, |shell, window, cx| {
            show_project(shell, &id, window, cx)
        });
        self.settle();
        let known = self.cx.update(|cx| {
            let known = &cx.default_global::<TaskWindows>().0;
            known.get(&Of::Project(id)).cloned()
        });
        let (handle, shell) = known.expect("the window of the project");
        (handle, shell.upgrade().expect("its shell"))
    }

    fn may_close(&mut self, (handle, _): &Shown) -> bool {
        let handle = *handle;
        let may = self
            .cx
            .update_window(handle, |_, window, cx| crate::may_close_window(window, cx));
        may.expect("the window")
    }
}

#[gpui_kit::test]
fn a_task_opens_in_one_window_of_its_own(cx: &mut TestAppContext) {
    let mut app = Played::new(cx);
    let first = app.open(BIG_TASK);
    assert_eq!(app.cx.windows().len(), 2);
    let again = app.open(BIG_TASK);
    assert_eq!(app.cx.windows().len(), 2, "brought back, not opened twice");
    assert_eq!(first.0, again.0);
    app.open(OTHER);
    assert_eq!(app.cx.windows().len(), 3);

    let main = app.main();
    let client = app.on(&main, |shell, _, _| Arc::clone(&shell.store.client));
    app.on(&first, |shell, _, _| {
        assert!(Arc::ptr_eq(&shell.store.client, &client), "one cache");
        assert_eq!(shell.only, Some(BIG_TASK.into()));
        assert_eq!(shell.route, Route::Thread);
    });
    // Closed, it opens again.
    app.on(&first, |_, window, _| window.remove_window());
    assert!(app.of(BIG_TASK).is_none());
    app.open(BIG_TASK);
}

#[gpui_kit::test]
fn both_windows_follow_the_task(cx: &mut TestAppContext) {
    let mut app = Played::new(cx);
    let (main, beside) = (app.main(), app.open(BIG_TASK));
    let id = TaskId::from(BIG_TASK);
    let client = app.on(&main, |shell, _, _| Arc::clone(&shell.store.client));
    let pinned = |shell: &Shell| shell.store.board_task(&id).unwrap().pinned_at.is_some();
    let before = app.on(&beside, |shell, _, _| pinned(shell));
    client.pin_task(&id, !before).unwrap();
    app.settle();
    for window in [&main, &beside] {
        assert_eq!(app.on(window, |shell, _, _| pinned(shell)), !before);
    }
}

#[gpui_kit::test]
fn alone_the_window_of_a_task_asks_nothing_for_the_main_one(cx: &mut TestAppContext) {
    let mut app = Played::new(cx);
    let main = app.main();
    let (asked, client) = Asked::listen();
    // Everything the whole shell asks, its page included.
    app.on(&main, |shell, _, cx| {
        let task = TaskId::from(BIG_TASK);
        let store = shell.store.beside(&task).asking(client);
        let service = shell.service.clone();
        let bounds = Bounds::new(point(px(0.), px(0.)), size(px(1300.), px(800.)));
        cx.defer(move |cx| super::open(Of::Task(task), store, service, bounds, cx));
    });
    app.on(&main, |_, window, _| window.remove_window());
    assert_eq!(app.cx.windows().len(), 1);
    app.settle();
    let paths = asked.take();
    assert!(has(&paths, "/inbox"), "{paths:?}");
    assert_eq!(counters(&paths), 0, "{paths:?}");
    for path in MAIN_ONLY {
        assert!(!has(&paths, path), "{path}: {paths:?}");
    }
}

#[gpui_kit::test]
fn a_picture_opens_in_the_window_where_it_was_clicked(cx: &mut TestAppContext) {
    let mut app = Played::new(cx);
    let (main, beside) = (app.main(), app.open(BIG_TASK));
    let picture = Arc::new(Image::from_bytes(ImageFormat::Png, vec![1]));
    for (clicked, other) in [(&main, &beside), (&beside, &main)] {
        let picture = Arc::clone(&picture);
        let click = app.cx.update_window(clicked.0, |_, window, cx| {
            honeypot_ui::markdown::enlarge(picture, window, cx);
        });
        click.unwrap();
        assert!(
            app.on(clicked, |shell, _, _| shell.lightbox.take())
                .is_some()
        );
        assert!(app.on(other, |shell, _, _| shell.lightbox.take()).is_none());
    }
}

#[gpui_kit::test]
fn a_command_that_runs_holds_its_window_and_the_app(cx: &mut TestAppContext) {
    let mut app = Played::new(cx);
    let (main, beside) = (app.main(), app.open(BIG_TASK));
    assert!(app.may_close(&beside));
    app.on(&beside, |shell, _, cx| pretend_command(shell, true, cx));

    assert!(app.may_close(&main), "nothing runs in this one");
    assert!(!app.may_close(&beside));
    let asked = app.on(&beside, |shell, _, _| shell.thread.quitting.take());
    assert_eq!(asked, Some(Leave::Window));

    let service = app.on(&main, |shell, _, _| shell.service.clone());
    app.cx.update(|cx| crate::quit(&service, cx));
    let asked = app.on(&beside, |shell, _, _| shell.thread.quitting.take());
    assert_eq!(asked, Some(Leave::App), "the app asks in that window");
    assert!(app.on(&main, |shell, _, _| shell.thread.quitting).is_none());

    app.on(&beside, |shell, _, cx| pretend_command(shell, false, cx));
    assert!(app.may_close(&beside));
}

#[gpui_kit::test]
fn what_is_not_about_the_task_opens_in_the_main_window(cx: &mut TestAppContext) {
    let mut app = Played::new(cx);
    let (main, beside) = (app.main(), app.open(BIG_TASK));
    app.on(&beside, |shell, window, cx| {
        shell.open_task(&OTHER.into(), window, cx)
    });
    let shown = |shell: &mut Shell, _: &mut Window, _: &mut Context<Shell>| {
        (shell.route.clone(), shell.cockpit.selected.clone())
    };
    assert_eq!(app.on(&main, shown), (Route::Thread, Some(OTHER.into())));
    assert_eq!(
        app.on(&beside, shown),
        (Route::Thread, Some(BIG_TASK.into()))
    );

    // The main window was closed: it opens again.
    app.on(&main, |_, window, _| window.remove_window());
    app.on(&beside, |shell, window, cx| {
        shell.go(Route::Projects, window, cx)
    });
    let main = app.main();
    assert_eq!(
        app.on(&main, |shell, _, _| shell.route.clone()),
        Route::Projects
    );
    assert_eq!(
        app.on(&beside, |shell, _, _| shell.route.clone()),
        Route::Thread
    );
}

#[gpui_kit::test]
fn the_window_of_a_deleted_task_closes(cx: &mut TestAppContext) {
    let mut app = Played::new(cx);
    let main = app.main();
    app.open(OTHER);
    let id = TaskId::from(OTHER);
    let client = app.on(&main, |shell, _, _| Arc::clone(&shell.store.client));
    let preview = client.deletion_preview(&id).unwrap();
    client.delete_task(&id, &preview.token).unwrap();
    app.settle();
    assert!(app.of(OTHER).is_none());
    assert_eq!(app.cx.windows().len(), 1);
}

#[gpui_kit::test]
fn a_closed_task_keeps_its_window(cx: &mut TestAppContext) {
    let mut app = Played::new(cx);
    let main = app.main();
    let beside = app.open(crate::demo::FINISHED);
    let id = TaskId::from(crate::demo::FINISHED);
    let client = app.on(&main, |shell, _, _| Arc::clone(&shell.store.client));
    let project = client.board().unwrap().into_iter().find(|t| t.id == id);
    let project = crate::screens::close_task::project_of(&project.unwrap());
    client.close_task(&project, &id).unwrap();
    app.settle();
    let closed = app.on(&beside, |shell, _, _| {
        shell.store.board_task(&id).unwrap().closed_at.is_some()
    });
    assert!(closed);
}

#[gpui_kit::test]
fn a_project_opens_in_a_window_that_keeps_to_it(cx: &mut TestAppContext) {
    let mut app = Played::new(cx);
    let main = app.main();
    let beside = app.open_project("honeypot");
    assert_eq!(app.cx.windows().len(), 2);
    let again = app.open_project("honeypot");
    assert_eq!(beside.0, again.0, "brought back, not opened twice");
    app.on(&beside, |shell, window, cx| {
        assert_eq!(shell.route, Route::Board);
        // Neither another project nor "all the projects" there.
        shell.set_project(None, window, cx);
        shell.set_project(Some("inwink-front".into()), window, cx);
        assert_eq!(shell.project, Some("honeypot".into()));
        // Its tasks open there.
        let board = crate::screens::task_filter::scoped(shell);
        let of_project =
            |row: &honeypot_view::board::Row| row.task.projects.contains(&"honeypot".into());
        let mut rows = honeypot_view::board::Group::ALL
            .into_iter()
            .flat_map(|group| board.rows(group));
        assert!(rows.clone().all(of_project));
        let task = rows.next().expect("a task").task.id.clone();
        shell.open_task(&task, window, cx);
        assert_eq!(shell.route, Route::Thread);
        // The rest of the app is in the main window.
        shell.go(Route::Projects, window, cx);
        assert_eq!(shell.route, Route::Thread);
    });
    let there = app.on(&main, |shell, _, _| {
        (shell.route.clone(), shell.project.clone())
    });
    assert_eq!(there, (Route::Projects, None));
    app.on(&beside, |_, window, _| window.remove_window());
    assert_eq!(app.cx.windows().len(), 1);
}

#[gpui_kit::test]
fn a_new_point_is_not_offered_to_the_finished_task_on_screen(cx: &mut TestAppContext) {
    let mut app = Played::new(cx);
    let main = app.main();
    app.on(&main, |shell, window, cx| {
        shell.open_task(&crate::demo::FINISHED.into(), window, cx);
        crate::screens::points::note_here(shell, window, cx);
        assert!(shell.points.is_noting());
        assert_ne!(shell.points.noted(), Some(&crate::demo::FINISHED.into()));
    });
}
