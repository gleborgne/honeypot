//! Asks each harness what is left of its accounts: at start, from time to time, when a window
//! starts again, and when the person asks. Never an LLM call.

use std::sync::Arc;
use std::time::Duration;

use honeypot_core::LimitReport;
use honeypot_core::accounts::GaugeState;
use honeypot_engine::scheduler::QuotaKey;
use honeypot_harness::account::HarnessAccount;
use honeypot_harness::{HarnessError, SessionSpec, doctor};
use tokio::task::JoinSet;

use crate::core::{Core, Frame};

/// The servers may be a little late on the reset they announced.
const AFTER_RESET: Duration = Duration::from_secs(30);

/// The questions of one account.
struct Question {
    key: QuotaKey,
    quota: String,
    login: Option<Arc<HarnessAccount>>,
    env: Vec<(String, String)>,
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
            // Before the question: the answer only speaks of the next reset.
            let renewed = core.renewed_accounts();
            core.ask_limits().await;
            core.accounts.end_refresh();
            core.resume_renewed(&renewed);
            // An account may have credit again.
            core.engine.accounts_changed();
            core.publish(Frame::AccountsChanged);
        });
        true
    }

    /// The accounts an agent found empty, and of which a window started again since.
    fn renewed_accounts(&self) -> Vec<QuotaKey> {
        let now = self.now();
        let empty = self.engine.exhausted_accounts().into_iter();
        empty
            .filter(|(key, since)| !self.accounts.still_empty(key, *since, now))
            .map(|(key, _)| key)
            .collect()
    }

    /// Lets the work stopped by an empty quota go on, if the user wants it. The slots of the
    /// scheduler say how many agents start again together. Without a date of reset, the user
    /// says when: trying again and again would cost for nothing.
    fn resume_renewed(&self, renewed: &[QuotaKey]) {
        if !self.accounts.resume_on_reset() {
            return;
        }
        let now = self.now();
        // Another window may still be used up.
        let ready = |key: &&QuotaKey| self.accounts.has_credit(key, &[], now);
        for key in renewed.iter().filter(ready) {
            tracing::info!(quota = %key, "the quota is back: the work goes on");
            self.engine.restore_account(key);
        }
    }

    async fn ask_limits(self: &Arc<Self>) {
        let mut asked = JoinSet::new();
        for question in self.limit_questions() {
            let Some(harness) = self.accounts.harnesses().get(question.key.harness) else {
                continue;
            };
            let spec = SessionSpec {
                // Nothing of a project is needed, nor read.
                workdir: std::env::temp_dir(),
                env: question.env.iter().cloned().collect(),
                ..SessionSpec::default()
            };
            asked.spawn(async move {
                let signed_in = match &question.login {
                    Some(login) => login.signed_in().await,
                    None => None,
                };
                // An account nobody signed in to has nothing to say.
                let new = question.key.account.is_some() && signed_in != Some(true);
                let answer = if new {
                    None
                } else {
                    Some(harness.limits(spec).await)
                };
                (question, signed_in, answer)
            });
        }
        while let Some(done) = asked.join_next().await {
            match done {
                Ok((question, signed_in, answer)) => {
                    if self.accounts.set_signed_in(&question.key, signed_in) {
                        self.publish(Frame::AccountsChanged);
                    }
                    if let Some(answer) = answer {
                        self.take_answer(&question, answer);
                    }
                }
                Err(e) => tracing::warn!(error = %e, "asking for limits failed"),
            }
        }
    }

    fn limit_questions(&self) -> Vec<Question> {
        self.accounts
            .harnesses()
            .kinds()
            .into_iter()
            .flat_map(|harness| self.accounts.keys(harness).1)
            .map(|key| Question {
                quota: key.to_string(),
                login: self.accounts.login(&key),
                env: self.accounts.env(&key),
                key,
            })
            .collect()
    }

    fn take_answer(&self, question: &Question, answer: Result<LimitReport, HarnessError>) {
        let now = self.now();
        let key = &question.key;
        // Removed meanwhile.
        if key.account.is_some() && self.accounts.folder(key).is_none() {
            return;
        }
        let changed = match answer {
            Ok(report) => self.accounts.levels().take(&question.quota, report, now),
            Err(_) if !doctor::is_installed(key.harness) => self.accounts.hide(&question.quota),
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
