//! `tailscale serve`, which gives the phones an HTTPS address of this PC. HoneyPot reads the state
//! of Tailscale, and adds or removes one entry: its own.

use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;

use async_trait::async_trait;
use honeypot_core::mobile::MobileProblem;
use serde_json::Value;

/// `serve` waits for ever when it asks a question.
const LIMIT: Duration = Duration::from_secs(20);

/// What the command said.
#[derive(Debug, Clone, Default)]
pub struct Said {
    pub ok: bool,
    pub out: String,
    pub err: String,
}

/// The `tailscale` command; the tests have their own.
#[async_trait]
pub trait Tailscale: Send + Sync + 'static {
    /// An error of kind `NotFound`: it is not installed.
    async fn run(&self, args: &[&str]) -> std::io::Result<Said>;
}

/// The command installed on this PC.
pub struct Installed;

fn program() -> Option<PathBuf> {
    let known = [
        std::env::var_os("ProgramFiles").map(|folder| {
            PathBuf::from(folder)
                .join("Tailscale")
                .join("tailscale.exe")
        }),
        Some(PathBuf::from(
            "/Applications/Tailscale.app/Contents/MacOS/Tailscale",
        )),
    ];
    honeypot_process::find_program("tailscale")
        .or_else(|| known.into_iter().flatten().find(|path| path.is_file()))
}

#[async_trait]
impl Tailscale for Installed {
    async fn run(&self, args: &[&str]) -> std::io::Result<Said> {
        let program = program().ok_or(std::io::ErrorKind::NotFound)?;
        let mut command = tokio::process::Command::new(program);
        command.args(args).stdin(Stdio::null()).kill_on_drop(true);
        #[cfg(windows)]
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        let output = tokio::time::timeout(LIMIT, command.output())
            .await
            .map_err(|_| std::io::ErrorKind::TimedOut)??;
        Ok(Said {
            ok: output.status.success(),
            out: String::from_utf8_lossy(&output.stdout).into_owned(),
            err: String::from_utf8_lossy(&output.stderr).into_owned(),
        })
    }
}

/// Why the phones cannot come by Tailscale.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Trouble {
    pub problem: MobileProblem,
    pub detail: Option<String>,
}

impl Trouble {
    pub fn new(problem: MobileProblem, detail: impl Into<Option<String>>) -> Self {
        let detail: Option<String> = detail.into();
        Self {
            problem,
            detail: detail
                .map(|text| text.trim().to_owned())
                .filter(|text| !text.is_empty()),
        }
    }

    fn failed(detail: impl Into<String>) -> Self {
        Self::new(MobileProblem::TailscaleFailed, detail.into())
    }
}

async fn ask(tailscale: &dyn Tailscale, args: &[&str]) -> Result<Said, Trouble> {
    tailscale.run(args).await.map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => Trouble::new(MobileProblem::TailscaleMissing, None),
        _ => Trouble::failed(e.to_string()),
    })
}

/// The name of this PC on Tailscale, once it can serve HTTPS.
pub async fn name(tailscale: &dyn Tailscale) -> Result<String, Trouble> {
    let said = ask(tailscale, &["status", "--json"]).await?;
    // Stopped, the command fails but still writes its state.
    let Ok(status) = serde_json::from_str::<Value>(&said.out) else {
        return Err(Trouble::new(MobileProblem::TailscaleStopped, said.err));
    };
    if status["BackendState"] != "Running" {
        let state = status["BackendState"].as_str().unwrap_or_default();
        return Err(Trouble::new(
            MobileProblem::TailscaleStopped,
            state.to_owned(),
        ));
    }
    let name = status["Self"]["DNSName"].as_str().unwrap_or_default();
    let name = name.trim_end_matches('.').to_ascii_lowercase();
    let certified = status["CertDomains"].as_array().is_some_and(|names| {
        (names.iter().filter_map(Value::as_str)).any(|known| known.eq_ignore_ascii_case(&name))
    });
    if name.is_empty() || !certified {
        return Err(Trouble::new(MobileProblem::TailscaleHttpsOff, None));
    }
    Ok(name)
}

/// The entry of HoneyPot: HTTPS on `https`, carried to `port` of this PC.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Entry {
    pub https: u16,
    pub port: u16,
}

#[derive(Debug, PartialEq, Eq)]
enum Held {
    Free,
    Ours,
    ByAnother,
}

impl Entry {
    fn target(self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    /// Who holds the HTTPS port, from `serve status --json`.
    fn held(self, served: &Value) -> Held {
        let port = self.https.to_string();
        let ending = format!(":{port}");
        let sites: Vec<&Value> = (served["Web"].as_object().into_iter().flatten())
            .filter(|(site, _)| site.ends_with(&ending))
            .map(|(_, site)| &site["Handlers"])
            .collect();
        if sites.is_empty() {
            let taken = !served["TCP"][&port].is_null();
            return if taken { Held::ByAnother } else { Held::Free };
        }
        // Opened to the whole Internet, it is not what HoneyPot set.
        let public = (served["AllowFunnel"].as_object().into_iter().flatten())
            .any(|(site, open)| site.ends_with(&ending) && open == true);
        let ours = sites.iter().all(|handlers| {
            handlers.as_object().is_some_and(|all| all.len() == 1)
                && handlers["/"]["Proxy"] == self.target().as_str()
        });
        if ours && !public {
            Held::Ours
        } else {
            Held::ByAnother
        }
    }

    async fn holder(self, tailscale: &dyn Tailscale) -> Result<Held, Trouble> {
        let said = ask(tailscale, &["serve", "status", "--json"]).await?;
        if !said.ok {
            return Err(Trouble::failed(said.err));
        }
        let served: Value =
            serde_json::from_str(&said.out).map_err(|e| Trouble::failed(e.to_string()))?;
        Ok(self.held(&served))
    }

    /// Adds the entry, unless it is there. One of another program is never replaced.
    pub async fn turn_on(self, tailscale: &dyn Tailscale) -> Result<(), Trouble> {
        match self.holder(tailscale).await? {
            Held::Ours => return Ok(()),
            Held::ByAnother => {
                return Err(Trouble::failed(format!(
                    "tailscale serve: port {} is already used",
                    self.https
                )));
            }
            Held::Free => {}
        }
        let https = format!("--https={}", self.https);
        let said = ask(tailscale, &["serve", "--bg", &https, &self.target()]).await?;
        if !said.ok {
            return Err(Trouble::failed(format!("{}\n{}", said.err, said.out)));
        }
        Ok(())
    }

    /// Removes the entry, if it is the one of HoneyPot.
    pub async fn turn_off(self, tailscale: &dyn Tailscale) -> Result<(), Trouble> {
        if self.holder(tailscale).await? != Held::Ours {
            return Ok(());
        }
        let https = format!("--https={}", self.https);
        let said = ask(tailscale, &["serve", &https, "off"]).await?;
        if !said.ok {
            return Err(Trouble::failed(format!("{}\n{}", said.err, said.out)));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const ENTRY: Entry = Entry {
        https: 7443,
        port: 7421,
    };

    /// Always says the same thing.
    struct Says(Said);

    #[async_trait]
    impl Tailscale for Says {
        async fn run(&self, _args: &[&str]) -> std::io::Result<Said> {
            Ok(self.0.clone())
        }
    }

    struct Missing;

    #[async_trait]
    impl Tailscale for Missing {
        async fn run(&self, _args: &[&str]) -> std::io::Result<Said> {
            Err(std::io::ErrorKind::NotFound.into())
        }
    }

    async fn named(status: Value) -> Result<String, MobileProblem> {
        let says = Says(Said {
            ok: true,
            out: status.to_string(),
            err: String::new(),
        });
        name(&says).await.map_err(|trouble| trouble.problem)
    }

    #[tokio::test]
    async fn each_state_of_tailscale_has_its_own_problem() {
        let on = json!({
            "BackendState": "Running",
            "Self": { "DNSName": "PC.example.ts.net." },
            "CertDomains": ["pc.example.ts.net"],
        });
        assert_eq!(named(on.clone()).await, Ok("pc.example.ts.net".into()));
        let mut no_https = on.clone();
        no_https["CertDomains"] = Value::Null;
        assert_eq!(named(no_https).await, Err(MobileProblem::TailscaleHttpsOff));
        let mut stopped = on;
        stopped["BackendState"] = json!("NeedsLogin");
        assert_eq!(named(stopped).await, Err(MobileProblem::TailscaleStopped));
        let missing = name(&Missing).await.map_err(|trouble| trouble.problem);
        assert_eq!(missing, Err(MobileProblem::TailscaleMissing));
        let silent = Says(Said {
            err: "failed to connect to local Tailscale service".into(),
            ..Said::default()
        });
        let trouble = name(&silent).await.expect_err("stopped");
        assert_eq!(trouble.problem, MobileProblem::TailscaleStopped);
        assert!(trouble.detail.is_some_and(|text| text.contains("connect")));
    }

    #[test]
    fn only_the_entry_of_honeypot_is_ours() {
        let served = |target: &str| {
            json!({
                "TCP": { "7443": { "HTTPS": true }, "443": { "HTTPS": true } },
                "Web": {
                    "pc.example.ts.net:7443": { "Handlers": { "/": { "Proxy": target } } },
                    "pc.example.ts.net:443": { "Handlers": { "/": { "Path": "/srv" } } },
                },
            })
        };
        assert_eq!(ENTRY.held(&json!({})), Held::Free);
        let ours = served("http://127.0.0.1:7421");
        assert_eq!(ENTRY.held(&ours), Held::Ours);
        assert_eq!(
            ENTRY.held(&served("http://127.0.0.1:3000")),
            Held::ByAnother
        );
        let mut public = ours.clone();
        public["AllowFunnel"] = json!({ "pc.example.ts.net:7443": true });
        assert_eq!(ENTRY.held(&public), Held::ByAnother);
        let mut shared = ours;
        shared["Web"]["pc.example.ts.net:7443"]["Handlers"]["/other"] = json!({ "Text": "hi" });
        assert_eq!(ENTRY.held(&shared), Held::ByAnother);
        let raw = json!({ "TCP": { "7443": { "TCPForward": "127.0.0.1:22" } } });
        assert_eq!(ENTRY.held(&raw), Held::ByAnother);
    }
}
