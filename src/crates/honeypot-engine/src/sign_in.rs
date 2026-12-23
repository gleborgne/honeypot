//! Agents whose harness is signed out: they wait here until the human signed in again.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::SystemTime;

use honeypot_core::HarnessKind;
use tokio::sync::Notify;

use crate::execution::Engine;
use crate::sync::lock;

/// The agents waiting for the sign-in of one harness.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SignedOut {
    pub harness: HarnessKind,
    /// How many agents and chats wait.
    pub agents: usize,
    /// When the first of them found out.
    pub since: SystemTime,
}

#[derive(Default)]
struct Board {
    /// Sign-ins seen, per harness.
    sign_ins: HashMap<HarnessKind, u64>,
    waiting: HashMap<u64, (HarnessKind, SystemTime)>,
    next: u64,
}

#[derive(Default)]
pub(crate) struct SignInBoard {
    board: Mutex<Board>,
    changed: Notify,
}

/// Leaves the board however the wait ends.
struct Waiting<'a> {
    board: &'a SignInBoard,
    id: u64,
}

impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        lock(&self.board.board).waiting.remove(&self.id);
    }
}

impl SignInBoard {
    /// The number of sign-ins so far: to take before a session starts, and give to
    /// [`Self::wait`] when it turns out to be signed out.
    pub fn count(&self, harness: HarnessKind) -> u64 {
        lock(&self.board)
            .sign_ins
            .get(&harness)
            .copied()
            .unwrap_or_default()
    }

    /// Until the human signed in, unless they did since `count`.
    pub async fn wait(&self, harness: HarnessKind, count: u64) {
        let _waiting = {
            let mut board = lock(&self.board);
            let id = board.next;
            board.next += 1;
            board.waiting.insert(id, (harness, SystemTime::now()));
            Waiting { board: self, id }
        };
        loop {
            // Created before the check: `notify_waiters` reaches it even if not polled yet.
            let changed = self.changed.notified();
            if self.count(harness) != count {
                return;
            }
            changed.await;
        }
    }

    pub fn signed_in(&self, harness: HarnessKind) {
        *lock(&self.board).sign_ins.entry(harness).or_default() += 1;
        self.changed.notify_waiters();
    }

    fn signed_out(&self, harness: HarnessKind) -> Option<SignedOut> {
        let board = lock(&self.board);
        let since: Vec<SystemTime> = board
            .waiting
            .values()
            .filter(|(kind, _)| *kind == harness)
            .map(|(_, since)| *since)
            .collect();
        Some(SignedOut {
            harness,
            agents: since.len(),
            since: since.into_iter().min()?,
        })
    }
}

impl Engine {
    /// The human signed in to `harness`: the agents waiting for it go on, each with the
    /// message that had no answer.
    pub fn signed_in(&self, harness: HarnessKind) {
        self.services.sign_in.signed_in(harness);
    }

    /// The agents that wait for a sign-in to `harness`, if any.
    pub fn signed_out(&self, harness: HarnessKind) -> Option<SignedOut> {
        self.services.sign_in.signed_out(harness)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use super::*;

    #[tokio::test]
    async fn everybody_goes_on_after_the_sign_in() {
        let board = Arc::new(SignInBoard::default());
        let kind = HarnessKind::Claude;
        let count = board.count(kind);
        let waits: Vec<_> = (0..3)
            .map(|_| {
                let board = Arc::clone(&board);
                tokio::spawn(async move { board.wait(kind, count).await })
            })
            .collect();
        while board.signed_out(kind).is_none_or(|w| w.agents < 3) {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        assert_eq!(board.signed_out(HarnessKind::Codex), None);
        board.signed_in(HarnessKind::Codex);
        tokio::task::yield_now().await;
        assert!(waits.iter().all(|w| !w.is_finished()));
        board.signed_in(kind);
        for wait in waits {
            tokio::time::timeout(Duration::from_secs(5), wait)
                .await
                .expect("in time")
                .expect("no panic");
        }
        assert_eq!(board.signed_out(kind), None);
        // A session that started before the sign-in does not wait for the next one.
        tokio::time::timeout(Duration::from_secs(5), board.wait(kind, count))
            .await
            .expect("at once");
    }

    #[tokio::test]
    async fn an_agent_that_stops_waiting_is_not_counted() {
        let board = SignInBoard::default();
        let kind = HarnessKind::Claude;
        let wait = tokio::time::timeout(Duration::from_millis(5), board.wait(kind, 0));
        assert!(wait.await.is_err());
        assert_eq!(board.signed_out(kind), None);
    }
}
