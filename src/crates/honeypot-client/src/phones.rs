//! The phone access of this PC: which networks are open, the pairing window and the paired
//! phones (`docs/MOBILE-BUILD.md`, "Desktop routes").
//!
//! [`PhonesClient`] is a supertrait of [`super::ServiceClient`]; the HTTP and cached
//! implementations live here, the demo one in `mock/phones.rs`.

use honeypot_core::mobile::{
    MobileChange, MobileChannel, MobilePairing, MobilePairingRequest, MobileStatus,
};
use reqwest::Method;
use serde::Serialize;
use serde::de::DeserializeOwned;

use super::cache::CachedClient;
use super::http::{HttpClient, segment};
use super::{ClientError, ClientResult};

/// What the desktop app asks about the phones. None of it is cached: the screen reads it off the
/// UI thread ([`PhonesClient::mobile_status`] blocks), and a pairing window moves by itself.
pub trait PhonesClient {
    /// Both channels, the open pairing window and the paired phones.
    fn mobile_status(&self) -> ClientResult<MobileStatus> {
        Err(ClientError::NotFound("mobile".into()))
    }
    /// Opens or closes channels; returns where they stand, problems included.
    fn set_mobile(&self, change: MobileChange) -> ClientResult<MobileStatus> {
        let _ = change;
        Err(ClientError::NotFound("mobile".into()))
    }
    /// Opens a pairing window on `channel`, replacing the one already open.
    fn start_mobile_pairing(&self, channel: MobileChannel) -> ClientResult<MobilePairing> {
        let _ = channel;
        Err(ClientError::NotFound("mobile/pairing".into()))
    }
    /// Closes the pairing window, if any.
    fn cancel_mobile_pairing(&self) -> ClientResult<()> {
        Err(ClientError::NotFound("mobile/pairing".into()))
    }
    /// Forgets a paired phone: its token stops working at once.
    fn revoke_mobile_device(&self, id: &str) -> ClientResult<()> {
        Err(ClientError::NotFound(id.into()))
    }
}

// ---------------------------------------------------------------- HTTP

const PATH: &str = "/mobile";
const PAIRING: &str = "/mobile/pairing";

fn device_path(id: &str) -> String {
    format!("/mobile/devices/{}", segment(id))
}

fn exchange<B: Serialize, T: DeserializeOwned>(
    client: &HttpClient,
    method: Method,
    path: &str,
    body: &B,
) -> ClientResult<T> {
    let body = serde_json::to_value(body).map_err(|e| ClientError::BadResponse(e.to_string()))?;
    let text = client.send(method, path, Some(&body))?;
    serde_json::from_str(&text).map_err(|e| ClientError::BadResponse(e.to_string()))
}

impl PhonesClient for HttpClient {
    fn mobile_status(&self) -> ClientResult<MobileStatus> {
        self.get(PATH)
    }

    fn set_mobile(&self, change: MobileChange) -> ClientResult<MobileStatus> {
        exchange(self, Method::PUT, PATH, &change)
    }

    fn start_mobile_pairing(&self, channel: MobileChannel) -> ClientResult<MobilePairing> {
        exchange(
            self,
            Method::POST,
            PAIRING,
            &MobilePairingRequest { channel },
        )
    }

    fn cancel_mobile_pairing(&self) -> ClientResult<()> {
        self.send(Method::DELETE, PAIRING, None).map(drop)
    }

    fn revoke_mobile_device(&self, id: &str) -> ClientResult<()> {
        self.send(Method::DELETE, &device_path(id), None).map(drop)
    }
}

// ---------------------------------------------------------------- cache

impl PhonesClient for CachedClient {
    fn mobile_status(&self) -> ClientResult<MobileStatus> {
        self.inner().mobile_status()
    }

    fn set_mobile(&self, change: MobileChange) -> ClientResult<MobileStatus> {
        self.inner().set_mobile(change)
    }

    fn start_mobile_pairing(&self, channel: MobileChannel) -> ClientResult<MobilePairing> {
        self.inner().start_mobile_pairing(channel)
    }

    fn cancel_mobile_pairing(&self) -> ClientResult<()> {
        self.inner().cancel_mobile_pairing()
    }

    fn revoke_mobile_device(&self, id: &str) -> ClientResult<()> {
        self.inner().revoke_mobile_device(id)
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::thread;

    use super::*;
    use crate::http::ServiceAddress;

    /// Answers one request on loopback and returns what was asked: request line and body.
    fn serve(status: &str, body: &str) -> (HttpClient, thread::JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let reply = format!(
            "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\
             connection: close\r\n\r\n{body}",
            body.len()
        );
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut read = Vec::new();
            let mut chunk = [0; 1024];
            loop {
                let n = stream.read(&mut chunk).unwrap();
                read.extend_from_slice(&chunk[..n]);
                let text = String::from_utf8_lossy(&read).into_owned();
                let Some((head, sent)) = text.split_once("\r\n\r\n") else {
                    continue;
                };
                let length = head
                    .lines()
                    .filter_map(|l| l.split_once(':'))
                    .find(|(k, _)| k.eq_ignore_ascii_case("content-length"))
                    .and_then(|(_, v)| v.trim().parse::<usize>().ok())
                    .unwrap_or(0);
                if sent.len() >= length || n == 0 {
                    stream.write_all(reply.as_bytes()).unwrap();
                    let line = head.lines().next().unwrap_or_default();
                    return format!("{line}\n{sent}");
                }
            }
        });
        let client = HttpClient::new(ServiceAddress {
            base_url: format!("http://127.0.0.1:{port}"),
            token: Some("t".into()),
            token_file: None,
        });
        (client, server)
    }

    #[test]
    fn a_change_sends_only_the_channel_it_moves() {
        let (client, server) = serve("200 OK", r#"{"lan":{"on":true,"url":"http://x:7422"}}"#);
        let status = client
            .set_mobile(MobileChange {
                lan: Some(true),
                ..Default::default()
            })
            .unwrap();
        assert!(status.lan.on && !status.tailscale.on);
        let asked = server.join().unwrap();
        assert!(asked.starts_with("PUT /api/v1/mobile "), "{asked}");
        assert!(asked.ends_with(r#"{"lan":true}"#), "{asked}");
    }

    #[test]
    fn pairing_names_its_channel() {
        let (client, server) = serve(
            "200 OK",
            r#"{"channel":"lan","code":"482173","url":"http://x:7422",
                "expires_at":"2026-12-24T10:02:00Z"}"#,
        );
        let window = client.start_mobile_pairing(MobileChannel::Lan).unwrap();
        assert_eq!(window.code, "482173");
        let asked = server.join().unwrap();
        assert!(asked.starts_with("POST /api/v1/mobile/pairing "), "{asked}");
        assert!(asked.ends_with(r#"{"channel":"lan"}"#), "{asked}");
    }

    #[test]
    fn a_phone_is_revoked_by_its_id() {
        let (client, server) = serve("204 No Content", "");
        client.revoke_mobile_device("d 1/x").unwrap();
        let asked = server.join().unwrap();
        assert!(
            asked.starts_with("DELETE /api/v1/mobile/devices/d%201%2Fx "),
            "{asked}"
        );
    }
}
