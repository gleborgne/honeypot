//! `tailscale serve`, which gives the phones an HTTPS address of this PC. HoneyPot reads the state
//! of Tailscale here; its own entry is in [`super::entry`].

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

    pub(super) fn failed(detail: impl Into<String>) -> Self {
        Self::new(MobileProblem::TailscaleFailed, detail.into())
    }
}

pub(super) async fn ask(tailscale: &dyn Tailscale, args: &[&str]) -> Result<Said, Trouble> {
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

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
}
