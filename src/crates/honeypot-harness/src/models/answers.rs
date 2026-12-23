//! Reads what each CLI answers about its models. A field that is missing or of another shape is
//! left out: a new version of a CLI must not empty the whole list.

use honeypot_core::models::{HarnessModels, ModelInfo};
use serde_json::Value;

/// The `--thinking` levels of Pi: it only says whether a model has them.
const PI_LEVELS: [&str; 7] = ["off", "minimal", "low", "medium", "high", "xhigh", "max"];

fn text(value: &Value) -> Option<String> {
    value
        .as_str()
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(str::to_owned)
}

fn items(value: &Value) -> impl Iterator<Item = &Value> {
    value.as_array().into_iter().flatten()
}

/// A model known by its id only.
fn bare(id: String) -> ModelInfo {
    ModelInfo {
        name: id.clone(),
        id,
        full_id: None,
        efforts: None,
    }
}

/// The answer to `initialize`. Its entry `default` is not a model: it says which one is taken.
pub(super) fn claude(answer: &Value) -> HarnessModels {
    let mut found = HarnessModels::default();
    for entry in items(&answer["models"]) {
        let Some(id) = text(&entry["value"]) else {
            continue;
        };
        let model = ModelInfo {
            name: text(&entry["displayName"]).unwrap_or_else(|| id.clone()),
            full_id: text(&entry["resolvedModel"]).filter(|full| *full != id),
            // Absent when the model has no effort setting.
            efforts: Some(
                items(&entry["supportedEffortLevels"])
                    .filter_map(text)
                    .collect(),
            ),
            id,
        };
        if model.id == "default" {
            found.default = Some(model);
        } else {
            found.models.push(model);
        }
    }
    if let Some(default) = &mut found.default
        && let Some(full) = default.full_id.take()
    {
        let same = found
            .models
            .iter()
            .find(|m| m.id == full || m.full_id.as_ref() == Some(&full));
        default.name = same.map_or_else(|| full.clone(), |m| m.name.clone());
        default.id = full;
    }
    found
}

/// The answers to `model/list` and `config/read`. The model of the person's own settings wins
/// over the default of Codex.
pub(super) fn codex(list: &Value, config: Option<&Value>) -> HarnessModels {
    let mut found = HarnessModels::default();
    for entry in items(&list["data"]) {
        let Some(id) = text(&entry["model"]).or_else(|| text(&entry["id"])) else {
            continue;
        };
        let model = ModelInfo {
            name: text(&entry["displayName"]).unwrap_or_else(|| id.clone()),
            full_id: None,
            efforts: entry["supportedReasoningEfforts"].as_array().map(|levels| {
                levels
                    .iter()
                    .filter_map(|l| text(&l["reasoningEffort"]))
                    .collect()
            }),
            id,
        };
        if entry["isDefault"] == true {
            found.default = Some(model.clone());
        }
        if entry["hidden"] != true {
            found.models.push(model);
        }
    }
    if let Some(own) = config.and_then(|c| text(&c["config"]["model"])) {
        let known = found.models.iter().find(|m| m.id == own).cloned();
        found.default = Some(known.unwrap_or_else(|| bare(own)));
    }
    found
}

fn option<'a>(answer: &'a Value, id: &str) -> Option<&'a Value> {
    items(&answer["configOptions"]).find(|o| o["id"] == id)
}

/// The models in the options of a new session; their levels are read one model at a time.
pub(super) fn antigravity(session: &Value) -> HarnessModels {
    let Some(option) = option(session, "model") else {
        return HarnessModels::default();
    };
    let models: Vec<ModelInfo> = items(&option["options"])
        .filter_map(|entry| {
            let mut model = bare(text(&entry["value"])?);
            if let Some(name) = text(&entry["name"]) {
                model.name = name;
            }
            Some(model)
        })
        .collect();
    let default = text(&option["currentValue"]).map(|id| {
        let known = models.iter().find(|m| m.id == id).cloned();
        known.unwrap_or_else(|| bare(id))
    });
    HarnessModels { default, models }
}

/// The levels of the model just chosen: none when it has no such option.
pub(super) fn antigravity_efforts(answer: &Value) -> Vec<String> {
    option(answer, "thought_level")
        .map(|o| {
            items(&o["options"])
                .filter_map(|l| text(&l["value"]))
                .collect()
        })
        .unwrap_or_default()
}

/// The output of `opencode models`: one `provider/model` per line.
pub(super) fn opencode(output: &str) -> HarnessModels {
    let models = output
        .lines()
        .map(str::trim)
        .filter(|line| line.contains('/') && !line.contains(char::is_whitespace))
        .map(|line| bare(line.to_owned()))
        .collect();
    HarnessModels {
        default: None,
        models,
    }
}

/// The data of `get_available_models` and of `get_state`.
pub(super) fn pi(list: &Value, state: &Value) -> HarnessModels {
    let read = |entry: &Value| {
        let id = text(&entry["id"])?;
        let id = match text(&entry["provider"]) {
            Some(provider) => format!("{provider}/{id}"),
            None => id,
        };
        Some(ModelInfo {
            name: text(&entry["name"]).unwrap_or_else(|| id.clone()),
            full_id: None,
            efforts: entry["reasoning"].as_bool().map(|thinks| {
                let levels = PI_LEVELS.iter().filter(|_| thinks);
                levels.map(|l| (*l).to_owned()).collect()
            }),
            id,
        })
    };
    HarnessModels {
        default: read(&state["model"]),
        models: items(&list["models"]).filter_map(read).collect(),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;
    use serde_json::json;

    fn ids(found: &HarnessModels) -> Vec<&str> {
        found.models.iter().map(|m| m.id.as_str()).collect()
    }

    fn efforts(found: &HarnessModels, id: &str) -> Vec<String> {
        found.find(id).unwrap().efforts.clone().unwrap()
    }

    #[test]
    fn claude_names_its_default_after_the_real_model() {
        let found = claude(&json!({"models": [
            {"value": "default", "resolvedModel": "claude-opus-5-6", "displayName": "Default (recommended)",
             "supportsEffort": true, "supportedEffortLevels": ["low", "high", "xhigh"]},
            {"value": "opus", "resolvedModel": "claude-opus-5-6", "displayName": "Opus",
             "supportsEffort": true, "supportedEffortLevels": ["low", "high", "xhigh"]},
            {"value": "haiku", "resolvedModel": "claude-haiku-4-5", "displayName": "Haiku"},
        ]}));
        assert_eq!(ids(&found), ["opus", "haiku"]);
        let default = found.default.as_ref().unwrap();
        assert_eq!(
            (default.id.as_str(), default.name.as_str()),
            ("claude-opus-5-6", "Opus")
        );
        assert_eq!(efforts(&found, ""), ["low", "high", "xhigh"]);
        assert_eq!(efforts(&found, "claude-opus-5-6"), ["low", "high", "xhigh"]);
        assert!(efforts(&found, "haiku").is_empty());
    }

    #[test]
    fn codex_hides_hidden_models_and_follows_the_settings() {
        let list = json!({"data": [
            {"id": "a", "model": "gpt-a", "displayName": "GPT A", "hidden": false, "isDefault": true,
             "supportedReasoningEfforts": [{"reasoningEffort": "low"}, {"reasoningEffort": "ultra"}]},
            {"id": "b", "model": "gpt-b", "displayName": "GPT B", "hidden": false, "isDefault": false,
             "supportedReasoningEfforts": [{"reasoningEffort": "medium"}]},
            {"id": "c", "model": "gpt-c", "displayName": "GPT C", "hidden": true, "isDefault": false},
        ]});
        let found = codex(&list, None);
        assert_eq!(ids(&found), ["gpt-a", "gpt-b"]);
        assert_eq!(efforts(&found, ""), ["low", "ultra"]);
        let own = |model: &str| codex(&list, Some(&json!({"config": {"model": model}})));
        assert_eq!(efforts(&own("gpt-b"), ""), ["medium"]);
        assert_eq!(own("mine").default.unwrap(), bare("mine".into()));
        // No model in the settings: the default of Codex stays.
        let unset = codex(&list, Some(&json!({"config": {"model": null}})));
        assert_eq!(unset.default.unwrap().id, "gpt-a");
    }

    #[test]
    fn antigravity_reads_models_and_levels_from_the_options() {
        let session = json!({"sessionId": "s", "configOptions": [
            {"id": "mode", "options": [{"value": "x", "name": "X"}]},
            {"id": "model", "currentValue": "neon",
             "options": [{"value": "neon", "name": "Neon"}, {"value": "carbon", "name": "Carbon"}]},
            {"id": "thought_level", "options": [{"value": "low", "name": "Low"}]},
        ]});
        let found = antigravity(&session);
        assert_eq!(ids(&found), ["neon", "carbon"]);
        assert_eq!(found.default.unwrap().name, "Neon");
        assert_eq!(antigravity_efforts(&session), ["low"]);
        assert!(antigravity_efforts(&json!({"configOptions": []})).is_empty());
    }

    #[test]
    fn opencode_keeps_only_the_lines_that_name_a_model() {
        let found = opencode("Models cache refreshed / ok\r\nanthropic/claude\r\n\nopenai/gpt\n");
        assert_eq!(ids(&found), ["anthropic/claude", "openai/gpt"]);
        assert_eq!(found.models[0].efforts, None);
    }

    #[test]
    fn pi_writes_the_provider_before_the_model() {
        let found = pi(
            &json!({"models": [
                {"id": "m1", "name": "One", "provider": "p", "reasoning": true},
                {"id": "m2", "name": "Two", "provider": "p", "reasoning": false},
            ]}),
            &json!({"model": {"id": "m2", "name": "Two", "provider": "p", "reasoning": false}}),
        );
        assert_eq!(ids(&found), ["p/m1", "p/m2"]);
        assert_eq!(efforts(&found, "p/m1"), PI_LEVELS);
        assert!(efforts(&found, "").is_empty());
    }

    #[test]
    fn an_answer_of_another_shape_gives_no_model() {
        let odd = json!({"models": "none", "data": 3, "configOptions": {}});
        for found in [
            claude(&odd),
            codex(&odd, Some(&odd)),
            antigravity(&odd),
            pi(&odd, &odd),
            opencode("error: not logged in"),
        ] {
            assert_eq!(found, HarnessModels::default());
        }
    }
}
