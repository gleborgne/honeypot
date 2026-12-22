//! The concierge (spec §17): the "Point du concierge" panel at the top of the Board, and its
//! page in the Configuration section (agent file, on/off, schedule, budget, state).
//!
//! The logic (when the panel shows, what the refresh button can do) is in `honeypot_view::concierge`.
//! Settings are saved at once, like the machine page; the agent file is written by the service
//! (`POST` / `PUT /concierge/agent`), never by the app.

use gpui_kit::component::input::InputState;
use gpui_kit::*;

use crate::app::Shell;
use honeypot_client::concierge::*;
use honeypot_ui::i18n::tr;

mod agent_card;
mod home_panel;
mod requests;
mod settings_page;

pub use home_panel::home_panel;
pub use requests::{load, reload_quietly};
pub use settings_page::render;

pub struct ConciergeState {
    settings: Option<ConciergeSettings>,
    loading: bool,
    saving: bool,
    /// The agent file is being created.
    creating: bool,
    /// Result of the last save: `Ok` shows "Saved", `Err` the reason.
    status: Option<Result<(), String>>,
    /// The agent file changed on disk since the page read it.
    conflict: bool,
    /// The inputs hold what the service sent (once per load, so typing is never overwritten).
    synced: bool,
    model: Entity<InputState>,
    time: Entity<InputState>,
    time_error: bool,
    /// The agent to create: harness, model and effort.
    draft_harness: Option<String>,
    draft_effort: Option<String>,
    draft_model: Entity<InputState>,
}

impl ConciergeState {
    pub fn new(window: &mut Window, cx: &mut Context<Shell>) -> Self {
        Self {
            settings: None,
            loading: false,
            saving: false,
            creating: false,
            status: None,
            conflict: false,
            synced: false,
            model: cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(tr("ui.concierge.settings.model_placeholder"))
            }),
            time: cx.new(|cx| InputState::new(window, cx).placeholder("09:00")),
            time_error: false,
            draft_harness: None,
            draft_effort: None,
            draft_model: cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(tr("ui.concierge.settings.model_placeholder"))
            }),
        }
    }

    /// Fills the inputs from the service's answer.
    fn sync(&mut self, view: &ConciergeView, window: &mut Window, cx: &mut Context<Shell>) {
        let model = view
            .agent
            .as_ref()
            .and_then(|a| a.model.clone())
            .unwrap_or_default();
        self.model
            .update(cx, |input, cx| input.set_value(model, window, cx));
        if let Some(settings) = &self.settings {
            let time = settings.digest_time.clone();
            self.time
                .update(cx, |input, cx| input.set_value(time, window, cx));
        }
        self.synced = true;
    }
}
