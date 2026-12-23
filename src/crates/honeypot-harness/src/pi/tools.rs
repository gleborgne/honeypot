//! The tools of Pi, in the words of the permission policy.

use std::path::Path;

use serde_json::{Value, json};

/// The name and input of a call, as the policy knows them. A tool the policy does not know (an
/// extension of the person, for instance) keeps its name: the human is asked.
pub(super) fn translate(tool: &str, input: &Value) -> (String, Value) {
    let mut input = input.clone();
    if let Some(path) = input["path"].as_str() {
        input["path"] = json!(as_read_by_pi(path, std::env::home_dir().as_deref()));
    }
    let name = match tool {
        "bash" => "Bash",
        "powershell" => "PowerShell",
        "grep" => "Grep",
        "find" => "Glob",
        "ls" => "LS",
        "read" | "write" | "edit" => {
            if let Some(fields) = input.as_object_mut()
                && let Some(path) = fields.remove("path")
            {
                fields.insert("file_path".into(), path);
            }
            match tool {
                "read" => "Read",
                "write" => "Write",
                _ => edits(&mut input),
            }
        }
        other if other.starts_with("mcp__") => other,
        other => {
            let taken = other.contains(|c: char| c.is_ascii_uppercase());
            let name = if taken {
                format!("Pi: {other}")
            } else {
                other.to_owned()
            };
            return (name, input);
        }
    };
    (name.to_owned(), input)
}

/// The replacements of an edit, under the names the screens know. Returns the tool.
fn edits(input: &mut Value) -> &'static str {
    let Some(Value::Array(list)) = input.get("edits") else {
        return "Edit";
    };
    let list: Vec<Value> = list
        .iter()
        .map(|edit| json!({"old_string": edit["oldText"], "new_string": edit["newText"]}))
        .collect();
    if let [edit] = &list[..] {
        input["old_string"] = edit["old_string"].clone();
        input["new_string"] = edit["new_string"].clone();
        if let Some(fields) = input.as_object_mut() {
            fields.remove("edits");
        }
        "Edit"
    } else {
        input["edits"] = json!(list);
        "MultiEdit"
    }
}

/// The path Pi opens for the one the model wrote: it drops a leading `@`, reads any space as a
/// plain one, and knows `~`.
fn as_read_by_pi(path: &str, home: Option<&Path>) -> String {
    let plain = |c: char| if c.is_whitespace() { ' ' } else { c };
    let path: String = path.chars().map(plain).collect();
    let path = path.strip_prefix('@').unwrap_or(&path);
    let in_home = path
        .strip_prefix('~')
        .filter(|rest| rest.is_empty() || rest.starts_with(['/', '\\']));
    match (in_home, home) {
        (Some(rest), Some(home)) => {
            let rest = rest.trim_start_matches(['/', '\\']);
            home.join(rest).to_string_lossy().into_owned()
        }
        _ => path.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calls_get_the_names_of_the_policy() {
        assert_eq!(
            translate("read", &json!({"path": "@src/a.rs", "limit": 3})),
            ("Read".into(), json!({"file_path": "src/a.rs", "limit": 3}))
        );
        assert_eq!(
            translate("ls", &json!({"path": "src"})),
            ("LS".into(), json!({"path": "src"}))
        );
        assert_eq!(translate("bash", &json!({"command": "ls"})).0, "Bash");
        assert_eq!(translate("mcp__a__b", &json!({})).0, "mcp__a__b");
        assert_eq!(translate("subagent", &json!({})).0, "subagent");
        assert_eq!(translate("Read", &json!({})).0, "Pi: Read");
    }

    #[test]
    fn an_edit_shows_what_it_replaces() {
        let edit = json!({"oldText": "x", "newText": "y"});
        let new = json!({"old_string": "x", "new_string": "y"});
        assert_eq!(
            translate("edit", &json!({"path": "a", "edits": [edit]})),
            (
                "Edit".into(),
                json!({"file_path": "a", "old_string": "x", "new_string": "y"})
            )
        );
        assert_eq!(
            translate("edit", &json!({"path": "a", "edits": [edit, edit]})),
            (
                "MultiEdit".into(),
                json!({"file_path": "a", "edits": [new, new]})
            )
        );
    }

    #[test]
    fn a_path_is_the_one_pi_opens() {
        let home = std::env::temp_dir();
        let read = |path: &str| as_read_by_pi(path, Some(&home));
        assert_eq!(read("@~/.ssh/id"), home.join(".ssh/id").to_string_lossy());
        assert_eq!(read("a\u{202f}b"), "a b");
        assert_eq!(read("~a"), "~a");
        assert_eq!(read("src/a.rs"), "src/a.rs");
    }
}
