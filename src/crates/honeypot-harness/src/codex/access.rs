//! The three Codex settings of a managed run agent and how to restore its original settings.

use serde_json::{Value, json};

use super::{CodexHarness, no_tools};
use crate::{HarnessError, LiveSettings, SessionSpec};

pub(super) struct Access {
    harness: CodexHarness,
    spec: SessionSpec,
    /// What Codex runs with, until it accepts a turn that changes the settings.
    pub active: bool,
    /// The resolved settings reported when this process opened without HoneyPot's override.
    ordinary: Option<Value>,
}

impl Access {
    pub fn new(harness: CodexHarness, spec: &SessionSpec) -> Option<Self> {
        let active = spec.codex_full_access?;
        if spec.read_only || no_tools::asked_by(spec) {
            return None;
        }
        Some(Self {
            harness,
            spec: spec.clone(),
            active,
            ordinary: None,
        })
    }

    pub fn want(&mut self, full: bool) {
        self.spec.codex_full_access = Some(full);
    }

    pub fn wanted(&self) -> bool {
        self.spec.codex_full_access == Some(true)
    }

    pub fn thread_params(&self, params: &mut Value) {
        if self.active {
            extend(params, full_settings(true));
        }
    }

    pub fn opened(&mut self, response: &Value, user: &Value) -> Result<(), HarnessError> {
        let sandbox = &response["sandbox"];
        let approval = &response["approvalPolicy"];
        let reviewer = &response["approvalsReviewer"];
        if self.active {
            let expected = full_settings(false);
            if sandbox != &expected["sandboxPolicy"]
                || approval != &expected["approvalPolicy"]
                || reviewer != &expected["approvalsReviewer"]
            {
                return Err(HarnessError::Spawn(
                    "codex did not confirm the full access settings".into(),
                ));
            }
        } else if matches!(
            sandbox["type"].as_str(),
            Some("workspaceWrite" | "readOnly")
        ) && (approval.is_string() || approval.is_object())
            && reviewer.is_string()
            && user.is_object()
            && user["default_permissions"].is_null()
            && user["permissions"].is_null()
        {
            self.ordinary = Some(json!({
                "sandboxPolicy": sandbox,
                "approvalPolicy": approval,
                "approvalsReviewer": reviewer,
            }));
        }
        Ok(())
    }

    pub fn needs_resume(&self, takes_turn_settings: bool) -> bool {
        self.wanted() != self.active
            && (!takes_turn_settings || (!self.wanted() && self.ordinary.is_none()))
    }

    /// Returns the new mode to record once Codex accepts the turn.
    pub fn turn_params(&self, params: &mut Value) -> Option<bool> {
        let wanted = self.wanted();
        if wanted == self.active {
            return None;
        }
        let settings = if wanted {
            full_settings(false)
        } else {
            self.ordinary.clone()?
        };
        extend(params, settings);
        Some(wanted)
    }

    pub fn resume(&self, thread: &str) -> (CodexHarness, SessionSpec) {
        let mut spec = self.spec.clone();
        spec.resume = Some(thread.to_owned());
        (self.harness.clone(), spec)
    }

    pub fn remember_settings(&mut self, settings: &LiveSettings) {
        if let Some(model) = &settings.model {
            self.spec.model = Some(model.clone());
        }
        if let Some(effort) = &settings.effort {
            self.spec.effort = Some(effort.clone());
        }
    }
}

/// Codex must ask about commands and patches, and route the requests to HoneyPot.
fn full_settings(thread: bool) -> Value {
    let mut settings = json!({"approvalPolicy": "untrusted", "approvalsReviewer": "user"});
    if thread {
        settings["sandbox"] = json!("danger-full-access");
    } else {
        settings["sandboxPolicy"] = json!({"type": "dangerFullAccess"});
    }
    settings
}

fn extend(params: &mut Value, settings: Value) {
    params
        .as_object_mut()
        .expect("RPC parameters are an object")
        .extend(
            settings
                .as_object()
                .expect("settings are an object")
                .clone(),
        );
}
