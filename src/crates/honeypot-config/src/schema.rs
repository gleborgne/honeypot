//! JSON schemas of the YAML files (spec §7).
//!
//! They are generated from the Rust types, so they cannot drift from the code.
//! The published files live in `src/schemas/`. To regenerate them:
//! `cargo run -p honeypot-cli -- schema --out schemas`

use schemars::schema_for;

use crate::model::{AgentDef, Orchestration, ProjectConfig};

/// `(file name, schema)` for each YAML file type.
pub fn all() -> Vec<(&'static str, serde_json::Value)> {
    vec![
        ("agent.schema.json", schema_for!(AgentDef).to_value()),
        (
            "orchestration.schema.json",
            schema_for!(Orchestration).to_value(),
        ),
        ("project.schema.json", schema_for!(ProjectConfig).to_value()),
    ]
}

/// Exact text written to disk (indented JSON + trailing newline).
pub fn render(schema: &serde_json::Value) -> String {
    let mut text = serde_json::to_string_pretty(schema).unwrap_or_default();
    text.push('\n');
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    /// The published schemas must follow the Rust types.
    #[test]
    fn published_schemas_are_up_to_date() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../schemas");
        for (name, schema) in all() {
            let on_disk = std::fs::read_to_string(dir.join(name)).unwrap_or_default();
            // Not the text: the order of the keys depends on what else is built (the app asks
            // `serde_json` to keep the order of insertion).
            assert!(
                serde_json::from_str(&on_disk).ok() == Some(serde_json::json!(schema)),
                "schemas/{name} is out of date. Run: cargo run -p honeypot-cli -- schema --out schemas"
            );
        }
    }
}
