//! A launch the service refuses because steps of the recipe could never succeed (spec §7).

use honeypot_i18n::translate;
use serde_json::{Map, Value};

use crate::launch_preview::LaunchProblem;

/// Every step that would fail, in the order of the recipe.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CannotFinish {
    pub problems: Vec<LaunchProblem>,
}

impl CannotFinish {
    /// Reads the fields that come with the code `cannot_finish`.
    pub(crate) fn read(code: &str, mut more: Map<String, Value>) -> Option<Self> {
        if code != "cannot_finish" {
            return None;
        }
        let problems = more
            .remove("problems")
            .and_then(|list| serde_json::from_value::<Vec<LaunchProblem>>(list).ok())
            .filter(|list| !list.is_empty());
        Some(Self {
            // An older service names the first one only.
            problems: problems.unwrap_or_else(|| {
                serde_json::from_value(Value::Object(more))
                    .into_iter()
                    .collect()
            }),
        })
    }

    pub fn text(&self) -> String {
        let [problem] = self.problems.as_slice() else {
            return self.list();
        };
        let key = format!("ui.cannot_finish.{}", problem.missing);
        let args = [
            ("step", problem.step.clone()),
            ("repo", problem.repo.clone()),
            ("name", problem.name.clone()),
        ];
        let text = translate(&key, &args);
        // A reason this app does not know (a newer service).
        if text == key {
            return translate("api.error.cannot_finish", &[]);
        }
        text
    }

    /// Several steps: one line each, under a sentence that says nothing started.
    fn list(&self) -> String {
        if self.problems.is_empty() {
            return translate("api.error.cannot_finish", &[]);
        }
        let lines = self.problems.iter().map(|p| {
            let key = if p.repo.is_empty() {
                "ui.cannot_finish.line"
            } else {
                "ui.cannot_finish.line_in"
            };
            let args = [
                ("step", p.step.clone()),
                ("repo", p.repo.clone()),
                ("reason", p.reason()),
            ];
            translate(key, &args)
        });
        std::iter::once(translate("ui.cannot_finish.several", &[]))
            .chain(lines)
            .collect::<Vec<_>>()
            .join("\n")
    }
}
