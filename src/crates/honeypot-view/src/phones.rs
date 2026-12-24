//! What Settings › Phones says: where each channel stands and what to do when it fails, the
//! pairing window and the paired phones.

use std::collections::BTreeSet;

use honeypot_core::mobile::{
    MobileChannel, MobileChannelState, MobileDevice, MobileProblem, MobileStatus,
};
use honeypot_i18n::{tr, trf};
use jiff::Timestamp;

use crate::thread::stamp;

/// Port of the Wi-Fi listener when its address does not say (`docs/MOBILE-BUILD.md`).
pub const LAN_PORT: u16 = 7422;

/// Where a channel stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChannelLook {
    Off,
    /// Asked for, no address yet.
    Opening,
    Open,
    Failing(MobileProblem),
}

pub fn channel_look(state: &MobileChannelState) -> ChannelLook {
    match (state.problem, state.on, &state.url) {
        (Some(problem), ..) => ChannelLook::Failing(problem),
        (None, false, _) => ChannelLook::Off,
        (None, true, None) => ChannelLook::Opening,
        (None, true, Some(_)) => ChannelLook::Open,
    }
}

/// What is wrong on a channel, and what to do about it.
pub fn problem_text(problem: MobileProblem) -> (String, String) {
    let name = match problem {
        MobileProblem::TailscaleMissing => "tailscale_missing",
        MobileProblem::TailscaleStopped => "tailscale_stopped",
        MobileProblem::TailscaleHttpsOff => "tailscale_https_off",
        MobileProblem::TailscaleFailed => "tailscale_failed",
        MobileProblem::NoNetwork => "no_network",
        MobileProblem::PortTaken => "port_taken",
        MobileProblem::PageMissing => "page_missing",
        MobileProblem::Unknown => "unknown",
    };
    (
        tr(&format!("phones.problem.{name}.what")).to_string(),
        tr(&format!("phones.problem.{name}.todo")).to_string(),
    )
}

/// What is wrong and what to do, for one channel. A closed channel only fails when closing it
/// did not finish: Tailscale may still hold the address.
pub fn trouble_text(state: &MobileChannelState) -> Option<(String, String)> {
    let problem = state.problem?;
    Some(if state.on {
        problem_text(problem)
    } else {
        (
            tr("phones.problem.not_removed.what").to_string(),
            tr("phones.problem.not_removed.todo").to_string(),
        )
    })
}

/// What "Try again" asks a failing switch to be: what it already is. Trying to close again
/// never opens.
pub fn retry_wants(state: &MobileChannelState) -> bool {
    state.on
}

/// The channels a phone can be paired on, the advised one first.
pub fn pairable(status: &MobileStatus) -> Vec<MobileChannel> {
    [
        (MobileChannel::Tailscale, &status.tailscale),
        (MobileChannel::Lan, &status.lan),
    ]
    .into_iter()
    .filter(|(_, state)| channel_look(state) == ChannelLook::Open)
    .map(|(channel, _)| channel)
    .collect()
}

/// Why there is nothing to pair on: both switches are off, or one is on and not ready.
pub fn nothing_to_pair(status: &MobileStatus) -> String {
    let asked = status.tailscale.on || status.lan.on;
    tr(if asked {
        "phones.pair.not_ready"
    } else {
        "phones.pair.closed"
    })
    .to_string()
}

/// The channel the pairing is for: the one picked while it stays open, else the advised one.
pub fn picked(open: &[MobileChannel], choice: Option<MobileChannel>) -> Option<MobileChannel> {
    choice
        .filter(|c| open.contains(c))
        .or_else(|| open.first().copied())
}

pub fn channel_name(channel: MobileChannel) -> String {
    match channel {
        MobileChannel::Tailscale => tr("phones.channel.tailscale"),
        MobileChannel::Lan => tr("phones.channel.lan"),
    }
    .to_string()
}

/// "1 min 40", "40 s": how long a code stays valid. `None` once it ran out.
pub fn time_left(expires_at: Timestamp, now: Timestamp) -> Option<String> {
    let millis = expires_at.as_millisecond() - now.as_millisecond();
    if millis <= 0 {
        return None;
    }
    // Rounded up: a code that still works never shows zero.
    let seconds = (millis + 999) / 1000;
    Some(match (seconds / 60, seconds % 60) {
        (0, s) => format!("{s} s"),
        (m, 0) => format!("{m} min"),
        (m, s) => format!("{m} min {s:02}"),
    })
}

/// "482 173": six digits read in two halves.
pub fn code_groups(code: &str) -> String {
    let digits: Vec<char> = code.chars().collect();
    let half = digits.len() / 2;
    let (first, second) = digits.split_at(half);
    format!(
        "{} {}",
        first.iter().collect::<String>(),
        second.iter().collect::<String>()
    )
}

/// The ids of the paired phones, to tell a new one from them.
pub fn known_phones(status: &MobileStatus) -> BTreeSet<String> {
    status.devices.iter().map(|d| d.id.clone()).collect()
}

/// The phone that paired since `known` was taken.
pub fn new_phone<'a>(
    known: &BTreeSet<String>,
    status: &'a MobileStatus,
) -> Option<&'a MobileDevice> {
    status.devices.iter().find(|d| !known.contains(&d.id))
}

/// Under the name of a phone: its network, when it was paired, when it was last here.
pub fn phone_line(device: &MobileDevice, now: Timestamp) -> String {
    let mut values = vec![
        ("channel", channel_name(device.channel)),
        ("paired", stamp(device.paired_at, now)),
    ];
    let key = match device.last_seen_at {
        Some(seen) => {
            values.push(("seen", stamp(seen, now)));
            "phones.list.line"
        }
        None => "phones.list.never",
    };
    trf(key, &values).to_string()
}

/// The port the firewall must let through, read from the address of the Wi-Fi channel.
pub fn lan_port(state: &MobileChannelState) -> u16 {
    state
        .url
        .as_deref()
        .and_then(|url| url.trim_end_matches('/').rsplit_once(':'))
        .and_then(|(_, port)| port.parse().ok())
        .unwrap_or(LAN_PORT)
}

#[cfg(test)]
mod tests {
    use jiff::ToSpan;

    use super::*;

    fn state(on: bool, url: Option<&str>, problem: Option<MobileProblem>) -> MobileChannelState {
        MobileChannelState {
            on,
            url: url.map(str::to_owned),
            problem,
            detail: None,
        }
    }

    fn at(text: &str) -> Timestamp {
        text.parse().unwrap()
    }

    #[test]
    fn a_problem_wins_over_the_switch() {
        assert_eq!(channel_look(&state(false, None, None)), ChannelLook::Off);
        assert_eq!(channel_look(&state(true, None, None)), ChannelLook::Opening);
        assert_eq!(
            channel_look(&state(true, Some("http://a:1"), None)),
            ChannelLook::Open
        );
        let failing = state(false, None, Some(MobileProblem::PortTaken));
        assert_eq!(
            channel_look(&failing),
            ChannelLook::Failing(MobileProblem::PortTaken)
        );
    }

    #[test]
    fn every_problem_has_its_two_sentences_in_both_languages() {
        use MobileProblem::*;
        for locale in ["en", "fr"] {
            let _here = honeypot_i18n::use_locale_here(locale);
            for problem in [
                TailscaleMissing,
                TailscaleStopped,
                TailscaleHttpsOff,
                TailscaleFailed,
                NoNetwork,
                PortTaken,
                PageMissing,
                Unknown,
            ] {
                let (what, todo) = problem_text(problem);
                assert!(!what.starts_with("phones."), "{locale} {what}");
                assert!(!todo.starts_with("phones."), "{locale} {todo}");
            }
        }
    }

    #[test]
    fn trying_again_keeps_the_switch_where_it_is() {
        let left = state(false, None, Some(MobileProblem::TailscaleFailed));
        assert!(!retry_wants(&left));
        let broken = state(true, None, Some(MobileProblem::TailscaleFailed));
        assert!(retry_wants(&broken));
        // A switch-off that did not finish is not told as a page that was not published.
        assert_ne!(trouble_text(&left), trouble_text(&broken));
        assert_eq!(trouble_text(&state(false, None, None)), None);
    }

    #[test]
    fn only_open_channels_pair_and_tailscale_comes_first() {
        let status = MobileStatus {
            tailscale: state(true, Some("https://a:1"), None),
            lan: state(true, Some("http://b:2"), None),
            ..Default::default()
        };
        let open = pairable(&status);
        assert_eq!(open, [MobileChannel::Tailscale, MobileChannel::Lan]);
        assert_eq!(picked(&open, None), Some(MobileChannel::Tailscale));
        assert_eq!(
            picked(&open, Some(MobileChannel::Lan)),
            Some(MobileChannel::Lan)
        );
        assert_eq!(
            picked(&[MobileChannel::Tailscale], Some(MobileChannel::Lan)),
            Some(MobileChannel::Tailscale)
        );
        assert!(pairable(&MobileStatus::default()).is_empty());
        let failing = MobileStatus {
            lan: state(true, None, Some(MobileProblem::NoNetwork)),
            ..Default::default()
        };
        assert_ne!(
            nothing_to_pair(&failing),
            nothing_to_pair(&MobileStatus::default())
        );
    }

    #[test]
    fn the_time_left_is_rounded_up_and_ends() {
        let end = at("2026-12-24T10:02:00Z");
        let now = |back: i64| end.checked_sub(back.milliseconds()).unwrap();
        assert_eq!(time_left(end, now(100_000)).unwrap(), "1 min 40");
        assert_eq!(time_left(end, now(120_000)).unwrap(), "2 min");
        assert_eq!(time_left(end, now(65_000)).unwrap(), "1 min 05");
        assert_eq!(time_left(end, now(200)).unwrap(), "1 s");
        assert_eq!(time_left(end, end), None);
    }

    #[test]
    fn a_code_reads_in_two_halves_and_a_port_from_the_address() {
        assert_eq!(code_groups("482173"), "482 173");
        let lan = state(true, Some("http://192.168.1.20:9000/"), None);
        assert_eq!(lan_port(&lan), 9000);
        assert_eq!(lan_port(&state(true, None, None)), LAN_PORT);
    }

    #[test]
    fn a_new_phone_is_the_one_not_seen_before() {
        let phone = |id: &str| MobileDevice {
            id: id.into(),
            name: id.into(),
            channel: MobileChannel::Lan,
            paired_at: at("2026-12-20T10:00:00Z"),
            last_seen_at: None,
        };
        let mut status = MobileStatus {
            devices: vec![phone("a")],
            ..Default::default()
        };
        let known = known_phones(&status);
        assert!(new_phone(&known, &status).is_none());
        status.devices.insert(0, phone("b"));
        assert_eq!(new_phone(&known, &status).unwrap().id, "b");
    }
}
