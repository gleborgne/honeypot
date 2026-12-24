//! Settings › Phones: which networks a phone can reach this PC by, pairing one, and the paired
//! phones. The service holds it all (`/api/v1/mobile`); this page reads it and asks for changes.

use std::collections::BTreeSet;

use gpui_kit::*;
use honeypot_core::mobile::{MobileChannel, MobileDevice, MobileStatus};
use jiff::Timestamp;

use crate::app::Shell;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::theme::{self, c};
use honeypot_view::phones::{known_phones, new_phone};

mod channels;
mod devices;
mod dialogs;
mod pairing;
mod qr;
mod requests;

pub use dialogs::{close_dialog, dialogs};
pub use requests::load;

/// How a pairing window ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// The name of the phone that paired.
    Paired(String),
    Expired,
}

#[derive(Default)]
pub struct PhonesState {
    status: Option<MobileStatus>,
    loading: bool,
    /// Why the status could not be read.
    load_error: Option<String>,
    /// Why the last change was refused.
    error: Option<String>,
    /// A change is on its way.
    busy: bool,
    /// Counts the changes: a status read before one of them is out of date when it arrives.
    generation: u64,
    /// The network picked for the next pairing.
    choice: Option<MobileChannel>,
    /// The phones paired when the open window appeared.
    known: BTreeSet<String>,
    outcome: Option<Outcome>,
    /// The question asked before opening Tailscale.
    confirm_tailscale: bool,
    /// The phone about to lose its access.
    revoke: Option<MobileDevice>,
    /// The firewall was asked for a rule: what came of starting it.
    firewall: Option<Result<(), String>>,
}

impl PhonesState {
    /// Whether a code is on screen, so its time left has to be drawn again.
    pub fn pairing_open(&self) -> bool {
        self.status.as_ref().is_some_and(|s| s.pairing.is_some())
    }

    /// Takes a status read from the service, and notes how a window that closed did end.
    fn accept(&mut self, status: MobileStatus) {
        let window = self.status.as_ref().and_then(|s| s.pairing.clone());
        match (window, &status.pairing) {
            (None, Some(_)) => {
                self.known = self
                    .status
                    .as_ref()
                    .map_or_else(|| known_phones(&status), known_phones);
                self.outcome = None;
            }
            (Some(window), None) => {
                self.outcome = match new_phone(&self.known, &status) {
                    Some(device) => Some(Outcome::Paired(device.name.clone())),
                    None => (window.expires_at <= Timestamp::now()).then_some(Outcome::Expired),
                };
            }
            _ => {}
        }
        self.load_error = None;
        self.status = Some(status);
    }
}

pub fn render(shell: &mut Shell, cx: &mut Context<Shell>) -> AnyElement {
    let st = &shell.phones;
    let mut page = div()
        .flex()
        .flex_col()
        .gap_4()
        .w_full()
        .max_w(px(crate::screens::settings::PAGE_WIDTH))
        .p_6()
        .child(page_title(tr("phones.title")))
        .child(muted(tr("phones.subtitle")));
    if let Some(error) = &st.error {
        page = page.child(
            div()
                .text_size(theme::text_secondary())
                .text_color(c(theme::DANGER))
                .child(error.clone()),
        );
    }
    match st.status.clone() {
        None if st.load_error.is_none() => page = page.child(empty_state(tr("phones.loading"))),
        None => {
            page = page.child(
                card()
                    .p_6()
                    .gap_3()
                    .items_center()
                    .child(muted(tr("phones.unavailable")))
                    .children(st.load_error.clone().map(channels::detail))
                    .child(
                        button("phones-reload", tr("ui.service.retry"), BtnKind::Primary)
                            .on_click(cx.listener(|shell, _, window, cx| load(shell, window, cx))),
                    ),
            )
        }
        Some(status) => {
            page = page.child(channels::cards(shell, &status, cx));
            page = page
                .child(pairing::card_of(shell, &status, cx))
                .children(channels::firewall_card(shell, &status, cx))
                .child(devices::list(shell, &status, cx))
                .child(devices::rights());
        }
    }
    div()
        .id("phones-page")
        .size_full()
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .items_center()
        .child(page.flex_none())
        .into_any_element()
}

/// A screen of the demo (`--mock --screen phones-…`) that needs more than the mock gives.
pub fn demo(shell: &mut Shell, name: &str, cx: &mut Context<Shell>) {
    let client = shell.store.client.clone();
    let Ok(status) = client.mobile_status() else {
        return;
    };
    shell.phones.accept(status);
    match name {
        "phones-pairing" | "phones-pairing-lan" => {
            let channel = if name == "phones-pairing" {
                MobileChannel::Tailscale
            } else {
                MobileChannel::Lan
            };
            if client.start_mobile_pairing(channel).is_ok()
                && let Ok(status) = client.mobile_status()
            {
                shell.phones.accept(status);
            }
        }
        "phones-paired" => {
            let name = shell
                .phones
                .status
                .as_ref()
                .and_then(|s| s.devices.first())
                .map(|d| d.name.clone());
            shell.phones.outcome = name.map(Outcome::Paired);
        }
        "phones-expired" => shell.phones.outcome = Some(Outcome::Expired),
        "phones-confirm" => shell.phones.confirm_tailscale = true,
        "phones-revoke" => {
            shell.phones.revoke = shell
                .phones
                .status
                .as_ref()
                .and_then(|s| s.devices.first())
                .cloned();
        }
        _ => {}
    }
    cx.notify();
}

/// "Cut the access of …": the name of a button that acts on one phone.
fn named(key: &str, name: &str) -> SharedString {
    trf(key, &[("name", name.to_owned())])
}

#[cfg(test)]
mod tests {
    // Not `super::*`: `gpui_kit::*` brings a `test` attribute of its own.
    use super::{Outcome, PhonesState};
    use honeypot_client::PhonesClient;
    use honeypot_client::mock::MockClient;
    use honeypot_core::mobile::MobileChannel;

    #[test]
    fn a_window_that_closes_says_which_phone_came() {
        let client = MockClient::new();
        let mut state = PhonesState::default();
        state.accept(client.mobile_status().unwrap());
        client
            .start_mobile_pairing(MobileChannel::Tailscale)
            .unwrap();
        state.accept(client.mobile_status().unwrap());
        assert!(state.pairing_open());
        client.pair_a_phone("Nouveau").unwrap();
        state.accept(client.mobile_status().unwrap());
        assert_eq!(state.outcome, Some(Outcome::Paired("Nouveau".into())));
    }

    #[test]
    fn a_window_closed_by_hand_says_nothing() {
        let client = MockClient::new();
        let mut state = PhonesState::default();
        client
            .start_mobile_pairing(MobileChannel::Tailscale)
            .unwrap();
        state.accept(client.mobile_status().unwrap());
        client.cancel_mobile_pairing().unwrap();
        state.accept(client.mobile_status().unwrap());
        assert!(!state.pairing_open());
        assert_eq!(state.outcome, None);
    }
}
