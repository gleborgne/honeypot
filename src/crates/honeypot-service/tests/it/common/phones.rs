//! The outside of the phones, replaced: a network that is this PC only, a Tailscale that only
//! remembers what it was asked, and a phone.

use std::net::Ipv4Addr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use honeypot_service::mobile::MobileSetup;
use honeypot_service::mobile::network::Network;
use honeypot_service::mobile::tailscale::{Said, Tailscale};
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};

pub const NAME: &str = "pc.example.ts.net";
pub const HTTPS: u16 = 7443;

/// What the tests change under the feet of the service.
#[derive(Clone)]
pub struct Outside {
    pub address: Arc<Mutex<Option<Ipv4Addr>>>,
    pub tailnet: Arc<Mutex<Tailnet>>,
    /// 0: any free one, another at each opening.
    pub tailscale_port: u16,
}

pub struct Tailnet {
    pub installed: bool,
    pub status: Value,
    /// `serve status --json`.
    pub served: Value,
    /// The commands never end.
    pub hangs: bool,
    /// How many were asked for while they did.
    pub hanging: usize,
    /// The commands that change something fail.
    pub refuses: bool,
    /// Every command that changes something.
    pub changes: Vec<String>,
}

impl Default for Outside {
    fn default() -> Self {
        Self {
            address: Arc::new(Mutex::new(Some(Ipv4Addr::LOCALHOST))),
            tailnet: Arc::new(Mutex::new(Tailnet {
                installed: true,
                status: json!({
                    "BackendState": "Running",
                    "Self": { "DNSName": format!("{NAME}.") },
                    "CertDomains": [NAME],
                }),
                served: json!({}),
                hangs: false,
                hanging: 0,
                refuses: false,
                changes: Vec::new(),
            })),
            tailscale_port: 0,
        }
    }
}

impl Outside {
    /// Free ports, loopback only.
    pub fn setup(&self) -> MobileSetup {
        MobileSetup {
            tailscale_port: self.tailscale_port,
            tailscale_https: HTTPS,
            lan_port: 0,
            network: Arc::new(self.clone()),
            tailscale: Arc::new(self.clone()),
            gates: Some(Arc::new(honeypot_mobile::PhoneGates)),
            has_page: true,
            follow: Duration::from_millis(100),
            follow_tailscale: Duration::from_millis(100),
        }
    }

    pub fn changes(&self) -> Vec<String> {
        self.tailnet.lock().unwrap().changes.clone()
    }
}

impl Network for Outside {
    fn address(&self) -> Option<Ipv4Addr> {
        *self.address.lock().unwrap()
    }
}

#[async_trait]
impl Tailscale for Outside {
    async fn run(&self, args: &[&str]) -> std::io::Result<Said> {
        let hangs = {
            let mut tailnet = self.tailnet.lock().unwrap();
            tailnet.hanging += usize::from(tailnet.hangs);
            tailnet.hangs
        };
        if hangs {
            std::future::pending::<()>().await;
        }
        let mut tailnet = self.tailnet.lock().unwrap();
        if tailnet.refuses && !args.contains(&"status") {
            return Ok(Said {
                err: "not now".into(),
                ..Said::default()
            });
        }
        if !tailnet.installed {
            return Err(std::io::ErrorKind::NotFound.into());
        }
        let out = match args {
            ["status", "--json"] => tailnet.status.to_string(),
            ["serve", "status", "--json"] => tailnet.served.to_string(),
            ["serve", "--bg", "--https=7443", target] => {
                tailnet.served["TCP"]["7443"] = json!({ "HTTPS": true });
                tailnet.served["Web"][format!("{NAME}:7443")] =
                    json!({ "Handlers": { "/": { "Proxy": target } } });
                tailnet.changes.push(args.join(" "));
                String::new()
            }
            ["serve", "--https=7443", "off"] => {
                let ours = format!("{NAME}:7443");
                tailnet.served["TCP"]
                    .as_object_mut()
                    .unwrap()
                    .remove("7443");
                tailnet.served["Web"].as_object_mut().unwrap().remove(&ours);
                tailnet.changes.push(args.join(" "));
                String::new()
            }
            other => panic!("a command HoneyPot must not run: {other:?}"),
        };
        Ok(Said {
            ok: true,
            out,
            err: String::new(),
        })
    }
}

/// A browser on a phone, in front of one door.
pub struct Phone {
    pub http: reqwest::Client,
    /// `http://address:port` of the door.
    pub url: String,
    pub cookie: String,
    /// The other half of the credential.
    pub key: String,
}

impl Phone {
    pub fn at(url: &str) -> Self {
        Self {
            http: reqwest::Client::builder().no_proxy().build().unwrap(),
            url: url.to_owned(),
            cookie: String::new(),
            key: String::new(),
        }
    }

    pub async fn pair(&mut self, code: &str, name: &str) -> (StatusCode, Value) {
        let body = json!({ "code": code, "name": name });
        let sent = self.request(Method::POST, "/api/pair").json(&body).send();
        let response = sent.await.unwrap();
        if let Some(cookie) = response.headers().get("set-cookie") {
            let cookie = cookie.to_str().unwrap();
            self.cookie = cookie.split(';').next().unwrap().to_owned();
        }
        let (status, paired) = read(response).await;
        self.key = paired["key"].as_str().unwrap_or_default().to_owned();
        (status, paired)
    }

    fn request(&self, method: Method, path: &str) -> reqwest::RequestBuilder {
        (self.http.request(method, format!("{}{path}", self.url)))
            .header("origin", &self.url)
            .header("cookie", &self.cookie)
            .header("x-hp-key", &self.key)
    }

    pub async fn get(&self, path: &str) -> (StatusCode, Value) {
        let path = format!("{path}?lang=en");
        read(self.request(Method::GET, &path).send().await.unwrap()).await
    }

    /// A read that must work.
    pub async fn see(&self, path: &str) -> Value {
        let (status, value) = self.get(path).await;
        assert_eq!(status, StatusCode::OK, "GET {path}: {value}");
        value
    }

    pub async fn post(&self, path: &str, body: Value) -> (StatusCode, Value) {
        let request = self.request(Method::POST, &format!("{path}?lang=en"));
        read(request.json(&body).send().await.unwrap()).await
    }
}

async fn read(response: reqwest::Response) -> (StatusCode, Value) {
    let status = response.status();
    let text = response.text().await.unwrap();
    let value = serde_json::from_str(&text).unwrap_or(Value::String(text));
    (status, value)
}
