//! The models a harness offers on this machine, and the effort levels of each.

/// What a harness answers when asked for its models.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HarnessModels {
    /// The model it takes when none is given, when it says so.
    pub default: Option<ModelInfo>,
    /// The models to choose from, in the order of the harness.
    pub models: Vec<ModelInfo>,
}

/// One model of a harness.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelInfo {
    /// What the agent file holds and what the harness receives.
    pub id: String,
    /// The name to show.
    pub name: String,
    /// The precise model behind a short name (`opus` → `claude-opus-5-6`), when it differs.
    pub full_id: Option<String>,
    /// The effort levels, lowest first. Empty: the model has no effort setting. `None`: the
    /// harness does not say.
    pub efforts: Option<Vec<String>>,
}

impl HarnessModels {
    /// The model named `id`, by its short or its precise name. An empty `id` is the default.
    pub fn find(&self, id: &str) -> Option<&ModelInfo> {
        let id = id.trim();
        if id.is_empty() {
            return self.default.as_ref();
        }
        let by_id = self.models.iter().find(|m| m.id == id);
        by_id.or_else(|| {
            self.models
                .iter()
                .chain(&self.default)
                .find(|m| m.id == id || m.full_id.as_deref() == Some(id))
        })
    }
}
