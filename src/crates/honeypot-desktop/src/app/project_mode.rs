//! Project mode: a window that keeps to one project ([`Shell::within`]), with its Board and its
//! tasks. The rest of the app opens in the main window.

use gpui_kit::*;
use honeypot_core::ProjectId;

use super::{Route, Shell};
use crate::service_process::Supervisor;
use crate::store::Store;
use crate::task_windows;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;

/// The window of a project can show this page.
pub(super) fn shows(route: &Route) -> bool {
    matches!(
        route,
        Route::Board | Route::Decisions | Route::Thread | Route::Cockpit | Route::Review(_)
    )
}

impl Shell {
    /// The shell of a window that keeps to this project.
    pub fn for_project(
        project: ProjectId,
        store: Store,
        service: Supervisor,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut shell = Self::with(store, None, Route::Board, service, window, cx);
        shell.project = Some(project.clone());
        shell.within = Some(project);
        shell.follow_project(window);
        shell
    }

    /// Neither the window of a task nor the one of a project.
    pub fn is_main(&self) -> bool {
        self.only.is_none() && self.within.is_none()
    }

    /// Does it in the main window. `false`: this is the main window, and nothing is done.
    pub fn hand_to_main(
        &self,
        cx: &mut App,
        act: impl FnOnce(&mut Shell, &mut Window, &mut Context<Shell>) + 'static,
    ) -> bool {
        if !self.is_main() {
            self.send_to_main(cx, act);
        }
        !self.is_main()
    }

    /// What an answer asks for stays an answer in the other window: it closes nothing there.
    pub(super) fn send_to_main(
        &self,
        cx: &mut App,
        act: impl FnOnce(&mut Shell, &mut Window, &mut Context<Shell>) + 'static,
    ) {
        if self.is_answer() {
            task_windows::in_main(cx, |main, window, cx| {
                main.answer(|main| act(main, window, cx))
            });
        } else {
            task_windows::in_main(cx, act);
        }
    }

    /// After the lists are read: the window has the name of its project, and closes when it is
    /// taken out of HoneyPot.
    pub(super) fn follow_project(&mut self, window: &mut Window) {
        let Some(project) = &self.within else {
            return;
        };
        let there = self.store.projects.iter().any(|known| known.id == *project);
        if there {
            let name = self.store.project_name(project);
            if name != self.titled {
                self.titled = name;
                window.set_window_title(&self.titled);
            }
        } else if self.store.projects_known {
            window.remove_window();
        }
    }
}

/// The way to the main window, in the header.
pub(super) fn main_window(cx: &mut Context<Shell>) -> Stateful<Div> {
    square_button(
        "main-window",
        AppIcon::MainWindow,
        vec![tr("ui.task_window.main")],
        SquareKind::Ghost,
    )
    .on_click(cx.listener(|_, _, _, cx| task_windows::in_main(cx, |_, _, _| {})))
}
