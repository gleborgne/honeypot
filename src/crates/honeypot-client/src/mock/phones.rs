//! The demo phone access: two channels that open and close, a pairing window that runs out, and
//! the phones paired to this PC. Nothing listens anywhere.

use honeypot_core::mobile::{
    MobileChange, MobileChannel, MobileChannelState, MobileDevice, MobilePairing, MobileProblem,
    MobileStatus,
};
use jiff::{SignedDuration, Timestamp};

use super::{MockClient, mock_ago};
use crate::{ClientError, ClientResult, PhonesClient};

/// Address of the demo PC on each channel.
pub const TAILSCALE_URL: &str = "https://mon-pc.exemple.ts.net:7443";
pub const LAN_URL: &str = "http://192.168.1.20:7422";
/// How long a pairing window stays open (`docs/MOBILE-BUILD.md`).
const WINDOW: SignedDuration = SignedDuration::from_mins(2);
/// The codes the demo shows, in turn.
const CODES: [&str; 3] = ["482173", "905526", "137064"];

/// Where the phone access of the demo stands (`--screen phones-…`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MockPhones {
    /// Nothing open, no phone: a first visit.
    Off,
    /// Both channels open.
    Both,
    /// Tailscale without HTTPS, the Wi-Fi port taken.
    HttpsOff,
    /// Tailscale not installed, no home network.
    Missing,
    /// Tailscale stopped, the phone page not built.
    Stopped,
    /// Tailscale switched off, but its entry could not be removed.
    NotRemoved,
    /// The service does not answer about phones.
    Unavailable,
}

impl MockPhones {
    pub fn of_screen(name: &str) -> Option<Self> {
        Some(match name {
            "phones-off" | "phones-confirm" => Self::Off,
            "phones-both" | "phones-pairing" | "phones-pairing-lan" | "phones-paired"
            | "phones-expired" => Self::Both,
            "phones-https-off" => Self::HttpsOff,
            "phones-missing" => Self::Missing,
            "phones-stopped" => Self::Stopped,
            "phones-not-removed" => Self::NotRemoved,
            "phones-unavailable" | "phones-stale" => Self::Unavailable,
            _ => return None,
        })
    }
}

/// The phone access of the demo.
pub(super) struct Demo {
    tailscale: bool,
    lan: bool,
    /// What goes wrong on a channel once it is on.
    problems: (Option<MobileProblem>, Option<MobileProblem>),
    pairing: Option<MobilePairing>,
    devices: Vec<MobileDevice>,
    codes: usize,
    unavailable: bool,
    /// The entry of Tailscale is still there although the switch is off.
    left: bool,
}

fn device(
    id: &str,
    name: &str,
    channel: MobileChannel,
    paired: i64,
    seen: Option<i64>,
) -> MobileDevice {
    MobileDevice {
        id: id.into(),
        name: name.into(),
        channel,
        paired_at: mock_ago(paired),
        last_seen_at: seen.map(mock_ago),
    }
}

impl Demo {
    /// The usual demo: Tailscale open with two phones, the Wi-Fi closed.
    pub(super) fn new() -> Self {
        const DAY: i64 = 86_400;
        Self {
            tailscale: true,
            lan: false,
            problems: (None, None),
            pairing: None,
            devices: vec![
                device(
                    "d-phone",
                    "Téléphone principal",
                    MobileChannel::Tailscale,
                    3 * 3600,
                    Some(120),
                ),
                device(
                    "d-tablet",
                    "Tablette du salon",
                    MobileChannel::Lan,
                    12 * DAY,
                    Some(6 * DAY),
                ),
            ],
            codes: 0,
            unavailable: false,
            left: false,
        }
    }

    fn of(case: MockPhones) -> Self {
        let mut demo = Self::new();
        match case {
            MockPhones::Off => {
                demo.tailscale = false;
                demo.devices.clear();
            }
            MockPhones::Both => demo.lan = true,
            MockPhones::HttpsOff => {
                demo.lan = true;
                demo.problems = (
                    Some(MobileProblem::TailscaleHttpsOff),
                    Some(MobileProblem::PortTaken),
                );
            }
            MockPhones::Missing => {
                demo.lan = true;
                demo.problems = (
                    Some(MobileProblem::TailscaleMissing),
                    Some(MobileProblem::NoNetwork),
                );
            }
            MockPhones::Stopped => {
                demo.lan = true;
                demo.problems = (
                    Some(MobileProblem::TailscaleStopped),
                    Some(MobileProblem::PageMissing),
                );
            }
            MockPhones::NotRemoved => {
                demo.tailscale = false;
                demo.left = true;
            }
            MockPhones::Unavailable => demo.unavailable = true,
        }
        demo
    }

    fn channel(&self, channel: MobileChannel) -> MobileChannelState {
        let (on, problem, url) = match channel {
            MobileChannel::Tailscale => (self.tailscale, self.problems.0, TAILSCALE_URL),
            MobileChannel::Lan => (self.lan, self.problems.1, LAN_URL),
        };
        let left = self.left && channel == MobileChannel::Tailscale && !on;
        let problem = problem
            .filter(|_| on)
            .or(left.then_some(MobileProblem::TailscaleFailed));
        MobileChannelState {
            on,
            url: (on && problem.is_none()).then(|| url.to_owned()),
            problem,
            detail: (problem == Some(MobileProblem::PortTaken))
                .then(|| "127.0.0.1:7422 : os error 10048".to_owned()),
        }
    }

    fn status(&mut self) -> MobileStatus {
        if self
            .pairing
            .as_ref()
            .is_some_and(|p| p.expires_at <= Timestamp::now())
        {
            self.pairing = None;
        }
        MobileStatus {
            tailscale: self.channel(MobileChannel::Tailscale),
            lan: self.channel(MobileChannel::Lan),
            pairing: self.pairing.clone(),
            devices: self.devices.clone(),
        }
    }

    fn answering(&self) -> ClientResult<()> {
        if self.unavailable {
            return Err(ClientError::Unavailable("mobile".into()));
        }
        Ok(())
    }
}

fn refused(code: &str) -> ClientError {
    ClientError::Api {
        code: code.into(),
        message: code.replace('_', " "),
    }
}

impl MockClient {
    /// A demo whose phone access is in a given state.
    pub fn with_phones(self, case: MockPhones) -> Self {
        self.lock().phones = Demo::of(case);
        self
    }

    /// What a phone does when its person types the code: it is paired and the window closes.
    pub fn pair_a_phone(&self, name: &str) -> ClientResult<()> {
        let mut s = self.lock();
        let Some(window) = s.phones.pairing.take() else {
            return Err(refused("pairing_closed"));
        };
        s.next_id += 1;
        let now = Timestamp::now();
        let device = MobileDevice {
            id: format!("d-{}", s.next_id),
            name: name.to_owned(),
            channel: window.channel,
            paired_at: now,
            last_seen_at: Some(now),
        };
        // Latest paired first, as the service sends them.
        s.phones.devices.insert(0, device);
        s.changed();
        Ok(())
    }
}

impl PhonesClient for MockClient {
    fn mobile_status(&self) -> ClientResult<MobileStatus> {
        let mut s = self.lock();
        s.phones.answering()?;
        Ok(s.phones.status())
    }

    fn set_mobile(&self, change: MobileChange) -> ClientResult<MobileStatus> {
        let mut s = self.lock();
        s.phones.answering()?;
        if let Some(on) = change.tailscale {
            s.phones.tailscale = on;
            // Asked again, the removal goes through.
            s.phones.left = false;
        }
        if let Some(on) = change.lan {
            s.phones.lan = on;
        }
        // A window on a channel that closed goes with it.
        let demo = &mut s.phones;
        let closed = demo
            .pairing
            .as_ref()
            .is_some_and(|p| demo.channel(p.channel).url.is_none());
        if closed {
            demo.pairing = None;
        }
        let status = demo.status();
        s.changed();
        Ok(status)
    }

    fn start_mobile_pairing(&self, channel: MobileChannel) -> ClientResult<MobilePairing> {
        let mut s = self.lock();
        s.phones.answering()?;
        let Some(url) = s.phones.channel(channel).url else {
            return Err(refused("channel_off"));
        };
        let code = CODES[s.phones.codes % CODES.len()].to_owned();
        s.phones.codes += 1;
        let window = MobilePairing {
            channel,
            code,
            url,
            expires_at: Timestamp::now() + WINDOW,
        };
        s.phones.pairing = Some(window.clone());
        s.changed();
        Ok(window)
    }

    fn cancel_mobile_pairing(&self) -> ClientResult<()> {
        let mut s = self.lock();
        s.phones.answering()?;
        s.phones.pairing = None;
        s.changed();
        Ok(())
    }

    fn revoke_mobile_device(&self, id: &str) -> ClientResult<()> {
        let mut s = self.lock();
        s.phones.answering()?;
        let before = s.phones.devices.len();
        s.phones.devices.retain(|d| d.id != id);
        if s.phones.devices.len() == before {
            return Err(ClientError::NotFound(id.into()));
        }
        s.changed();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_channel_gives_its_address_once_on() {
        let client = MockClient::new().with_phones(MockPhones::Off);
        assert_eq!(client.mobile_status().unwrap(), MobileStatus::default());
        let on = client
            .set_mobile(MobileChange {
                lan: Some(true),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(on.lan.url.as_deref(), Some(LAN_URL));
        assert!(!on.tailscale.on);
    }

    #[test]
    fn a_window_needs_an_open_channel_and_closes_with_it() {
        let client = MockClient::new();
        assert!(client.start_mobile_pairing(MobileChannel::Lan).is_err());
        let first = client
            .start_mobile_pairing(MobileChannel::Tailscale)
            .unwrap();
        assert_eq!(first.url, TAILSCALE_URL);
        assert!(first.expires_at > Timestamp::now());
        let second = client
            .start_mobile_pairing(MobileChannel::Tailscale)
            .unwrap();
        assert_ne!(first.code, second.code);
        let status = client
            .set_mobile(MobileChange {
                tailscale: Some(false),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(status.pairing, None);
    }

    #[test]
    fn a_phone_pairs_then_is_revoked() {
        let client = MockClient::new();
        assert!(client.pair_a_phone("Nouveau").is_err());
        client
            .start_mobile_pairing(MobileChannel::Tailscale)
            .unwrap();
        client.pair_a_phone("Nouveau").unwrap();
        let status = client.mobile_status().unwrap();
        assert_eq!(status.pairing, None);
        assert_eq!(status.devices[0].name, "Nouveau");
        let id = status.devices[0].id.clone();
        client.revoke_mobile_device(&id).unwrap();
        assert!(client.revoke_mobile_device(&id).is_err());
        assert_eq!(client.mobile_status().unwrap().devices.len(), 2);
    }

    #[test]
    fn closing_again_finishes_the_removal_and_stays_closed() {
        let client = MockClient::new().with_phones(MockPhones::NotRemoved);
        let status = client.mobile_status().unwrap();
        assert!(!status.tailscale.on);
        assert!(status.tailscale.problem.is_some());
        let status = client
            .set_mobile(MobileChange {
                tailscale: Some(false),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(status.tailscale, MobileChannelState::default());
    }

    #[test]
    fn a_problem_keeps_the_address_back() {
        let client = MockClient::new().with_phones(MockPhones::HttpsOff);
        let status = client.mobile_status().unwrap();
        assert_eq!(
            status.tailscale.problem,
            Some(MobileProblem::TailscaleHttpsOff)
        );
        assert_eq!(status.tailscale.url, None);
        assert!(status.lan.detail.is_some());
    }
}
