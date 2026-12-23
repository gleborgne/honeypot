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
    assert_eq!(facts.always, Always::These(vec!["npm test".into()]));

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
    assert_eq!(
        web.always,
        Always::These(vec!["https://example.org".into()])
    );
    let web = permission_facts("WebFetch", &serde_json::json!({}), None);
    assert_eq!(web.always, Always::Kind(PermissionCategory::Network));

    let unknown = permission_facts("mystery", &serde_json::json!({}), None);
    assert!(unknown.categories.is_empty());
    assert_eq!(unknown.always, Always::Tool("mystery".into()));
}

#[test]
fn a_file_elsewhere_offers_its_folders() {
    let sep = std::path::MAIN_SEPARATOR_STR;
    let root = if cfg!(windows) { "C:" } else { "" };
    let at = |path: &str| format!("{root}{}", path.replace('/', sep));
    let edit = |path: &str| {
        permission_facts(
            "Edit",
            &serde_json::json!({ "file_path": at(path) }),
            Some(&at("/srv/tree")),
        )
    };
    let facts = edit("/srv/other/a/x.py");
    assert_eq!(facts.folders, [at("/srv/other/a"), at("/srv/other")]);
    assert!(folder_label(&facts.folders[1]).contains("other"));
    assert_eq!(facts.always_in(None), facts.always);
    assert_eq!(
        facts.always_in(Some(&facts.folders[1])),
        Always::These(vec![at("/srv/other/*")])
    );
    assert!(edit("/srv/tree/src/x.py").folders.is_empty());
}

fn bash(line: &str) -> PermissionFacts {
    permission_facts("Bash", &serde_json::json!({ "command": line }), None)
}

fn shown(facts: &PermissionFacts) -> (Vec<&str>, usize) {
    let (steps, hidden) = folded_steps(&facts.steps);
    (steps.iter().map(|s| s.text.as_str()).collect(), hidden)
}

#[test]
fn the_card_puts_forward_what_needs_the_permission() {
    let facts = bash("cd /repo; ls src; cat a.txt | head -5; npm test 2>&1 | tail -20; git status");
    assert_eq!(shown(&facts), (vec!["cd /repo", "npm test 2>&1"], 5));
    assert_eq!(facts.always, Always::These(vec!["npm test".into()]));

    // What a pipe feeds to a command is part of what that command does.
    let facts = bash("cd a; ls; echo hi; pwd; cat list | sort | xargs touch; cd b");
    assert_eq!(
        shown(&facts),
        (vec!["cd a", "cat list", "| sort", "| xargs touch"], 4)
    );
    assert_eq!(facts.always, Always::WholeLine);

    // One line more costs less than saying it is hidden.
    assert_eq!(shown(&bash("ls; npm test")), (vec!["ls", "npm test"], 0));
    // Nothing stands out: everything is shown.
    assert_eq!(shown(&bash("ls; pwd; ls a")).1, 0);
}

#[test]
fn a_line_that_cannot_be_read_is_shown_as_it_is() {
    let facts = bash("npm test > out.txt && ls");
    assert!(facts.steps.is_empty());
    assert_eq!(facts.target.as_deref(), Some("npm test > out.txt && ls"));
    assert_eq!(facts.always, Always::WholeLine);
}

#[test]
fn long_commands_are_clipped() {
    assert_eq!(clipped("npm test"), None);
    assert_eq!(clipped("a\nb\n"), None);
    assert_eq!(
        clipped("1\n2\n3\n4\n5\n6\n7").as_deref(),
        Some("1\n2\n3\n4\n5\n6…")
    );
    assert_eq!(clipped(&"é".repeat(400)).unwrap().chars().count(), 361);
}
