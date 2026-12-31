//! Task mode: a window that shows one task ([`Shell::only`]), without the list of the tasks nor the
//! sections of the app. What is not about its task opens in the main window.

use gpui_kit::*;
use honeypot_core::TaskId;

use super::{Route, Shell, project_mode};
use crate::screens::account_choice;
use crate::service_process::Supervisor;
use crate::store::Store;
use crate::task_windows;
use crate::window_bar::{SLIM, bar, still};
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};

impl Shell {
    /// The shell of a window that shows this task only.
    pub fn for_task(
        task: TaskId,
        store: Store,
        service: Supervisor,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut shell = Self::with(store, Some(task), Route::Thread, service, window, cx);
        shell.follow_task(window);
        shell
    }

    /// The window can show this page. The main one shows them all.
    pub(super) fn keeps(&self, route: &Route) -> bool {
        match (&self.only, route) {
            (None, route) => self.within.is_none() || project_mode::shows(route),
            (_, Route::Thread | Route::Cockpit) => true,
            (Some(only), Route::Review(task)) => only == task,
            _ => false,
        }
    }

    /// The window shows one task, and it is not this one.
    pub fn is_elsewhere(&self, task: &TaskId) -> bool {
        self.only.as_ref().is_some_and(|only| only != task)
    }

    /// In task mode, does it in the main window. `false`: this is the main window, and nothing is
    /// done.
    pub fn hand_over(
        &self,
        cx: &mut App,
        act: impl FnOnce(&mut Shell, &mut Window, &mut Context<Shell>) + 'static,
    ) -> bool {
        if self.only.is_some() {
            task_windows::in_main(cx, act);
        }
        self.only.is_some()
    }

    /// Where to go once a task is done with: the Board, or its page in its own window.
    pub fn after_task(&self) -> Route {
        match self.only {
            Some(_) => Route::Thread,
            None => Route::Board,
        }
    }

    /// Before the lists are read: what the page of the task shows now.
    pub(super) fn say_needs(&mut self) {
        if self.only.is_some() {
            self.store.needs_accounts = account_choice::needs_levels(self);
        }
    }

    /// After they are read: the window has the title of its task, and closes when it is deleted.
    pub(super) fn follow_task(&mut self, window: &mut Window) {
        let Some(task) = &self.only else {
            return;
        };
        if let Some(known) = self.store.board_task(task) {
            if known.title != self.titled {
                self.titled.clone_from(&known.title);
                window.set_window_title(&self.titled);
            }
        } else if self.delete_task.is_none() {
            // Every task is on the board, the closed ones too, and what was read stays while a
            // machine is silent: this one was deleted. Deleted from this window, its dialog may
            // still say what is left on the disk.
            window.remove_window();
        }
    }

    /// The bar of the window, in place of the header: the name of the task, and the way to the
    /// main window.
    pub(super) fn task_bar(&mut self, cx: &mut Context<Self>) -> Div {
        let main = square_button(
            "main-window",
            AppIcon::MainWindow,
            vec![tr("ui.task_window.main")],
            SquareKind::Ghost,
        )
        .size(px(32.))
        .on_click(cx.listener(|_, _, _, cx| task_windows::in_main(cx, |_, _, _| {})));
        let buttons = div()
            .flex()
            .flex_none()
            .items_center()
            .gap_2()
            .children(self.service_chip(cx))
            .child(main);
        let content = div()
            .flex()
            .items_center()
            .gap_2p5()
            .pl_4()
            .pr_2()
            .child(img(honeypot_ui::logo::header_logo()).size(px(22.)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(theme::text_secondary())
                    .text_color(c(theme::TEXT_SUBTLE))
                    .child(self.titled.clone()),
            )
            .child(still(buttons));
        div()
            .flex_none()
            .bg(c(theme::SURFACE))
            .border_b_1()
            .border_color(c(theme::BORDER))
            .child(bar(SLIM, content))
    }
}
