//! The effort levels a form offers for a harness and a model, from what the harness answered.

use honeypot_core::models::HarnessModels;

/// Offered while the levels of the harness are not known.
const USUAL: [&str; 4] = ["low", "medium", "high", "max"];

/// The levels that have a translated name, lowest first.
const RANKED: [(&str, &str); 10] = [
    ("none", "ui.catalog.effort.none"),
    ("off", "ui.catalog.effort.off"),
    ("minimal", "ui.catalog.effort.minimal"),
    ("low", "ui.catalog.effort.low"),
    ("medium", "ui.catalog.effort.medium"),
    ("high", "ui.catalog.effort.high"),
    ("xhigh", "ui.catalog.effort.xhigh"),
    ("max", "ui.catalog.effort.max"),
    ("ultra", "ui.catalog.effort.ultra"),
    ("persistent", "ui.catalog.effort.persistent"),
];

/// The name of a level in the catalogs; `None` for a level of a harness we do not know: its own
/// word is shown.
pub fn effort_key(effort: &str) -> Option<&'static str> {
    RANKED
        .iter()
        .find(|(name, _)| *name == effort)
        .map(|(_, key)| *key)
}

/// The levels `model` accepts (empty text: the default model of the harness). `None` when the
/// harness did not say.
fn known(list: Option<&HarnessModels>, model: &str) -> Option<Vec<String>> {
    let list = list?;
    if let Some(model) = list.find(model) {
        return model.efforts.clone();
    }
    // A model typed by hand: any level the harness has.
    let mut all: Vec<String> = Vec::new();
    for level in list
        .models
        .iter()
        .filter_map(|m| m.efforts.as_ref())
        .flatten()
    {
        if !all.contains(level) {
            all.push(level.clone());
        }
    }
    let rank = |level: &String| RANKED.iter().position(|(name, _)| name == level);
    all.sort_by_key(|level| rank(level).unwrap_or(RANKED.len()));
    (!all.is_empty()).then_some(all)
}

/// What the effort field shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EffortChoices {
    /// The levels to choose from, after "harness default". Holds the current one in any case,
    /// so that the form never hides what the file says.
    pub levels: Vec<String>,
    pub note: Option<EffortNote>,
}

/// What to say below the levels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EffortNote {
    /// The model has no effort setting.
    NoSetting,
    /// The current level is not one of the model.
    NotOffered,
}

pub fn effort_choices(
    list: Option<&HarnessModels>,
    model: &str,
    current: Option<&str>,
) -> EffortChoices {
    let note = if !offers(list, model, current) {
        Some(EffortNote::NotOffered)
    } else if known(list, model).is_some_and(|l| l.is_empty()) {
        Some(EffortNote::NoSetting)
    } else {
        None
    };
    let mut levels = known(list, model).unwrap_or_else(|| USUAL.map(str::to_owned).to_vec());
    if let Some(current) = current
        && !levels.iter().any(|l| l == current)
    {
        levels.push(current.to_owned());
    }
    EffortChoices { levels, note }
}

/// Can `effort` stay with this model? Yes when nothing says otherwise.
pub fn offers(list: Option<&HarnessModels>, model: &str, effort: Option<&str>) -> bool {
    match (known(list, model), effort) {
        (Some(levels), Some(effort)) => levels.iter().any(|l| l == effort),
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use honeypot_core::models::ModelInfo;

    fn model(id: &str, efforts: Option<&[&str]>) -> ModelInfo {
        ModelInfo {
            id: id.into(),
            name: id.to_uppercase(),
            full_id: Some(format!("full-{id}")),
            efforts: efforts.map(|e| e.iter().map(|l| (*l).to_owned()).collect()),
        }
    }

    fn list() -> HarnessModels {
        HarnessModels {
            default: Some(model("big", Some(&["low", "xhigh"]))),
            models: vec![
                model("big", Some(&["low", "xhigh"])),
                model("mid", Some(&["medium", "custom", "low"])),
                model("tiny", Some(&[])),
                model("silent", None),
            ],
        }
    }

    fn levels(name: &str, current: Option<&str>) -> Vec<String> {
        effort_choices(Some(&list()), name, current).levels
    }

    #[test]
    fn the_levels_are_those_of_the_model() {
        assert_eq!(levels("", None), ["low", "xhigh"]);
        assert_eq!(levels(" mid ", None), ["medium", "custom", "low"]);
        assert_eq!(levels("full-big", None), ["low", "xhigh"]);
        assert_eq!(levels("silent", None), USUAL);
    }

    #[test]
    fn a_model_typed_by_hand_gets_every_level_of_the_harness_in_order() {
        assert_eq!(levels("new", None), ["low", "medium", "xhigh", "custom"]);
    }

    #[test]
    fn without_a_list_the_usual_levels_are_offered() {
        let choices = effort_choices(None, "any", Some("ultra"));
        assert_eq!(choices.levels, ["low", "medium", "high", "max", "ultra"]);
        assert_eq!(choices.note, None);
        assert!(offers(None, "any", Some("ultra")));
    }

    #[test]
    fn a_level_the_model_refuses_stays_visible_with_a_note() {
        let choices = effort_choices(Some(&list()), "big", Some("max"));
        assert_eq!(choices.levels, ["low", "xhigh", "max"]);
        assert_eq!(choices.note, Some(EffortNote::NotOffered));
        assert!(!offers(Some(&list()), "tiny", Some("low")));
        assert!(offers(Some(&list()), "tiny", None));
        let none = effort_choices(Some(&list()), "tiny", None);
        assert_eq!(none.levels, Vec::<String>::new());
        assert_eq!(none.note, Some(EffortNote::NoSetting));
    }

    #[test]
    fn every_ranked_level_has_a_name() {
        for (level, key) in RANKED {
            assert_eq!(effort_key(level), Some(key));
            assert_ne!(honeypot_i18n::tr(key), key, "{key}");
        }
        assert_eq!(effort_key("custom"), None);
    }
}
