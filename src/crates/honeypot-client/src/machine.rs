//! What a service says of itself and of its machine (`GET /info`), and whether this app can
//! talk to it.

use honeypot_core::{API_VERSION, MachineId};
use serde::Deserialize;

/// The machine a service runs on.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct MachineInfo {
    pub id: MachineId,
    pub name: String,
    /// `windows`, `macos`, `linux`…
    pub os: String,
}

/// The answer of `GET /info`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ServiceInfo {
    pub version: String,
    /// A service older than this field does not send it.
    #[serde(default)]
    pub api: u32,
    #[serde(default)]
    pub machine: Option<MachineInfo>,
}

/// Which side must be updated before the app and the service understand each other.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outdated {
    Service,
    App,
}

impl ServiceInfo {
    /// `None`: they speak the same API.
    pub fn outdated(&self) -> Option<Outdated> {
        match self.api.cmp(&API_VERSION) {
            std::cmp::Ordering::Less => Some(Outdated::Service),
            std::cmp::Ordering::Equal => None,
            std::cmp::Ordering::Greater => Some(Outdated::App),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_older_side_is_named() {
        let info = |api: u32| ServiceInfo {
            version: "1.0.0".into(),
            api,
            machine: None,
        };
        assert_eq!(info(API_VERSION).outdated(), None);
        assert_eq!(info(API_VERSION + 1).outdated(), Some(Outdated::App));
        assert_eq!(info(API_VERSION - 1).outdated(), Some(Outdated::Service));
    }

    #[test]
    fn a_service_from_before_the_machines_still_reads() {
        let old = r#"{"version":"0.1.0","data_dir":"/d","root":"/r"}"#;
        let info: ServiceInfo = serde_json::from_str(old).unwrap();
        assert_eq!(info.outdated(), Some(Outdated::Service));
        assert_eq!(info.machine, None);
    }
}
