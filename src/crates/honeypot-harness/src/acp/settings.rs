//! The model and the effort of a session, chosen among the options the agent offers.
//!
//! An agent lists its options in `configOptions` (`session/new`, `session/resume`, and every
//! change): each has an id of its own and a `category`, `model` or `thought_level` here. An
//! older agent lists its models in `models` and takes `session/set_model`.

use serde_json::{Value, json};

use super::AcpSession;
use crate::HarnessError;

impl AcpSession {
    /// Keeps the options of an answer or a notification that carries them.
    pub(super) fn keep_options(&mut self, from: &Value) {
        if from["configOptions"].is_array() {
            self.offered = from["configOptions"].clone();
        }
    }

    /// Sets the model and the effort of [`super::AcpOptions`]. A model that cannot be set is an
    /// error: the agent would run on another one. An effort the model does not have is ignored.
    pub(super) async fn choose_settings(&mut self, session: &Value) -> Result<(), HarnessError> {
        self.keep_options(session);
        // The levels depend on the model: it comes first.
        if let Some(model) = self.options.model.clone() {
            if let Some(option) = option(&self.offered, "model") {
                let id = option["id"].clone();
                self.set_option(id, &model).await?;
            } else if session["models"].is_object() {
                let params = json!({"sessionId": self.session_id, "modelId": model});
                self.request("session/set_model", params, false).await?;
            } else {
                return Err(HarnessError::Unsupported(format!(
                    "choose the model `{model}`: this agent does not offer a choice of model"
                )));
            }
        }
        if let Some(effort) = self.options.effort.clone() {
            let level = option(&self.offered, "thought_level").filter(|o| offers(o, &effort));
            match level.map(|o| o["id"].clone()) {
                Some(id) => self.set_option(id, &effort).await?,
                None => tracing::warn!(%effort, "effort not offered by the agent: ignored"),
            }
        }
        Ok(())
    }

    async fn set_option(&mut self, id: Value, value: &str) -> Result<(), HarnessError> {
        let params = json!({"sessionId": self.session_id, "configId": id, "value": value});
        let answer = self
            .request("session/set_config_option", params, false)
            .await?;
        self.keep_options(&answer);
        Ok(())
    }
}

/// The option of a category, else the one with this id.
fn option<'a>(offered: &'a Value, category: &str) -> Option<&'a Value> {
    let options = offered.as_array()?;
    let with = |key: &str| options.iter().find(|o| o[key] == category);
    with("category").or_else(|| with("id"))
}

/// Whether an option has this value, alone or in a group.
fn offers(option: &Value, value: &str) -> bool {
    let choices = option["options"].as_array().into_iter().flatten();
    choices
        .flat_map(|choice| match choice["options"].as_array() {
            Some(group) => group.iter().collect(),
            None => vec![choice],
        })
        .any(|choice| choice["value"] == value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_option_is_found_by_its_category_then_by_its_id() {
        let offered = json!([
            {"id": "model", "category": "mode"},
            {"id": "llm", "category": "model"},
            {"id": "thought_level", "options": [{"value": "low"},
                {"group": "more", "options": [{"value": "max"}]}]},
        ]);
        assert_eq!(option(&offered, "model").unwrap()["id"], "llm");
        let level = option(&offered, "thought_level").unwrap();
        assert!(offers(level, "low") && offers(level, "max") && !offers(level, "more"));
        assert_eq!(option(&Value::Null, "model"), None);
    }
}
