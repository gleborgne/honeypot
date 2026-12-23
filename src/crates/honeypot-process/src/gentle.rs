//! Letting a process end by itself before killing it.
//!
//! A program killed while it writes its files (a renewed sign-in, a session log) can lose
//! them. It is told to end first: a farewell on its stdin, then the end of its stdin.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use tokio::io::AsyncWriteExt;
use tokio::process::ChildStdin;
use tokio::sync::Notify;
use tokio::time::{Instant, timeout, timeout_at};

use crate::SupervisedChild;

/// Processes that [`stop_in_background`] still lets end.
static STOPPING: AtomicUsize = AtomicUsize::new(0);
static STOPPED: Notify = Notify::const_new();

impl SupervisedChild {
    /// Writes `farewell` to `stdin`, closes it, and gives the process `grace` to exit. What
    /// is left of its tree is killed. The caller must keep reading the output of the process
    /// meanwhile: one that waits for its reader never exits.
    ///
    /// Returns whether it exited by itself.
    pub async fn stop_gently(
        &mut self,
        stdin: Option<ChildStdin>,
        farewell: &[u8],
        grace: Duration,
    ) -> bool {
        let own = self.stdin.take();
        let ended = timeout(grace, async {
            if let Some(mut stdin) = stdin.or(own) {
                let _ = stdin.write_all(farewell).await;
                let _ = stdin.flush().await;
            }
            self.wait().await.is_ok()
        })
        .await
        .unwrap_or(false);
        self.kill_tree();
        ended
    }
}

struct Stopping;

impl Stopping {
    fn new() -> Self {
        STOPPING.fetch_add(1, Ordering::SeqCst);
        Self
    }
}

impl Drop for Stopping {
    fn drop(&mut self) {
        STOPPING.fetch_sub(1, Ordering::SeqCst);
        STOPPED.notify_waiters();
    }
}

/// Runs `stop` (a [`SupervisedChild::stop_gently`] and what goes with it) without a caller
/// to wait for it, for a session that is dropped. Without a runtime, `stop` is dropped,
/// which kills its process.
pub fn stop_in_background(stop: impl Future<Output = ()> + Send + 'static) {
    let Ok(runtime) = tokio::runtime::Handle::try_current() else {
        return;
    };
    let stopping = Stopping::new();
    runtime.spawn(async move {
        stop.await;
        drop(stopping);
    });
}

/// Waits until every process of [`stop_in_background`] is gone, `limit` at most. For who is
/// about to exit, or to change the files these processes work in.
pub async fn wait_stopped(limit: Duration) {
    let deadline = Instant::now() + limit;
    loop {
        let mut stopped = std::pin::pin!(STOPPED.notified());
        stopped.as_mut().enable();
        if STOPPING.load(Ordering::SeqCst) == 0 || timeout_at(deadline, stopped).await.is_err() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SpawnSpec;

    /// Ends when its stdin does.
    fn polite() -> SupervisedChild {
        let spec = if cfg!(windows) {
            SpawnSpec::new("findstr").arg("x")
        } else {
            SpawnSpec::new("cat")
        };
        SupervisedChild::spawn(&spec).unwrap()
    }

    /// Never looks at its stdin.
    fn stubborn() -> SupervisedChild {
        let spec = if cfg!(windows) {
            SpawnSpec::new("ping").args(["-n", "60", "127.0.0.1"])
        } else {
            SpawnSpec::new("sleep").arg("60")
        };
        SupervisedChild::spawn(&spec).unwrap()
    }

    #[tokio::test]
    async fn a_process_that_listens_ends_by_itself() {
        let mut child = polite();
        assert!(
            child
                .stop_gently(None, b"bye\n", Duration::from_secs(20))
                .await
        );
    }

    #[tokio::test]
    async fn a_process_that_does_not_is_killed() {
        let mut child = stubborn();
        let grace = Duration::from_millis(100);
        assert!(!child.stop_gently(None, b"", grace).await);
        timeout(Duration::from_secs(20), child.wait())
            .await
            .expect("killed")
            .unwrap();
    }

    #[tokio::test]
    async fn background_stops_can_be_waited_for() {
        let mut child = polite();
        let (done, mut ended) = tokio::sync::oneshot::channel();
        stop_in_background(async move {
            let _ = done.send(child.stop_gently(None, b"", Duration::from_secs(20)).await);
        });
        wait_stopped(Duration::from_secs(30)).await;
        assert!(ended.try_recv().unwrap());
    }
}
