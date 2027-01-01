//! Going from one screen to another, and what a screen loads on entry.

use gpui_kit::*;
use honeypot_core::TaskId;

use super::{NavTarget, Route, Shell};
use crate::screens::{
    agents, cockpit, concierge, decision_queue, global_settings, new_task, orchestrations,
    project_sheet, review, settings, thread,
};
use honeypot_ui::layers;
use honeypot_view::tabs::Tab;

impl Shell {
    /// Asked by the person, it closes what covers the page. Asked by an answer, it waits until
    /// nothing does (`answers.rs`).
    pub fn go(&mut self, route: Route, window: &mut Window, cx: &mut Context<Self>) {
        let to = route.clone();
        if self.waits_to_turn(window, cx, |shell, window, cx| shell.go(to, window, cx)) {
            return;
        }
        if !self.keeps(&route) {
            self.hand_to_main(cx, move |main, window, cx| main.go(route, window, cx));
            return;
        }
        // Leaving a project page with unsaved changes asks first.
        if route != self.route && settings::hold(self, settings::Pending::Route(route.clone()), cx)
        {
            self.project_menu = false;
            return;
        }
        // Something typed in the sheet of a project is not saved: it asks.
        if !project_sheet::leave(self, cx) {
            return;
        }
        // Before the filter of the tasks is put away for the Configuration.
        decision_queue::leaving(self, &route, window, cx);
        let apart = |route: &Route| NavTarget::of(route).has_own_project();
        match (apart(&self.route), apart(&route)) {
            (false, true) => self.task_filter = (self.project.clone(), self.group.take()),
            (true, false) => (self.project, self.group) = std::mem::take(&mut self.task_filter),
            _ => {}
        }
        if NavTarget::of(&route) == NavTarget::Config {
            self.last_config = route.clone();
        }
        // A shortcut that changes the screen closes the new task, whose words are kept.
        new_task::close(self);
        // From a dialog, the keyboard goes to the new screen, not back to what opened it.
        if layers::is_open(window, cx) {
            layers::forget(window, cx);
            self.take_focus(None, window, cx);
        }
        if self.route == Route::Thread && route != Route::Thread {
            thread::let_go(self, window, cx);
        }
        let is_review = |route: &Route| matches!(route, Route::Review(_));
        if is_review(&route) && !is_review(&self.route) {
            self.review.from = Some(self.route.clone());
        }
        self.thread.tip.hide();
        self.points.tip.hide();
        self.board.leave();
        self.shortcuts.cancel();
        self.route = route;
        self.settings.dialog = false;
        crate::screens::prepare::dialog::close(self);
        self.project_menu = false;
        self.open_menu = None;
        self.enter_route(window, cx);
        cx.notify();
    }

    /// Opens a header section; the Configuration comes back to the page the user left.
    pub fn go_section(&mut self, target: NavTarget, window: &mut Window, cx: &mut Context<Self>) {
        let route = match target {
            NavTarget::Board => Route::Board,
            NavTarget::Thread => Route::Thread,
            NavTarget::Projects => Route::Projects,
            NavTarget::Chats => Route::Chats,
            NavTarget::Config => self.last_config.clone(),
        };
        self.go(route, window, cx);
    }

    /// Loads what the new route needs.
    pub(super) fn enter_route(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.route.clone() {
            Route::Thread | Route::Cockpit => self.open_first_task(window, cx),
            Route::Review(task) => {
                self.review.load(&task, &mut self.store, window, cx);
                review::follow_guided(self, window, cx);
            }
            Route::Orchestrations => orchestrations::load(self, window, cx),
            Route::Agents => agents::load(self, window, cx),
            Route::Settings => {
                settings::enter(self, window, cx);
                if self.global.view.is_none() {
                    global_settings::load(self, window, cx);
                }
            }
            Route::GlobalSettings => global_settings::load(self, window, cx),
            Route::Accounts => {
                global_settings::load(self, window, cx);
                crate::screens::accounts::load_tickets(self, window, cx);
            }
            Route::Phones => global_settings::phones::load(self, window, cx),
            Route::Dictation => crate::screens::dictation::load(self, window, cx),
            Route::Concierge => concierge::load(self, window, cx),
            Route::Chats => {
                let projects = self.store.projects.clone();
                self.chats
                    .load(self.project.clone(), &projects, &mut self.store)
            }
            Route::Roles => crate::screens::roles::load(self, window, cx),
            Route::Shortcuts | Route::Machines => {}
            Route::Appearance => self.appearance.enter(cx),
            Route::Decisions => decision_queue::enter(self, window, cx),
            Route::Board | Route::Projects => {}
        }
    }

    /// The service is back: reads what the screen shows, and keeps what the person is writing.
    pub(super) fn come_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match &self.route.clone() {
            Route::Settings if settings::come_back(self, window, cx) => {}
            Route::Concierge if concierge::is_loaded(self) => concierge::reload_quietly(self),
            Route::Review(task) if self.review.is_of(task) => {}
            Route::Decisions | Route::Appearance | Route::Dictation => {}
            _ => self.enter_route(window, cx),
        }
    }

    /// The Thread section shows the first task of the list until the human chooses one.
    pub(super) fn open_first_task(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.cockpit.selected.is_none()
            && let Some(task) = self.only.clone().or_else(|| thread::default_task(self))
        {
            self.cockpit.select(&task, &mut self.store, window, cx);
        }
        if self.route == Route::Cockpit {
            self.cockpit.reload(&mut self.store);
        }
        thread::reload(self);
    }

    /// Opens a header section from the keyboard. The start-up screens have no sections.
    pub(crate) fn go_nav(
        &mut self,
        target: NavTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.shows_screens() {
            self.go_section(target, window, cx);
        }
    }

    pub fn open_task(&mut self, task: &TaskId, window: &mut Window, cx: &mut Context<Self>) {
        let to = task.clone();
        if self.waits_to_turn(window, cx, move |shell, window, cx| {
            shell.open_task(&to, window, cx)
        }) {
            return;
        }
        if self.is_elsewhere(task) {
            let task = task.clone();
            self.hand_over(cx, move |main, window, cx| {
                main.open_task(&task, window, cx)
            });
            return;
        }
        // Each task keeps its tabs; opened again, it shows its first page.
        let again = self.cockpit.selected.as_ref() == Some(task);
        self.cockpit.select(task, &mut self.store, window, cx);
        if again {
            thread::open_tab(self, Tab::Home, cx);
        }
        self.go(Route::Thread, window, cx);
    }

    /// Opens the technical details of a task: `tab` of its latest run.
    pub fn open_details(
        &mut self,
        task: &TaskId,
        tab: cockpit::Tab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let to = task.clone();
        if self.waits_to_turn(window, cx, move |shell, window, cx| {
            shell.open_details(&to, tab, window, cx)
        }) {
            return;
        }
        if self.is_elsewhere(task) {
            let task = task.clone();
            self.hand_over(cx, move |main, window, cx| {
                main.open_details(&task, tab, window, cx)
            });
            return;
        }
        self.cockpit.select(task, &mut self.store, window, cx);
        self.cockpit.tab = tab;
        self.cockpit.reveal_tabs = true;
        self.go(Route::Cockpit, window, cx);
    }
}
