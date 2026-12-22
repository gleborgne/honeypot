//! Build and test commands of a repository, one at a time per working directory.

use std::path::{Path, PathBuf};

use honeypot_scheduler::CheckLocks;
use honeypot_workspace::actions::{CommandOutput, run_shell};

use crate::error::EngineError;

/// Runs a repository check under the per-repository check lock: one build/test at a time
/// per working directory (they share a target folder). Used by the `run_check` tool and
/// the `run_checks` action.
pub async fn run_locked_check(
    locks: &CheckLocks<PathBuf>,
    workdir: &Path,
    command: &str,
) -> Result<CommandOutput, EngineError> {
    let _guard = locks.lock(workdir.to_path_buf()).await;
    Ok(run_shell(command, workdir).await?)
}
