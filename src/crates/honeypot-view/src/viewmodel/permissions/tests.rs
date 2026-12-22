use super::*;

#[test]
fn every_permission_profile_has_lines() {
    for profile in [
        PermissionProfile::ReadOnly,
        PermissionProfile::ReadPlusTools,
        PermissionProfile::WriteWorktree,
        PermissionProfile::WriteHome,
    ] {
        assert!(!permission_lines(profile).is_empty());
    }
}

#[test]
fn permission_facts_say_what_and_where() {
    let facts = permission_facts(
        "Bash",
        &serde_json::json!({ "command": " npm test " }),
        Some("C:/work/tree"),
    );
    assert_eq!(facts.categories, [PermissionCategory::RunCommands]);
    assert_eq!(facts.target.as_deref(), Some("npm test"));
    assert_eq!(facts.workdir.as_deref(), Some("C:/work/tree"));
    assert!(!facts.irreversible && !facts.outside);
    assert_eq!(facts.rules, ["run_commands: [\"npm test\"]"]);

    let push = permission_facts(
        "Bash",
        &serde_json::json!({ "command": "git -C x push origin && rm -rf dist" }),
        None,
    );
    assert_eq!(
        push.categories,
        [
            PermissionCategory::RunCommands,
            PermissionCategory::GitPush,
            PermissionCategory::DeleteFiles
        ]
    );
    assert!(push.irreversible);

    let argv = permission_facts(
        "shell",
        &serde_json::json!({ "command": ["bash", "-lc", "git push"] }),
        None,
    );
    assert_eq!(argv.target.as_deref(), Some("git push"));
    assert!(argv.categories.contains(&PermissionCategory::GitPush));

    let inside = permission_facts(
        "Edit",
        &serde_json::json!({ "file_path": "C:\\work\\tree\\src\\a.rs" }),
        Some("C:/work/tree"),
    );
    assert!(!inside.outside);
    let outside = permission_facts(
        "Write",
        &serde_json::json!({ "file_path": "C:/Users/me/.ssh/config" }),
        Some("C:/work/tree"),
    );
    assert!(outside.outside);
    assert!(permission_facts("Edit", &serde_json::json!({ "file_path": "../x" }), None).outside);

    let web = permission_facts(
        "WebFetch",
        &serde_json::json!({ "url": "https://example.org" }),
        None,
    );
    assert_eq!(web.categories, [PermissionCategory::Network]);
    assert_eq!(web.rules, ["network: [\"https://example.org\"]"]);

    let unknown = permission_facts("mystery", &serde_json::json!({}), None);
    assert!(unknown.categories.is_empty());
    assert_eq!(unknown.rules, ["tools: [mystery]"]);
}

/// The desktop sorts a request the same way as the engine, so the rule it shows is the one
/// "Always" saves.
#[test]
fn permission_facts_match_the_engine() {
    use honeypot_permissions::{categorize, learned_rules};
    let cases = [
        ("Bash", serde_json::json!({ "command": "npm test" })),
        (
            "Bash",
            serde_json::json!({ "command": "git push origin main" }),
        ),
        ("Bash", serde_json::json!({ "command": "rm -rf target" })),
        ("Bash", serde_json::json!({ "command": "git rm a.txt" })),
        (
            "shell",
            serde_json::json!({ "command": ["bash", "-c", "ls -la"] }),
        ),
        (
            "shell",
            serde_json::json!({ "command": ["cargo", "build"] }),
        ),
        ("Edit", serde_json::json!({ "file_path": "src/a.rs" })),
        ("WebSearch", serde_json::json!({ "query": "gpui" })),
        ("WebFetch", serde_json::json!({})),
        ("mystery", serde_json::json!({})),
    ];
    for (tool, input) in cases {
        let ours = permission_facts(tool, &input, None);
        let engine = categorize(tool, &input);
        let names: Vec<&str> = engine.iter().map(|t| t.category.name()).collect();
        let mine: Vec<&str> = ours.categories.iter().map(|c| c.name()).collect();
        assert_eq!(mine, names, "{tool} {input}");
        assert_eq!(
            ours.target,
            engine.first().and_then(|t| t.subject.clone()),
            "{tool} {input}"
        );
        assert_eq!(
            learned_rules(tool, &input).len(),
            ours.categories.len(),
            "{tool} {input}"
        );
    }
}
