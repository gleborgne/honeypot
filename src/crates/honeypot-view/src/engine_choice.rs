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

/// A model offered in the picker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelLine {
    pub harness: String,
    pub id: String,
    pub name: String,
    /// In use now.
    pub on: bool,
}

/// What runs now, or what a form has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Current<'a> {
    pub harness: &'a str,
    /// Empty: the default of the harness.
    pub model: &'a str,
}

/// The models of the picker: those of the harness `shown`, or with a search those of every harness
/// that fit it, best first. A model in use that its harness does not list comes first.
pub fn model_lines(
    lists: &[(&str, Option<&HarnessModels>)],
    shown: &str,
    current: Current<'_>,
    query: &str,
) -> Vec<ModelLine> {
    let query = query.trim().to_lowercase();
    let mut found: Vec<(u8, ModelLine)> = Vec::new();
    for (harness, list) in lists {
        if query.is_empty() && *harness != shown {
            continue;
        }
        let line = |id: &str, name: &str, on: bool| ModelLine {
            harness: (*harness).to_owned(),
            id: id.to_owned(),
            name: name.to_owned(),
            on,
        };
        let here = *harness == current.harness && !current.model.is_empty();
        let known = list.and_then(|list| list.find(current.model));
        let other = (here && known.is_none()).then(|| line(current.model, current.model, true));
        let models = list.iter().flat_map(|list| &list.models);
        let listed =
            models.map(|m| line(&m.id, &m.name, here && known.is_some_and(|k| k.id == m.id)));
        let ranked = other
            .into_iter()
            .chain(listed)
            .filter_map(|line| Some((rank_of(&line, &query)?, line)));
        found.extend(ranked);
    }
    found.sort_by_key(|(rank, _)| *rank);
    found.into_iter().map(|(_, line)| line).collect()
}

fn rank_of(line: &ModelLine, query: &str) -> Option<u8> {
    let words = [line.id.to_lowercase(), line.name.to_lowercase()];
    let any = |fits: &dyn Fn(&str) -> bool| words.iter().any(|word| fits(word));
    if query.is_empty() || any(&|word| word == query) {
        Some(0)
    } else if any(&|word| word.starts_with(query)) {
        Some(1)
    } else {
        any(&|word| word.contains(query)).then_some(2)
    }
}

/// The search as the name of a model that no list has: a harness takes names it does not list.
pub fn typed_model(lines: &[ModelLine], query: &str) -> Option<String> {
    let query = query.trim();
    let listed = |line: &ModelLine| line.id == query || line.name.eq_ignore_ascii_case(query);
    let one_name = !query.is_empty() && !query.contains(char::is_whitespace);
    (one_name && !lines.iter().any(listed)).then(|| query.to_owned())
}

/// The name of a model as its harness writes it, else the one we were given.
pub fn model_title(list: Option<&HarnessModels>, model: &str) -> String {
    let known = list.and_then(|list| list.find(model));
    known.map_or_else(
        || crate::thread::session::model_name(model),
        |model| model.name.clone(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(shown: &str, model: &str, query: &str) -> Vec<(String, String, bool)> {
        let other = HarnessModels {
            default: None,
            models: vec![model_of("bigger")],
        };
        let own = list();
        let lists = [("a", Some(&own)), ("b", Some(&other)), ("c", None)];
        let current = Current {
            harness: "a",
            model,
        };
        let lines = model_lines(&lists, shown, current, query);
        lines.into_iter().map(|l| (l.harness, l.id, l.on)).collect()
    }

    fn model_of(id: &str) -> ModelInfo {
        model(id, None)
    }

    fn line(harness: &str, id: &str, on: bool) -> (String, String, bool) {
        (harness.into(), id.into(), on)
    }

    #[test]
    fn the_picker_shows_one_harness_then_searches_them_all() {
        let shown = lines("a", "full-mid", "");
        assert_eq!(shown.len(), 4);
        assert_eq!(shown[1], line("a", "mid", true));
        assert_eq!(lines("b", "mid", ""), [line("b", "bigger", false)]);
        assert_eq!(
            lines("b", "mid", " BIG "),
            [line("a", "big", false), line("b", "bigger", false)]
        );
        assert!(lines("c", "mid", "").is_empty());
    }

    #[test]
    fn a_model_no_list_has_can_be_used_and_stays_visible() {
        assert_eq!(lines("a", "mine", "")[0], line("a", "mine", true));
        assert_eq!(lines("c", "", "").len(), 0);
        let own = list();
        let current = Current {
            harness: "a",
            model: "",
        };
        let typed = |query: &str| {
            let lines = model_lines(&[("a", Some(&own))], "a", current, query);
            typed_model(&lines, query)
        };
        assert_eq!(typed(" new-one ").as_deref(), Some("new-one"));
        assert_eq!(typed("bi").as_deref(), Some("bi"));
        assert_eq!(typed("big"), None);
        assert_eq!(typed("two words"), None);
        assert_eq!(typed(""), None);
    }

    #[test]
    fn a_model_is_named_as_its_harness_does() {
        assert_eq!(model_title(Some(&list()), "full-big"), "BIG");
        assert_eq!(model_title(None, "claude-opus-5-6"), "Claude Opus 5.6");
    }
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
