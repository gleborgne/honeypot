//! Asks each harness what is left of its accounts: at start, from time to time, when a window
//! starts again, and when the person asks. Never an LLM call.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use honeypot_core::accounts::GaugeState;
use honeypot_core::{HarnessKind, LimitReport};
use honeypot_harness::{HarnessError, SessionSpec, doctor};
use tokio::task::JoinSet;

use crate::core::{Core, Frame};

/// The servers may be a little late on the reset they announced.
const AFTER_RESET: Duration = Duration::from_secs(30);

/// The questions of one account.
struct Question {
    harness: HarnessKind,
    quota: String,
    env: BTreeMap<String, String>,
}

impl Core {
    /// Asks every account. A refresh that already runs is enough: `false` then.
    pub fn refresh_limits(self: &Arc<Self>) -> bool {
        if !self.accounts.start_refresh() {
            return false;
        }
        self.publish(Frame::AccountsChanged);
        let core = Arc::clone(self);
        tokio::spawn(async move {
            core.ask_limits().await;
            core.accounts.end_refresh();
            core.publish(Frame::AccountsChanged);
        });
        true
    }

    async fn ask_limits(self: &Arc<Self>) {
        let mut asked = JoinSet::new();
        for question in self.limit_questions() {
            let Some(harness) = self.accounts.harnesses().get(question.harness) else {
                continue;
            };
            let spec = SessionSpec {
                // Nothing of a project is needed, nor read.
                workdir: std::env::temp_dir(),
                env: question.env.clone(),
                ..SessionSpec::default()
            };
            asked.spawn(async move {
                let answer = harness.limits(spec).await;
                (question, answer)
            });
        }
        while let Some(done) = asked.join_next().await {
            match done {
                Ok((question, answer)) => self.take_answer(&question, answer),
                Err(e) => tracing::warn!(error = %e, "asking for limits failed"),
            }
        }
    }

    fn limit_questions(&self) -> Vec<Question> {
        self.accounts
            .harnesses()
            .kinds()
            .into_iter()
            .map(|harness| Question {
                harness,
                quota: harness.to_string(),
                env: BTreeMap::new(),
            })
            .collect()
    }

    fn take_answer(&self, question: &Question, answer: Result<LimitReport, HarnessError>) {
        let now = self.now();
        let changed = match answer {
            Ok(report) => self.accounts.levels().take(&question.quota, report, now),
            Err(_) if !doctor::is_installed(question.harness) => {
                self.accounts.hide(&question.quota)
            }
            Err(e) => {
                let gauge = match e {
                    HarnessError::Unsupported(_) => GaugeState::Unsupported,
                    e => {
                        tracing::debug!(quota = %question.quota, error = %e, "no limits");
                        GaugeState::Unavailable
                    }
                };
                self.accounts.show(&question.quota);
                self.accounts.levels().no_answer(&question.quota, gauge)
            }
        };
        if changed {
            self.publish(Frame::AccountsChanged);
        }
    }
}

/// Keeps the levels fresh until the service stops.
pub async fn keep_fresh(core: Arc<Core>, every: Duration) {
    let mut stop = core.subscribe_shutdown();
    loop {
        core.refresh_limits();
        let now = core.now();
        let reset = core.accounts.levels().next_reset(now);
        let wait = reset
            .and_then(|at| Duration::try_from(at.duration_since(now)).ok())
            .map_or(every, |left| every.min(left + AFTER_RESET));
        tokio::select! {
            _ = stop.wait_for(|stopped| *stopped) => return,
            () = tokio::time::sleep(wait) => {}
        }
    }
}
