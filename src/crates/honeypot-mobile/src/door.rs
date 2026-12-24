//! One address phones come in by. A browser sees each one as a site of its own.

use std::net::SocketAddr;

use honeypot_core::mobile::MobileChannel;

/// The only address its listener answers to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Door {
    channel: MobileChannel,
    /// What `Host` must say: `192.168.1.20:7422`, `pc.example.ts.net:7443`.
    authority: String,
    origin: String,
}

impl Door {
    /// Behind `tailscale serve`, which speaks HTTPS and keeps the `Host` of the browser.
    pub fn tailscale(authority: &str) -> Self {
        Self::new(MobileChannel::Tailscale, "https", authority)
    }

    /// Plain HTTP on this address of the local network.
    pub fn lan(address: SocketAddr) -> Self {
        Self::new(MobileChannel::Lan, "http", &address.to_string())
    }

    fn new(channel: MobileChannel, scheme: &str, authority: &str) -> Self {
        let authority = authority.to_ascii_lowercase();
        Self {
            channel,
            origin: format!("{scheme}://{authority}"),
            authority,
        }
    }

    pub fn channel(&self) -> MobileChannel {
        self.channel
    }

    /// What to open on the phone.
    pub fn url(&self) -> &str {
        &self.origin
    }

    pub fn is_secure(&self) -> bool {
        self.channel == MobileChannel::Tailscale
    }

    pub(crate) fn is_host(&self, host: &str) -> bool {
        host.eq_ignore_ascii_case(&self.authority)
    }

    pub(crate) fn is_origin(&self, origin: &str) -> bool {
        origin.eq_ignore_ascii_case(&self.origin)
    }

    /// `__Host-`: the browser itself then refuses the cookie without HTTPS, or from another host.
    pub(crate) fn cookie_name(&self) -> &'static str {
        if self.is_secure() { "__Host-hp" } else { "hp" }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_door_knows_its_own_address_only() {
        let door = Door::lan("192.168.1.20:7422".parse().expect("address"));
        assert_eq!(door.url(), "http://192.168.1.20:7422");
        assert!(door.is_host("192.168.1.20:7422") && !door.is_secure());
        for host in ["192.168.1.20", "localhost:7422", "evil.example:7422", ""] {
            assert!(!door.is_host(host), "{host}");
        }
        assert!(!door.is_origin("https://192.168.1.20:7422") && !door.is_origin("null"));
        let door = Door::tailscale("PC.example.ts.net:7443");
        assert_eq!(door.url(), "https://pc.example.ts.net:7443");
        assert!(door.is_origin("https://pc.example.ts.net:7443"));
        assert!(door.is_secure());
    }
}
