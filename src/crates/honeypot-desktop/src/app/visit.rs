//! What the service is told of the human's visit: that the window is in view, and which task pages
//! were opened. What is new since the last visit is worked out from it.

use std::sync::Arc;
use std::time::Instant;

use gpui_kit::*;
use honeypot_core::TaskId;

use super::{Route, Shell};
use honeypot_client::{ClientResult, ServiceClient};
use honeypot_view::presence::Windows;

/// What the windows of the app last said, together.
#[derive(Default)]
struct Visits(Windows<WindowId>);

impl Global for Visits {}

pub(super) struct Exposure {
    id: TaskId,
    since: Option<jiff::Timestamp>,
    through: jiff::Timestamp,
    start: Instant,
    sent: bool,
}

impl Shell {
    pub(crate) fn observe_summary(
        &mut self,
        row: &honeypot_view::board::Row,
        window: &Window,
    ) -> Vec<String> {
        use honeypot_view::board::resume::{baseline, resume};
        let id = &row.task.id;
        let prior = baseline(row, self.store.visit.as_ref());
        if self.summary_exposure.as_ref().is_some_and(|e| e.id != *id) {
            self.summary_exposure = None;
        }
        let since = self.summary_exposure.as_ref().map_or(prior, |e| e.since);
        let view = resume(row, since);
        if window.is_visible() && window.is_window_active() && self.summary_exposure.is_none() {
            self.summary_exposure = Some(Exposure {
                id: id.clone(),
                since,
                through: view.through,
                start: Instant::now(),
                sent: false,
            });
        }
        view.changes
    }

    pub(super) fn follow_visit(&mut self, window: &Window, cx: &mut Context<Self>) {
        // Said to a service that is not there, it would be lost: said again when it is back.
        if self.store.outage.is_some() || self.store.connection.is_some() {
            return;
        }
        let (visible, active) = (window.is_visible(), window.is_window_active());
        let id = window.window_handle().window_id();
        let visits = &mut cx.default_global::<Visits>().0;
        if visits.is_due(id, visible, active, Instant::now()) {
            // Each machine keeps its own mark.
            for (_, client) in self.store.answering() {
                tell(&client, cx, |client| client.present());
            }
        }
        let page = match &self.route {
            Route::Thread | Route::Cockpit => self.cockpit.selected.clone(),
            Route::Review(task) => Some(task.clone()),
            _ => None,
        };
        if !active
            || !visible
            || !matches!(self.route, Route::Thread)
            || !self.thread.summary_visible
        {
            self.summary_exposure = None;
        } else if let Some(e) = &mut self.summary_exposure
            && page.as_ref() == Some(&e.id)
            && !e.sent
            && e.start.elapsed().as_secs() >= 2
        {
            e.sent = true;
            if e.since.is_none_or(|at| e.through > at) {
                let (task, mark) = (e.id.clone(), e.through);
                let client = Arc::clone(&self.store.at(&task).client);
                tell(&client, cx, move |client| client.summary_seen(&task, mark));
            }
        }
        if page == self.page_seen {
            return;
        }
        // Where a note written from another program goes.
        if let Some(task) = &page {
            crate::prefs::set_last_task(task.as_str());
        }
        // The one that closes too: what came while it was on screen was seen.
        let closed = std::mem::replace(&mut self.page_seen, page.clone());
        for task in closed.iter().chain(&page) {
            self.store.opened(task);
        }
        for task in cx.default_global::<Visits>().0.turn_to(id, page) {
            self.tell_opened(task, cx);
        }
        cx.notify();
    }

    /// The window is closed.
    pub(super) fn end_visit(&mut self, window: WindowId, cx: &mut App) {
        if let Some(task) = cx.default_global::<Visits>().0.close(&window) {
            self.tell_opened(task, cx);
        }
    }

    fn tell_opened(&self, task: TaskId, cx: &App) {
        let client = Arc::clone(&self.store.at(&task).client);
        tell(&client, cx, move |client| client.task_opened(&task));
    }
}

/// One word to a service, off the UI thread. Nobody waits for it: a failure says nothing.
fn tell(
    client: &Arc<dyn ServiceClient>,
    cx: &App,
    word: impl FnOnce(&dyn ServiceClient) -> ClientResult<()> + Send + 'static,
) {
    let client = Arc::clone(client);
    cx.background_executor()
        .spawn(async move {
            let _ = word(client.as_ref());
        })
        .detach();
}
