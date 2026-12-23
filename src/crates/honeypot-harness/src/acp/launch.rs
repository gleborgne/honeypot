//! Launching an ACP agent process and connecting to its stdio.

use super::{AcpOptions, AcpSession};
use crate::{HarnessError, SessionSpec, json_rpc};

/// Launches an ACP agent process and connects to it over its stdio.
pub(crate) async fn launch(
    program: &str,
    args: &[String],
    spec: &SessionSpec,
    options: AcpOptions,
) -> Result<AcpSession, HarnessError> {
    let (child, stdin, stdout) = json_rpc::spawn(program, args, spec)?;
    AcpSession::connect_with(stdout, stdin, Some(child), spec, options).await
}
