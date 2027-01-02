//! The shell and the service: the event pump, live reloads, calls off the UI thread.

use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::*;
use honeypot_core::{MachineId, RequestId, TaskId};

use super::{Route, Shell, answers};
use crate::screens::decisions::sending;
use crate::screens::{
    agents, board, concierge, conversation, decision_queue, global_settings, orchestrations,
    points, review, settings, thread,
};
use crate::service_process::ServiceState;
use crate::store::Side;
use honeypot_client::*;

/// Coalesce background refreshes while editing, without delaying a service
/// restart, action results, autosaves or the delivery of log entries.
#[derive(Default)]
pub(super) struct LiveRefresh {
    typed: Option<Instant>,
    pending: Option<Instant>,
    /// When the screen was last read again.
    read: Option<Instant>,
}

/// Between two looks at what no event says: the service process, the time that passes.
const BEAT: Duration = Duration::from_millis(250);
/// The least time between two readings of the screen: answers come in bursts, and one reading
/// takes them all.
const APART: Duration = Duration::from_millis(50);

impl LiveRefresh {
    fn due(&mut self, now: Instant, requested: bool, editing: bool) -> bool {
        if requested {
            self.pending.get_or_insert(now);
        }
        let Some(since) = self.pending else {
            return false;
        };
        let typing = self
            .typed
            .is_some_and(|last| now.duration_since(last) < Duration::from_millis(400));
        !editing || !typing || now.duration_since(since) >= Duration::from_secs(2)
    }

    /// How long an event that arrives now waits before the screen is read again.
    fn rest(&self, now: Instant) -> Duration {
        let read = self.read.map(|read| now.duration_since(read));
        read.map_or(Duration::ZERO, |age| APART.saturating_sub(age))
    }
}

impl Shell {
    /// Follows the events of the service as long as the window is open.
    pub(super) fn follow_service(&self, window: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(BEAT).await;
                let pumped = this.update_in(cx, |shell, window, cx| shell.pump(window, cx));
                if pumped.is_err() {
                    break;
                }
            }
        })
        .detach();
        // A branch changed in a terminal or an editor says nothing to the service.
        cx.observe_window_activation(window, |shell, window, _| {
            if window.is_window_active() {
                shell.open_side().client.look_at_files();
            }
        })
        .detach();
        // An event, or an answer to what the screen asked, is shown as soon as it is here.
        let mut bell = honeypot_client::bell::listen();
        cx.spawn_in(window, async move |this, cx| {
            loop {
                bell.rung().await;
                let rest = this.update(cx, |shell, _| shell.live.rest(Instant::now()));
                match rest {
                    Ok(Duration::ZERO) => {}
                    Ok(rest) => cx.background_executor().timer(rest).await,
                    Err(_) => break,
                }
                let heard = this.update_in(cx, |shell, window, cx| shell.catch_up(window, cx));
                if heard.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    /// Between two [`Self::pump`]: only what the service just said.
    fn catch_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (mut dirty, changed) = self.hear();
        if changed {
            let writes = self.writes_over_page();
            if self.live.due(Instant::now(), true, writes) {
                return self.reload_live(window, cx);
            }
            // The next `pump` reads the rest.
            dirty |= self.shows_talk() && thread::reload_talks(self);
        }
        if dirty {
            cx.notify();
        }
    }

    /// A conversation with an agent is on screen.
    fn shows_talk(&self) -> bool {
        self.route == Route::Thread && thread::shows_talk(self)
    }

    pub(crate) fn typed_in_editor(&mut self) {
        self.live.typed = Some(Instant::now());
    }

    /// The events that arrived: whether to draw again, and whether to read again.
    fn hear(&mut self) -> (bool, bool) {
        let mut dirty = false;
        let mut changed = false;
        while let Ok(event) = self.events.try_recv() {
            match event {
                ServiceEvent::Log { execution, entry } => {
                    dirty |= self.cockpit.push_log(&execution, entry)
                }
                ServiceEvent::Changed | ServiceEvent::Touched(_) | ServiceEvent::Ready => {
                    changed = true
                }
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
        // The other machines, and the images that arrived.
        let news = self.store.hear();
        for (execution, entry) in news.logs {
            dirty |= self.cockpit.push_log(&execution, entry);
        }
        (dirty | news.dirty, changed | news.changed)
    }

    pub(super) fn pump(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (mut dirty, mut changed) = self.hear();
        // The service came up, went down or changed root folder.
        let service = self.service.state();
        let service_changed = service != self.service_seen;
        if service_changed {
            let up = matches!(service, ServiceState::Running { .. });
            self.service_seen = service;
            if up {
                if self.is_main() {
                    self.global.view = None;
                    global_settings::load(self, window, cx);
                }
                self.come_back(window, cx);
            }
            changed = true;
        }
        self.tick += 1;
        self.turn_page(window, cx);
        dirty |= self.follow_outage();
        // What still loads says so after a moment.
        dirty |= self.route == Route::Board && self.store.board_on_its_way();
        dirty |= self.route == Route::Thread && thread::waiting::follow(self);
        dirty |= crate::screens::app_update::follow(self, cx);
        self.follow_visit(window, cx);
        board::follow(self, window, cx);
        points::follow(self, window, cx);
        // The time before a silent machine is looked at again.
        let silent = self.store.away.iter().any(|away| !away.is_ready());
        dirty |= silent && self.tick.is_multiple_of(4);
        // The time left of a pairing code, drawn again every second.
        dirty |= self.route == Route::Phones
            && self.phones.pairing_open()
            && self.tick.is_multiple_of(4);
        // Also every 2 s: the snapshot fetches again what is too old, or failed.
        let requested = changed || self.tick.is_multiple_of(8);
        let writes = self.writes_over_page();
        if service_changed || self.live.due(Instant::now(), requested, writes) {
            self.reload_live(window, cx);
        } else if dirty {
            cx.notify();
        }
    }

    /// Reads again everything on screen. Through the cache this never waits on the network; text
    /// being typed is kept.
    pub fn reload_live(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.live.pending = None;
        self.live.read = Some(Instant::now());
        self.say_needs();
        self.store.refresh();
        self.follow_task(window);
        self.follow_project(window);
        // The number on the icon of the app is on its main window.
        if self.is_main() {
            let waiting = honeypot_view::board::list::badge(&self.store.scene().board(None));
            self.badge.show(waiting, window);
        }
        decision_queue::sync(self);
        sending::prune(self);
        self.cockpit
            .refresh(&mut self.store, self.route == Route::Cockpit);
        if self.new_task.is_open() {
            self.new_task.fill(&self.store);
        }
        crate::screens::command_palette::reload(self, cx);
        crate::screens::project_sheet::reload(self);
        // The window that edits a project opens over any screen.
        if self.settings.dialog {
            settings::refresh(self, window, cx);
        }
        match self.route.clone() {
            Route::Thread | Route::Cockpit => self.open_first_task(window, cx),
            Route::Review(task) => {
                self.review.reload(&task, &mut self.store, cx);
                review::follow_guided(self, window, cx);
            }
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
            Route::Board
            | Route::Decisions
            | Route::Projects
            | Route::GlobalSettings
            | Route::Accounts
            | Route::Machines
            | Route::Roles
            | Route::Dictation
            | Route::Shortcuts
            | Route::Appearance => {}
        }
        conversation::follow(self, window, cx);
        cx.notify();
    }

    /// Runs a call to the service of this computer off the UI thread, then `done` with its value
    /// back on the UI thread. An error goes to the banner. What is on screen is read again in
    /// both cases. What concerns a task goes through [`Self::call_to`].
    pub fn call<T: Send + 'static>(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        job: impl FnOnce(&dyn ServiceClient) -> ClientResult<T> + Send + 'static,
        done: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) + 'static,
    ) {
        self.call_to(None, window, cx, job, done);
    }

    /// The machine this task is on, for [`Self::call_to`]; `None`: this computer.
    pub fn machine_of(&self, task: &TaskId) -> Option<MachineId> {
        self.store.place(task).map(|away| away.id().clone())
    }

    /// The machine that asks this.
    pub fn machine_asking(&self, request: &RequestId) -> Option<MachineId> {
        self.store.asker(request).map(|away| away.id().clone())
    }

    /// The machine of the task that is open.
    pub fn open_machine(&self) -> Option<MachineId> {
        let task = self.cockpit.selected.as_ref();
        task.and_then(|task| self.machine_of(task))
    }

    /// What the machine of the open task said.
    pub fn open_side(&self) -> &Side {
        self.store.side(self.open_machine().as_ref())
    }

    /// [`Self::call`] to a machine; `None`: this computer.
    pub fn call_to<T: Send + 'static>(
        &mut self,
        machine: Option<MachineId>,
        window: &mut Window,
        cx: &mut Context<Self>,
        job: impl FnOnce(&dyn ServiceClient) -> ClientResult<T> + Send + 'static,
        done: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) + 'static,
    ) {
        self.call_or(machine, window, cx, job, done, |_, _, _| {});
    }

    /// [`Self::call_to`], with what to put back when the machine refuses or does not answer.
    pub fn call_or<T: Send + 'static>(
        &mut self,
        machine: Option<MachineId>,
        window: &mut Window,
        cx: &mut Context<Self>,
        job: impl FnOnce(&dyn ServiceClient) -> ClientResult<T> + Send + 'static,
        done: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) + 'static,
        failed: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let client = Arc::clone(&self.store.side(machine.as_ref()).client);
        self.store.error = None;
        answers::ask(
            window,
            cx,
            move || job(client.as_ref()),
            move |shell, result, window, cx| {
                let result = result.map_err(|error| shell.store.refusal(error, machine.as_ref()));
                match result {
                    Ok(value) => done(shell, value, window, cx),
                    Err(problem) => {
                        shell.store.error = problem.or(shell.store.error.take());
                        failed(shell, window, cx);
                    }
                }
                shell.reload_live(window, cx);
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::{APART, Duration, Instant, LiveRefresh};

    #[test]
    fn pending_background_work_runs_after_a_pause_or_on_close() {
        let now = Instant::now();
        let mut live = LiveRefresh {
            typed: Some(now),
            ..LiveRefresh::default()
        };
        assert!(!live.due(now, true, true));
        assert!(!live.due(now + Duration::from_millis(250), false, true));
        assert!(live.due(now + Duration::from_millis(400), false, true));
        assert!(live.due(now, false, false));
    }

    #[test]
    fn a_burst_of_answers_is_read_once_and_the_first_one_at_once() {
        let now = Instant::now();
        let mut live = LiveRefresh::default();
        assert_eq!(live.rest(now), Duration::ZERO);
        live.read = Some(now);
        // Forty answers in 10 ms wait for the same moment.
        for ms in 0..10 {
            let at = now + Duration::from_millis(ms);
            assert_eq!(at + live.rest(at), now + APART);
        }
        assert_eq!(live.rest(now + APART), Duration::ZERO);
    }

    #[test]
    fn continuous_input_and_service_events_cannot_starve_refreshes() {
        let start = Instant::now();
        let mut live = LiveRefresh::default();
        assert!(!live.due(start, false, true));
        for tick in 0..=8 {
            let now = start + Duration::from_millis(250 * tick);
            live.typed = Some(now);
            assert_eq!(live.due(now, true, true), tick == 8);
        }
    }
}
