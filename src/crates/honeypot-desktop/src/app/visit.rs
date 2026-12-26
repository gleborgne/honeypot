//! What the service is told of the human's visit: that the window is in view, and which task pages
//! were opened. What is new since the last visit is worked out from it.

use std::sync::Arc;
use std::time::Instant;

use gpui_kit::*;
use honeypot_core::TaskId;

use super::{Route, Shell};
use honeypot_client::{ClientResult, ServiceClient};

/// What the app last said.
#[derive(Default)]
pub(super) struct VisitWatch {
    presence: honeypot_view::presence::Presence,
    /// The task whose page is on screen.
    page: Option<TaskId>,
}

impl Shell {
    pub(super) fn follow_visit(&mut self, window: &Window, cx: &mut Context<Self>) {
        // Said to a service that is not there, it would be lost: said again when it is back.
        if self.store.outage.is_some() || self.store.connection.is_some() {
            return;
        }
        let (visible, active) = (window.is_visible(), window.is_window_active());
        if (self.visit.presence).is_due(visible, active, Instant::now()) {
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
        if page == self.visit.page {
            return;
        }
        // Where a note written from another program goes.
        if let Some(task) = &page {
            crate::prefs::set_last_task(task.as_str());
        }
        // The one that closes too: what came while it was on screen was seen.
        let closed = std::mem::replace(&mut self.visit.page, page.clone());
        for task in closed.into_iter().chain(page) {
            self.store.opened(&task);
            let client = Arc::clone(&self.store.at(&task).client);
            tell(&client, cx, move |client| client.task_opened(&task));
        }
        cx.notify();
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
