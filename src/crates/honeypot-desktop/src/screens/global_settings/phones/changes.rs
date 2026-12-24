//! The changes on their way to the service, and which answers still count.
//!
//! A channel change waits for Tailscale, which may stall: it only holds back its own switch, so a
//! phone can still be cut off and a code cancelled meanwhile.

use honeypot_client::{ClientError, ClientResult};
use honeypot_core::mobile::{MobileChannel, MobileStatus};

use super::PhonesState;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Change {
    /// A network switched on or off.
    Channel(MobileChannel),
    /// A code asked for or cancelled, a phone cut off.
    Pairing,
}

/// The change itself, then the status read after it: either may fail.
pub(super) type Answer = ClientResult<ClientResult<MobileStatus>>;

impl PhonesState {
    /// Whether the switch of this network waits for an answer.
    pub(super) fn switching(&self, channel: MobileChannel) -> bool {
        match channel {
            MobileChannel::Tailscale => self.switching_tailscale,
            MobileChannel::Lan => self.switching_lan,
        }
    }

    /// Moves at the start and at the end of every change: a status read across one is out of date.
    pub(super) fn stamp(&self) -> (u64, u64) {
        (self.started, self.finished)
    }

    fn mark(&mut self, change: Change, on_its_way: bool) {
        match change {
            Change::Channel(MobileChannel::Tailscale) => self.switching_tailscale = on_its_way,
            Change::Channel(MobileChannel::Lan) => self.switching_lan = on_its_way,
            Change::Pairing => self.busy = on_its_way,
        }
    }

    /// Notes a change that leaves. The number it returns goes back to [`Self::finish`].
    pub(super) fn begin(&mut self, change: Change) -> u64 {
        self.mark(change, true);
        self.started += 1;
        self.error = None;
        self.started
    }

    pub(super) fn finish(&mut self, change: Change, ticket: u64, answer: Answer) {
        self.mark(change, false);
        self.finished += 1;
        match answer {
            // An answer to an older change than the last one may undo what that one did.
            Ok(Ok(status)) if ticket == self.started => self.accept(status),
            Ok(Ok(_)) => {}
            // Done, but what it left is unknown: a cancelled code must not stay on screen.
            Ok(Err(e)) => self.load_error = Some(e.to_string()),
            // No answer: it may have been done all the same.
            Err(e @ (ClientError::Unavailable(_) | ClientError::BadResponse(_))) => {
                self.load_error = Some(e.to_string());
            }
            Err(e) => self.error = Some(e.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use honeypot_client::mock::MockClient;
    use honeypot_client::{ClientError, PhonesClient};
    use honeypot_core::mobile::MobileChannel;

    use super::{Change, PhonesState};

    const TAILSCALE: MobileChannel = MobileChannel::Tailscale;

    fn with_a_code() -> (MockClient, PhonesState) {
        let client = MockClient::new();
        let mut state = PhonesState::default();
        client.start_mobile_pairing(TAILSCALE).unwrap();
        state.accept(client.mobile_status().unwrap());
        (client, state)
    }

    fn gone() -> ClientError {
        ClientError::Unavailable("gone".into())
    }

    #[test]
    fn a_stalled_channel_holds_back_its_own_switch_only() {
        let mut state = PhonesState::default();
        state.begin(Change::Channel(TAILSCALE));
        assert!(state.switching(TAILSCALE));
        assert!(!state.switching(MobileChannel::Lan));
        // Revoking and cancelling stay available.
        assert!(!state.busy);
    }

    #[test]
    fn a_late_answer_does_not_bring_a_revoked_phone_back() {
        let client = MockClient::new();
        let mut state = PhonesState::default();
        let before = client.mobile_status().unwrap();
        let id = before.devices[0].id.clone();
        state.accept(before.clone());

        let switch = state.begin(Change::Channel(TAILSCALE));
        let revoke = state.begin(Change::Pairing);
        client.revoke_mobile_device(&id).unwrap();
        state.finish(Change::Pairing, revoke, Ok(client.mobile_status()));
        state.finish(Change::Channel(TAILSCALE), switch, Ok(Ok(before)));

        let devices = &state.status.as_ref().unwrap().devices;
        assert!(devices.iter().all(|d| d.id != id));
        assert!(!state.switching(TAILSCALE));
    }

    #[test]
    fn a_status_read_across_a_change_is_out_of_date() {
        let mut state = PhonesState::default();
        let ticket = state.begin(Change::Channel(TAILSCALE));
        let read_meanwhile = state.stamp();
        state.finish(Change::Channel(TAILSCALE), ticket, Err(gone()));
        assert_ne!(read_meanwhile, state.stamp());
    }

    #[test]
    fn a_cancelled_code_goes_even_if_the_status_cannot_be_read() {
        let (client, mut state) = with_a_code();
        let ticket = state.begin(Change::Pairing);
        client.cancel_mobile_pairing().unwrap();
        state.finish(Change::Pairing, ticket, Ok(Err(gone())));
        assert!(!state.shows_pairing());
        state.accept(client.mobile_status().unwrap());
        assert!(state.shows_pairing() && !state.pairing_open());
    }

    #[test]
    fn a_change_without_an_answer_takes_the_code_away_but_a_refusal_does_not() {
        let (_, mut state) = with_a_code();
        let refusal = ClientError::Api {
            code: "channel_off".into(),
            message: "off".into(),
        };
        let ticket = state.begin(Change::Pairing);
        state.finish(Change::Pairing, ticket, Err(refusal));
        assert!(state.shows_pairing() && state.error.is_some());

        let ticket = state.begin(Change::Pairing);
        state.finish(Change::Pairing, ticket, Err(gone()));
        assert!(!state.shows_pairing());
    }
}
