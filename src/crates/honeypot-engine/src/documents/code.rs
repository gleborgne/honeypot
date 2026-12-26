//! The code a document speaks about.

use std::path::Path;
use std::time::Duration;

use honeypot_git::Repo;

/// A document is not kept waiting for a mark longer than this.
const PATIENCE: Duration = Duration::from_secs(5);

/// The id of the files of `workdir` as they are now, uncommitted ones included. `None` outside
/// Git, and when Git is slow or refuses: the document is worth more than its mark.
pub(crate) async fn code_of(workdir: &Path) -> Option<String> {
    let dir = workdir.to_owned();
    let read = tokio::task::spawn_blocking(move || Repo::open(dir)?.working_tree_id());
    match tokio::time::timeout(PATIENCE, read).await {
        Ok(Ok(Ok(id))) => Some(id),
        Ok(Ok(Err(e))) => {
            tracing::debug!(error = %e, "the document has no mark of the code");
            None
        }
        Ok(Err(e)) => {
            tracing::debug!(error = %e, "the document has no mark of the code");
            None
        }
        Err(_) => {
            tracing::debug!("the document has no mark of the code: Git is slow");
            None
        }
    }
}
