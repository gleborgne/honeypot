//! Machine settings (one per machine, not per project): the service and its root folder, the
//! data folder, the language, the notification switches and the harnesses (health and limits).
//!
//! Every change is saved at once (`PUT /settings`) and the result shows next to the title. A new
//! root folder needs a restart of the service: the page says so and offers it.

use gpui_kit::*;

use crate::app::Shell;
use honeypot_client::*;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};

mod cards;
mod controls;
mod harnesses_card;
pub(crate) mod phones;
mod requests;
mod stall_card;
mod tickets_card;
mod update_card;

use cards::{language_card, notifications_card, service_card};
pub(crate) use controls::{
    harness_label, mono, page_card, stepper, stepper_row, switch_row, toggle,
};
use harnesses_card::harnesses_card;
use requests::check_harnesses;
pub use requests::load;
pub(crate) use requests::{run, save};
use stall_card::stall_card;
use tickets_card::tickets_card;
use update_card::update_card;

#[cfg(test)]
use crate::setup::SetupError;
#[cfg(test)]
use controls::{MAX_LIMIT, less, more};
#[cfg(test)]
use harnesses_card::set_limit;
#[cfg(test)]
use requests::root_for;

#[derive(Default)]
pub struct GlobalSettingsState {
    pub view: Option<GlobalSettings>,
    pub health: Option<Vec<HarnessHealth>>,
    loading: bool,
    checking: bool,
    saving: bool,
    /// Result of the last save: `Ok` shows "Saved", `Err` the reason.
    status: Option<Result<(), String>>,
    /// Why the chosen root folder was refused.
    root_error: Option<String>,
    tickets: tickets_card::TicketAccounts,
}

impl GlobalSettingsState {
    pub fn saving(&self) -> bool {
        self.saving
    }
}

/// What the last save came to, beside the title of the page.
pub(crate) fn save_status(shell: &Shell) -> Option<Div> {
    let st = &shell.global;
    if st.saving {
        return Some(muted(tr("ui.global.saving")));
    }
    let (color, text) = match st.status.as_ref()? {
        Ok(()) => (theme::SUCCESS_TEXT, tr("ui.global.saved")),
        Err(e) => (theme::DANGER, e.clone().into()),
    };
    Some(
        div()
            .text_size(theme::text_secondary())
            .text_color(c(color))
            .child(text),
    )
}

pub fn render(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    if shell.global.health.is_none() && !shell.global.checking {
        check_harnesses(shell, window, cx);
    }
    let title = div()
        .flex()
        .items_baseline()
        .gap_3()
        .child(page_title(tr("ui.global.title")))
        .children(save_status(shell));
    let mut page = div()
        .flex()
        .flex_col()
        .gap_4()
        .w_full()
        .max_w(px(crate::screens::settings::PAGE_WIDTH))
        .p_6()
        .child(title)
        .child(muted(tr("ui.global.subtitle")));

    match shell.global.view.clone() {
        None if shell.global.loading => page = page.child(empty_state(tr("ui.global.loading"))),
        None => {
            page = page.child(
                card()
                    .p_6()
                    .gap_3()
                    .items_center()
                    .child(muted(tr("ui.global.unavailable")))
                    .child(
                        button("global-reload", tr("ui.service.retry"), BtnKind::Primary)
                            .on_click(cx.listener(|shell, _, window, cx| load(shell, window, cx))),
                    ),
            )
        }
        Some(view) => {
            let busy = shell.global.saving;
            page = page
                .children(update_card(shell, cx))
                .child(service_card(shell, &view, busy, cx))
                .child(language_card(&view, busy, cx))
                .child(notifications_card(&view, busy, cx))
                .child(tickets_card(shell, cx))
                .child(stall_card(&view, busy, cx))
                .child(harnesses_card(shell, &view, busy, cx));
        }
    }
    div()
        .id("global-settings")
        .size_full()
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .items_center()
        .child(page.flex_none())
        .into_any_element()
}

#[cfg(test)]
mod tests {
    // Not `super::*`: `gpui_kit::*` brings a `test` attribute of its own.
    use super::{MAX_LIMIT, MachineSettings, SetupError, less, more, root_for, set_limit};

    #[test]
    fn limits_step_through_no_limit() {
        assert_eq!(more(None), Some(1));
        assert_eq!(more(Some(MAX_LIMIT)), Some(MAX_LIMIT));
        assert_eq!(less(Some(1)), None);
        assert_eq!(less(Some(3)), Some(2));
        assert_eq!(less(None), None);
        let mut s = MachineSettings::default();
        set_limit(&mut s, "claude", Some(2));
        assert_eq!(s.harness_limits.per_harness["claude"], 2);
        set_limit(&mut s, "claude", None);
        assert!(s.harness_limits.per_harness.is_empty());
    }

    #[test]
    fn a_new_root_must_be_a_root_folder_or_empty() {
        let dir = tempfile::tempdir().unwrap();
        let full = dir.path().join("full");
        std::fs::create_dir_all(full.join("notes")).unwrap();
        assert!(matches!(
            root_for(&full, true),
            Err(SetupError::NotARoot(_))
        ));
        let empty = dir.path().join("empty");
        std::fs::create_dir(&empty).unwrap();
        assert_eq!(root_for(&empty, true), Ok(empty.clone()));
        assert!(empty.join("agents").is_dir());
        assert_eq!(root_for(&empty, true), Ok(empty));
    }
}
