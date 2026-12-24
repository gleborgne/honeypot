//! The shell and the service: the event pump, live reloads, calls off the UI thread.

use gpui_kit::*;

use super::{Route, Shell};
use crate::screens::decisions::sending;
use crate::screens::{
    agents, concierge, decision_queue, global_settings, orchestrations, settings,
};
use crate::service_process::ServiceState;
use honeypot_client::*;

impl Shell {
    pub(super) fn pump(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut dirty = false;
        let mut changed = false;
        while let Ok(event) = self.events.try_recv() {
            match event {
                ServiceEvent::Log { execution, entry } => {
                    dirty |= self.cockpit.push_log(&execution, entry)
                }
                ServiceEvent::Changed => changed = true,
                ServiceEvent::Connected => {
                    self.store.connection = None;
                    dirty = true;
                }
                ServiceEvent::Disconnected(reason) => {
                    self.store.connection = Some(reason);
                    dirty = true;
                }
            }
        }
        // The service came up, went down or changed root folder.
        let service = self.service.state();
        if service != self.service_seen {
            let up = matches!(service, ServiceState::Running { .. });
            self.service_seen = service;
            if up {
                self.global.view = None;
                global_settings::load(self, window, cx);
                self.enter_route(window, cx);
            }
            changed = true;
        }
        // Images that arrived since the last pump: draw them.
        dirty |= self.store.thumbs.take_arrived();
        self.tick += 1;
        // The time left of a pairing code, drawn again every second.
        dirty |= self.route == Route::Phones
            && self.phones.pairing_open()
            && self.tick.is_multiple_of(4);
        // Also every 2 s: the snapshot refetches what is older than its TTL.
        if changed || self.tick.is_multiple_of(8) {
            self.reload_live(window, cx);
        } else if dirty {
            cx.notify();
        }
    }

    /// Reads again everything on screen. Through the cache this never waits on the network; text
    /// being typed is kept.
    pub fn reload_live(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.store.refresh();
        decision_queue::sync(self);
        sending::prune(self);
        self.cockpit.reload(&mut self.store);
        if self.new_task.is_open() {
            self.new_task.fill(&self.store);
        }
        crate::screens::command_palette::reload(self, cx);
        match self.route.clone() {
            Route::Thread | Route::Cockpit => self.open_first_task(window, cx),
            Route::Review(task) => self.review.reload(&task, &mut self.store, cx),
            Route::Orchestrations => orchestrations::load(self, window, cx),
            Route::Agents => agents::load(self, window, cx),
            Route::Settings => settings::refresh(self, window, cx),
            Route::Concierge => concierge::reload_quietly(self),
            Route::Phones => global_settings::phones::load(self, window, cx),
            Route::Chats => {
                let projects = self.store.projects.clone();
                self.chats
                    .load(self.project.clone(), &projects, &mut self.store)
            }
            Route::Projects if self.settings.dialog => settings::refresh(self, window, cx),
            Route::Board
            | Route::Decisions
            | Route::Projects
            | Route::GlobalSettings
            | Route::Accounts
            | Route::Shortcuts
            | Route::Appearance => {}
        }
        cx.notify();
    }

    /// Runs a client call off the UI thread, then `done` with its value back on the UI thread.
    /// An error goes to the banner. What is on screen is read again in both cases.
    pub fn call<T: Send + 'static>(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        job: impl FnOnce(&dyn ServiceClient) -> ClientResult<T> + Send + 'static,
        done: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let client = self.store.client.clone();
        self.store.error = None;
        let running = cx
            .background_executor()
            .spawn(async move { job(client.as_ref()) });
        cx.spawn_in(window, async move |this, cx| {
            let result = running.await;
            let _ = this.update_in(cx, |shell, window, cx| {
                if let Some(value) = shell.store.acted(result) {
                    done(shell, value, window, cx);
                }
                shell.reload_live(window, cx);
            });
        })
        .detach();
    }
}
