//! Launching an ACP agent process and connecting to its stdio.

use honeypot_process::{SpawnSpec, SupervisedChild};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::ChildStderr;

use super::{AcpOptions, AcpSession};
use crate::{HarnessError, SessionSpec};

/// Launches an ACP agent process and connects to it over its stdio. The process goes through
/// [`honeypot_process`], so the whole tree (and the commands it runs) dies with HoneyPot
/// (§14). It starts in `spec.workdir` with `spec.env`.
pub(crate) async fn launch(
    program: &str,
    args: &[String],
    spec: &SessionSpec,
    options: AcpOptions,
) -> Result<AcpSession, HarnessError> {
    let mut process = SpawnSpec::new(program).args(args);
    if !spec.workdir.as_os_str().is_empty() {
        process = process.cwd(&spec.workdir);
    }
    for (key, value) in &spec.env {
        process = process.env(key, value);
    }
    let mut child =
        SupervisedChild::spawn(&process).map_err(|e| HarnessError::Spawn(e.to_string()))?;
    if let Some(stderr) = child.stderr.take() {
        drain_stderr(stderr);
    }
    let (stdin, stdout) = match (child.stdin.take(), child.stdout.take()) {
        (Some(i), Some(o)) => (i, o),
        _ => return Err(HarnessError::Spawn("stdio pipes unavailable".into())),
    };
    AcpSession::connect_with(stdout, stdin, Some(child), spec, options).await
}

/// Drains the agent's stderr (a full pipe would block it) into debug logs.
fn drain_stderr(stderr: ChildStderr) {
    tokio::spawn(async move {
        let mut lines = BufReader::new(stderr).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            tracing::debug!(target: "honeypot_harness::acp", "{line}");
        }
    });
}
