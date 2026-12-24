//! What the service and the desktop app tell each other about the phones (`/mobile` routes of the
//! local API). What the phone itself reads is in `honeypot-mobile`.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

/// How a phone reaches the service. For a browser, each one is a different site: a phone is
/// paired with one of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MobileChannel {
    /// HTTPS, carried by `tailscale serve` to a loopback port.
    Tailscale,
    /// Plain HTTP on the local network.
    Lan,
}

/// Why a channel that is switched on does not work.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MobileProblem {
    TailscaleMissing,
    /// Installed, but signed out or stopped.
    TailscaleStopped,
    /// HTTPS certificates are turned off in the Tailscale network.
    TailscaleHttpsOff,
    /// Another program uses the address on Tailscale, or the command failed.
    TailscaleFailed,
    NoNetwork,
    PortTaken,
    /// This build holds no page.
    PageMissing,
    /// A problem a newer service invented.
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MobileChannelState {
    pub on: bool,
    /// What to open on the phone; `None` while it does not work.
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub problem: Option<MobileProblem>,
    /// What the system said about `problem`, as is.
    #[serde(default)]
    pub detail: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MobileDevice {
    pub id: String,
    pub name: String,
    pub channel: MobileChannel,
    pub paired_at: Timestamp,
    #[serde(default)]
    pub last_seen_at: Option<Timestamp>,
}

/// The pairing window. It closes after one use, five wrong codes or two minutes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MobilePairing {
    pub channel: MobileChannel,
    /// Six digits.
    pub code: String,
    /// What the QR code holds: the address, never the code.
    pub url: String,
    pub expires_at: Timestamp,
}

/// `GET /mobile`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MobileStatus {
    #[serde(default)]
    pub tailscale: MobileChannelState,
    #[serde(default)]
    pub lan: MobileChannelState,
    #[serde(default)]
    pub pairing: Option<MobilePairing>,
    /// Latest paired first.
    #[serde(default)]
    pub devices: Vec<MobileDevice>,
}

/// `PUT /mobile`: an absent field stays as it is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MobileChange {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tailscale: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lan: Option<bool>,
}

/// `POST /mobile/pairing`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MobilePairingRequest {
    pub channel: MobileChannel,
}
