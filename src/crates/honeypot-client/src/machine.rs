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

/// Why nothing can be done with a machine now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Trouble {
    /// Nobody answers at its address, or something that is not HoneyPot.
    Silent,
    KeyRefused,
    /// The version of its service.
    ServiceTooOld(String),
    /// The version of its service.
    AppTooOld(String),
    /// Another machine answers at its address: the name of that one.
    OtherMachine(String),
}

/// What the answer of `GET /info` (its status and its body) says of the service.
pub fn read_info(status: u16, body: &str) -> Result<ServiceInfo, Trouble> {
    match status {
        200 => {}
        401 => return Err(Trouble::KeyRefused),
        _ => return Err(Trouble::Silent),
    }
    let info: ServiceInfo = serde_json::from_str(body).map_err(|_| Trouble::Silent)?;
    match info.outdated() {
        Some(Outdated::Service) => Err(Trouble::ServiceTooOld(info.version)),
        Some(Outdated::App) => Err(Trouble::AppTooOld(info.version)),
        None => Ok(info),
    }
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
    fn each_answer_has_its_reason() {
        let answer = |api: u32| {
            serde_json::json!({
                "version": "9.9.9",
                "api": api,
                "machine": { "id": "m1", "name": "tower", "os": "linux" },
            })
            .to_string()
        };
        // Something else than HoneyPot at the end of the tunnel.
        assert_eq!(read_info(200, "<html>"), Err(Trouble::Silent));
        assert_eq!(read_info(404, ""), Err(Trouble::Silent));
        assert_eq!(read_info(401, ""), Err(Trouble::KeyRefused));
        assert_eq!(
            read_info(200, r#"{"version":"0.1.0"}"#),
            Err(Trouble::ServiceTooOld("0.1.0".into()))
        );
        assert_eq!(
            read_info(200, &answer(API_VERSION + 1)),
            Err(Trouble::AppTooOld("9.9.9".into()))
        );
        assert!(read_info(200, &answer(API_VERSION)).is_ok());
    }

    #[test]
    fn a_service_from_before_the_machines_still_reads() {
        let old = r#"{"version":"0.1.0","data_dir":"/d","root":"/r"}"#;
        let info: ServiceInfo = serde_json::from_str(old).unwrap();
        assert_eq!(info.outdated(), Some(Outdated::Service));
        assert_eq!(info.machine, None);
    }
}
