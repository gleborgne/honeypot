//! What the demo does when the concierge is asked or set up.

use super::*;

/// The digest published when "Faire le point" is clicked.
const MOCK_DIGEST_FRESH: &str = "À l'instant : rien de nouveau depuis le dernier point, sauf que [Import des tickets Azure DevOps](task:honeypot/t-azure) avance bien (étape 4 sur 7). **Aucune** décision ne devrait te bloquer d'ici ce soir.";
use jiff::Timestamp;
use std::sync::Arc;
#[cfg(not(test))]
use std::time::Duration;

impl MockClient {
    pub(super) fn demo_request_digest(&self) -> ClientResult<()> {
        use crate::concierge::{ConciergeStatus, Digest};
        let mut s = self.lock();
        let api = |code: &str| ClientError::Api {
            code: code.into(),
            message: code.into(),
        };
        let view = &mut s.concierge.view;
        match view.status {
            _ if !view.enabled || view.status == ConciergeStatus::Disabled => {
                return Err(api("concierge_disabled"));
            }
            ConciergeStatus::Running => return Err(api("concierge_busy")),
            ConciergeStatus::BudgetExhausted => return Err(api("concierge_budget_exhausted")),
            _ => {}
        }
        view.status = ConciergeStatus::Running;
        view.status_reason = None;
        view.wakeups_today += 1;
        s.changed();
        // The "model" answers a few seconds later.
        let state = Arc::clone(&self.state);
        std::thread::spawn(move || {
            #[cfg(not(test))]
            std::thread::sleep(Duration::from_secs(4));
            let mut s = state.lock().expect("mock state");
            let view = &mut s.concierge.view;
            view.status = ConciergeStatus::Idle;
            view.last_digest = Some(Digest {
                text: MOCK_DIGEST_FRESH.to_owned(),
                published_at: Timestamp::now(),
                covers_since: view.last_digest.as_ref().map(|d| d.published_at),
                harness: view.agent.as_ref().map(|a| a.harness.clone()),
                model: view.agent.as_ref().and_then(|a| a.model.clone()),
            });
            s.changed();
        });
        Ok(())
    }

    pub(super) fn demo_create_concierge_agent(
        &self,
        draft: crate::concierge::AgentDraft,
    ) -> ClientResult<crate::concierge::ConciergeWrite> {
        use crate::concierge::{ConciergeAgent, ConciergeStatus, ConciergeWrite, MOCK_AGENT_PATH};
        let mut s = self.lock();
        let view = &mut s.concierge.view;
        if view.agent_exists {
            return Err(ClientError::Api {
                code: "concierge_exists".into(),
                message: "exists".into(),
            });
        }
        view.enabled = true;
        view.agent_exists = true;
        view.agent_path = Some(MOCK_AGENT_PATH.into());
        view.agent = Some(ConciergeAgent {
            harness: draft.harness,
            model: draft.model.filter(|m| !m.trim().is_empty()),
            effort: draft.effort,
            fallback: None,
        });
        view.status = ConciergeStatus::Idle;
        s.concierge.settings.enabled = true;
        s.changed();
        Ok(ConciergeWrite::Saved)
    }

    pub(super) fn demo_update_concierge_agent(
        &self,
        patch: crate::concierge::AgentPatch,
    ) -> ClientResult<crate::concierge::ConciergeWrite> {
        let mut s = self.lock();
        let Some(agent) = s.concierge.view.agent.as_mut() else {
            return Err(ClientError::Api {
                code: "concierge_missing".into(),
                message: "missing".into(),
            });
        };
        if let Some(harness) = patch.harness {
            agent.harness = harness;
        }
        if let Some(model) = patch.model {
            agent.model = model;
        }
        if let Some(effort) = patch.effort {
            agent.effort = effort;
        }
        if let Some(fallback) = patch.fallback {
            agent.fallback = fallback;
        }
        s.changed();
        Ok(crate::concierge::ConciergeWrite::Saved)
    }

    pub(super) fn demo_save_concierge_settings(
        &self,
        settings: crate::concierge::ConciergeSettings,
    ) -> ClientResult<crate::concierge::ConciergeSettings> {
        use crate::concierge::ConciergeStatus;
        if let Err(code) = settings.validate() {
            return Err(ClientError::Api {
                code: code.into(),
                message: code.into(),
            });
        }
        let mut s = self.lock();
        let view = &mut s.concierge.view;
        view.enabled = settings.enabled;
        view.max_wakeups_per_day = settings.max_wakeups_per_day;
        view.max_task_wakeups_per_day = settings.max_task_wakeups_per_day;
        view.status = match (settings.enabled, view.status) {
            (false, _) => ConciergeStatus::Disabled,
            (true, ConciergeStatus::Disabled) => ConciergeStatus::Idle,
            (true, other) => other,
        };
        let mut saved = settings;
        saved.digest_time = crate::concierge::normalize_digest_time(&saved.digest_time)
            .unwrap_or(saved.digest_time);
        s.concierge.settings = saved.clone();
        if saved.enabled {
            // Turned on: the notes of the batches can be written again.
            for logbook in s.logbooks.values_mut() {
                logbook.note_unavailable.take_if(|why| why == "off");
            }
        }
        s.changed();
        Ok(saved)
    }
}
