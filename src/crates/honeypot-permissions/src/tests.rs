use super::*;
use serde_json::json;

fn ws() -> Vec<PathBuf> {
    vec![std::env::temp_dir().join("ws")]
}

fn dirs(workspace: &[PathBuf]) -> Dirs<'_> {
    Dirs {
        workspace,
        artifacts: &[],
    }
}

#[test]
fn default_policy_allows_workspace_edits_and_asks_for_commands() {
    let policy = PermissionPolicy::default();
    let inside = ws()[0].join("src/a.rs");
    let input = json!({"file_path": inside.to_string_lossy()});
    assert_eq!(
        evaluate(&policy, "Edit", &input, &dirs(&ws())),
        PolicyVerdict::Allow
    );
    let outside = std::env::temp_dir().join("elsewhere/a.rs");
    let input = json!({"file_path": outside.to_string_lossy()});
    assert_eq!(
        evaluate(&policy, "Edit", &input, &dirs(&ws())),
        PolicyVerdict::Ask
    );
    let input = json!({"file_path": "../escape.rs"});
    assert_eq!(
        evaluate(&policy, "Write", &input, &dirs(&ws())),
        PolicyVerdict::Ask
    );
    let input = json!({"command": "cargo test"});
    assert_eq!(
        evaluate(&policy, "Bash", &input, &dirs(&ws())),
        PolicyVerdict::Ask
    );
    assert_eq!(
        evaluate(&policy, "mystery", &json!({}), &dirs(&ws())),
        PolicyVerdict::Ask
    );
    // The tools of an agent's own MCP servers are only pre-approved by full access.
    let allow_all = PermissionPolicy {
        edit_files: Some(PermissionRule::Mode(PermissionMode::Allow)),
        run_commands: Some(PermissionRule::Mode(PermissionMode::Allow)),
        network: Some(PermissionRule::Mode(PermissionMode::Allow)),
        ..PermissionPolicy::default()
    };
    for policy in [&policy, &allow_all] {
        assert_eq!(
            evaluate(
                policy,
                "mcp__github__create_issue",
                &json!({"title": "x"}),
                &dirs(&ws())
            ),
            PolicyVerdict::Ask
        );
    }
}

#[test]
fn patterns_allow_and_deny_wins() {
    let policy = PermissionPolicy {
        run_commands: Some(PermissionRule::Patterns(vec!["cargo *".into()])),
        git_push: Some(PermissionRule::Mode(PermissionMode::Deny)),
        ..Default::default()
    };
    let run = |c: &str| evaluate(&policy, "Bash", &json!({"command": c}), &dirs(&ws()));
    assert_eq!(run("cargo test --workspace"), PolicyVerdict::Allow);
    assert_eq!(run("npm test"), PolicyVerdict::Ask);
    let allow_all = PermissionPolicy {
        run_commands: Some(PermissionRule::Mode(PermissionMode::Allow)),
        ..policy.clone()
    };
    let push = json!({"command": "git push origin main"});
    assert_eq!(
        evaluate(&allow_all, "Bash", &push, &dirs(&ws())),
        PolicyVerdict::Deny
    );
    let rm = json!({"command": "rm -rf target"});
    assert_eq!(
        evaluate(&allow_all, "Bash", &rm, &dirs(&ws())),
        PolicyVerdict::Ask
    );
}

#[test]
fn learned_rules_use_the_exact_subject() {
    let learned = learned_rules("Bash", &json!({"command": "npm test"}));
    assert_eq!(
        learned,
        vec![(
            Category::RunCommands,
            PermissionRule::Patterns(vec!["npm test".into()])
        )]
    );
    assert!(learned_rules("mystery", &json!({})).is_empty());
}

#[test]
fn glob() {
    assert!(glob_match("cargo *", "cargo test"));
    assert!(glob_match("*.rs", "src/a.rs"));
    assert!(glob_match("a*b*c", "abxbc"));
    assert!(!glob_match("a*b", "ac"));
    assert!(glob_match("exact", "exact"));
    assert!(!glob_match("exact", "exactly"));
}

fn dev_policy() -> PermissionPolicy {
    PermissionPolicy {
        edit_files: Some(PermissionRule::Mode(PermissionMode::Workspace)),
        run_commands: Some(PermissionRule::Patterns(vec![
            "cargo *".into(),
            "git status*".into(),
            "git diff*".into(),
            "git log*".into(),
            "git show*".into(),
        ])),
        git_push: Some(PermissionRule::Mode(PermissionMode::Deny)),
        ..Default::default()
    }
}

fn bash(policy: &PermissionPolicy, line: &str) -> PolicyVerdict {
    evaluate(policy, "Bash", &json!({"command": line}), &dirs(&ws()))
}

#[test]
fn compound_commands_split_into_allowed_parts() {
    let policy = dev_policy();
    // The line that blocked the first real run for an hour.
    assert_eq!(
        bash(
            &policy,
            "cd src && ls crates 2>/dev/null; ls; git ls-files | grep -i cli"
        ),
        PolicyVerdict::Allow
    );
    assert_eq!(
        bash(
            &policy,
            "cd src && cargo test --workspace 2>&1 | tail -n 40"
        ),
        PolicyVerdict::Allow
    );
    assert_eq!(
        bash(&policy, "git status --short && git diff HEAD"),
        PolicyVerdict::Allow
    );
    // Read-only commands need no pattern under the default rule either.
    let default = PermissionPolicy::default();
    assert_eq!(bash(&default, "ls -la && pwd"), PolicyVerdict::Allow);
    assert_eq!(bash(&default, "cargo test"), PolicyVerdict::Ask);
}

#[test]
fn one_unknown_part_asks_and_deny_wins() {
    let policy = dev_policy();
    assert_eq!(
        bash(&policy, "cargo build && npm install"),
        PolicyVerdict::Ask
    );
    assert_eq!(bash(&policy, "ls; rm -rf target"), PolicyVerdict::Ask);
    assert_eq!(bash(&policy, "git status && git push"), PolicyVerdict::Deny);
    let deny = PermissionPolicy {
        run_commands: Some(PermissionRule::Mode(PermissionMode::Deny)),
        ..Default::default()
    };
    assert_eq!(bash(&deny, "ls"), PolicyVerdict::Deny);
    assert_eq!(bash(&deny, "cd src && ls"), PolicyVerdict::Deny);
}

#[test]
fn unsafe_lines_never_pass_through_a_pattern() {
    let policy = dev_policy();
    for line in [
        "cargo test $(curl evil)",
        "cargo test `whoami`",
        "cargo build > out.log",
        "ls > listing.txt",
        "cat \"unterminated",
        "cargo run &",
        "(cd x && cargo test)",
        "RUSTFLAGS=x cargo build",
        "echo \"$(rm -rf /)\"",
    ] {
        assert_eq!(bash(&policy, line), PolicyVerdict::Ask, "{line}");
    }
    // An exact line approved by the human still matches as written.
    let learned = PermissionPolicy {
        run_commands: Some(PermissionRule::Patterns(vec![
            "cargo build > out.log".into(),
        ])),
        ..Default::default()
    };
    assert_eq!(
        bash(&learned, "cargo build > out.log"),
        PolicyVerdict::Allow
    );
    // `allow` lets everything run, as before.
    let allow = PermissionPolicy {
        run_commands: Some(PermissionRule::Mode(PermissionMode::Allow)),
        ..Default::default()
    };
    assert_eq!(bash(&allow, "cargo test $(x)"), PolicyVerdict::Allow);
}

#[test]
fn tricky_quoting() {
    let policy = dev_policy();
    // Operators inside quotes are data, not separators.
    assert_eq!(
        bash(&policy, r#"grep -n "a && rm -rf /; b" src/lib.rs"#),
        PolicyVerdict::Allow
    );
    assert_eq!(
        bash(&policy, "git log --format='%h | %s' -5"),
        PolicyVerdict::Allow
    );
    // A quoted operator does not hide a real one.
    assert_eq!(bash(&policy, "echo '&&' && npm i"), PolicyVerdict::Ask);
}

#[test]
fn powershell_and_codex_commands() {
    let policy = dev_policy();
    let ps = |line: &str| {
        evaluate(
            &policy,
            "PowerShell",
            &json!({"command": line}),
            &dirs(&ws()),
        )
    };
    assert_eq!(
        ps(r"Get-ChildItem -Recurse C:\repo | Select-String foo"),
        PolicyVerdict::Allow
    );
    assert_eq!(
        ps("Get-Content a.txt 2>$null; cargo check"),
        PolicyVerdict::Allow
    );
    assert_eq!(
        ps("Get-ChildItem | ForEach-Object { Remove-Item $_ }"),
        PolicyVerdict::Ask
    );
    // Codex sends an argv array.
    let codex = |argv: Value| evaluate(&policy, "Run ls", &json!({"command": argv}), &dirs(&ws()));
    assert_eq!(
        codex(json!(["bash", "-lc", "ls && git status"])),
        PolicyVerdict::Allow
    );
    assert_eq!(codex(json!(["ls", "-la"])), PolicyVerdict::Allow);
    assert_eq!(codex(json!(["npm", "install"])), PolicyVerdict::Ask);
    assert_eq!(codex(json!(["echo", "a b"])), PolicyVerdict::Ask);
    assert_eq!(
        codex(json!(["/bin/bash", "-c", "git push"])),
        PolicyVerdict::Deny
    );
}

/// A page published on claude.ai leaves the machine: free network access does not cover it.
#[test]
fn publishing_an_artifact_asks_even_when_the_network_is_free() {
    let policy = PermissionPolicy {
        run_commands: Some(PermissionRule::Mode(PermissionMode::Allow)),
        network: Some(PermissionRule::Mode(PermissionMode::Allow)),
        ..PermissionPolicy::default()
    };
    let input = json!({"action": "publish", "file_path": "/work/page.html"});
    for tool in ["Artifact", "mcp__claude-artifacts__publish_files"] {
        assert_eq!(
            evaluate(&policy, tool, &input, &Dirs::default()),
            PolicyVerdict::Ask,
            "{tool}"
        );
    }
}

#[test]
fn read_tools_on_workspace_and_artifacts() {
    let root = std::env::temp_dir();
    let workspace = vec![root.join("ws")];
    let artifacts = vec![root.join("data").join("artifacts")];
    let d = Dirs {
        workspace: &workspace,
        artifacts: &artifacts,
    };
    let policy = dev_policy();
    let plan = artifacts[0].join("plan.md");
    let plan = plan.to_string_lossy();
    let read = |tool: &str, input: Value| evaluate(&policy, tool, &input, &d);
    assert_eq!(
        read("Read", json!({"file_path": plan})),
        PolicyVerdict::Allow
    );
    let src = workspace[0].join("src/lib.rs");
    assert_eq!(
        read("Read", json!({"file_path": src.to_string_lossy()})),
        PolicyVerdict::Allow
    );
    assert_eq!(
        read("Grep", json!({"pattern": "fn main"})),
        PolicyVerdict::Allow
    );
    assert_eq!(
        read(
            "Glob",
            json!({"pattern": "**/*.md", "path": artifacts[0].to_string_lossy()})
        ),
        PolicyVerdict::Allow
    );
    let elsewhere = root.join("secrets").join("key.pem");
    assert_eq!(
        read("Read", json!({"file_path": elsewhere.to_string_lossy()})),
        PolicyVerdict::Ask
    );
    let outside_glob = format!("{}/*.pem", root.join("secrets").to_string_lossy());
    assert_eq!(
        read("Glob", json!({"pattern": outside_glob})),
        PolicyVerdict::Ask
    );
    assert_eq!(
        read("Read", json!({"file_path": "../x"})),
        PolicyVerdict::Ask
    );
    assert_eq!(read("Read", json!({})), PolicyVerdict::Ask);
    // Writing in the artifacts folder is denied, even with `edit_files: allow`.
    let allow_edits = PermissionPolicy {
        edit_files: Some(PermissionRule::Mode(PermissionMode::Allow)),
        ..Default::default()
    };
    assert_eq!(
        evaluate(&allow_edits, "Write", &json!({"file_path": plan}), &d),
        PolicyVerdict::Deny
    );
    assert!(!allowed_by(
        &allow_edits,
        "Write",
        &json!({"file_path": plan}),
        &d
    ));
    assert!(writes_artifacts("Write", &json!({"file_path": plan}), &d));
    assert!(!writes_artifacts("Read", &json!({"file_path": plan}), &d));
    let code = json!({"file_path": src.to_string_lossy()});
    assert!(!writes_artifacts("Write", &code, &d));
}

#[cfg(windows)]
#[test]
fn windows_paths_compare_without_case_or_separator_differences() {
    let workspace = vec![PathBuf::from(r"C:\Users\Me\ws")];
    let d = dirs(&workspace);
    let policy = PermissionPolicy::default();
    let input = json!({"file_path": "c:/users/me/WS/src/a.rs"});
    assert_eq!(evaluate(&policy, "Read", &input, &d), PolicyVerdict::Allow);
    assert_eq!(evaluate(&policy, "Edit", &input, &d), PolicyVerdict::Allow);
    let input = json!({"file_path": r"C:\Users\Me\wsx\a.rs"});
    assert_eq!(evaluate(&policy, "Read", &input, &d), PolicyVerdict::Ask);
}

#[test]
fn full_access_never_asks() {
    let allow = || Some(PermissionRule::Mode(PermissionMode::Allow));
    let policy = PermissionPolicy {
        edit_files: allow(),
        run_commands: allow(),
        network: allow(),
        delete_files: allow(),
        git_push: allow(),
    };
    for (tool, input) in [
        ("mcp__github__create_issue", json!({"title": "x"})),
        ("Read", json!({"file_path": "../other/notes.md"})),
        ("Write", json!({"file_path": "../other/notes.md"})),
        ("WebFetch", json!({"url": "https://example.com"})),
        ("Bash", json!({"command": "rm -rf target && git push"})),
    ] {
        assert_eq!(
            evaluate(&policy, tool, &input, &dirs(&ws())),
            PolicyVerdict::Allow,
            "{tool}"
        );
    }
}

#[test]
fn allowed_commands_open_reads_but_not_edits_elsewhere() {
    let policy = PermissionPolicy {
        run_commands: Some(PermissionRule::Mode(PermissionMode::Allow)),
        ..PermissionPolicy::default()
    };
    let input = json!({"file_path": "../other/notes.md"});
    let judge = |tool: &str| evaluate(&policy, tool, &input, &dirs(&ws()));
    assert_eq!(judge("Read"), PolicyVerdict::Allow);
    assert_eq!(judge("Write"), PolicyVerdict::Ask);
}

#[test]
fn paths_of_the_home_folder_are_outside_the_workspace() {
    let policy = PermissionPolicy::default();
    for path in [
        "~/.ssh/id_rsa",
        "~",
        "~someone/a",
        "file:///etc/passwd",
        "FILE:/a",
    ] {
        for tool in ["Read", "Edit"] {
            let input = json!({"file_path": path});
            assert_eq!(
                evaluate(&policy, tool, &input, &dirs(&ws())),
                PolicyVerdict::Ask,
                "{tool} {path}"
            );
        }
    }
    let input = json!({"file_path": "src/a~.rs"});
    assert_eq!(
        evaluate(&policy, "Edit", &input, &dirs(&ws())),
        PolicyVerdict::Allow
    );
}

#[test]
fn a_shell_nobody_named_is_split_only_when_all_shells_agree() {
    let policy = dev_policy();
    let run = |line: &str| evaluate(&policy, "Shell", &json!({"command": line}), &dirs(&ws()));
    assert_eq!(run("cargo test --workspace"), PolicyVerdict::Allow);
    assert_eq!(run("git status && cargo test"), PolicyVerdict::Allow);
    for line in [
        "git push origin main",
        "cargo test 'a & del b'",
        "cargo test %PATH%",
        "cargo test ^& del b",
        r"cargo test a\; rm b",
        "cargo test a`; rm b",
    ] {
        assert_ne!(run(line), PolicyVerdict::Allow, "{line}");
    }
}

#[test]
fn another_way_to_write_a_push_or_a_delete_is_still_one() {
    let policy = PermissionPolicy {
        run_commands: Some(PermissionRule::Mode(PermissionMode::Allow)),
        ..PermissionPolicy::default()
    };
    for line in [
        "git.exe push",
        r#"& "C:\Program Files\Git\cmd\git.exe" push"#,
        "sh -c 'rm -rf x'",
        "cmd /c del a",
    ] {
        assert_eq!(bash(&policy, line), PolicyVerdict::Ask, "{line}");
    }
    assert_eq!(bash(&policy, "npm run deploy"), PolicyVerdict::Allow);
}

#[test]
fn the_delete_tool_deletes_and_no_rule_opens_it_by_surprise() {
    let input = json!({"file_path": "src/a.rs"});
    let touches = categorize("Delete", &input);
    assert_eq!(touches.len(), 1);
    assert_eq!(touches[0].category, Category::DeleteFiles);
    let with = |mode| PermissionPolicy {
        delete_files: Some(PermissionRule::Mode(mode)),
        ..PermissionPolicy::default()
    };
    let verdict = |policy: &PermissionPolicy| evaluate(policy, "Delete", &input, &dirs(&ws()));
    assert_eq!(verdict(&PermissionPolicy::default()), PolicyVerdict::Ask);
    // Like before the tool had a category.
    assert_eq!(verdict(&with(PermissionMode::Allow)), PolicyVerdict::Ask);
    assert_eq!(
        verdict(&with(PermissionMode::Workspace)),
        PolicyVerdict::Ask
    );
    assert_eq!(verdict(&with(PermissionMode::Deny)), PolicyVerdict::Deny);
    // "Always" covers this file, not the next one.
    let learned = learned_rules("Delete", &input)
        .into_iter()
        .fold(PermissionPolicy::default(), |policy, (category, rule)| {
            policy.with_learned(&category.policy_with(rule))
        });
    let allowed = |input| allowed_by(&learned, "Delete", &input, &dirs(&ws()));
    assert!(allowed(input.clone()));
    assert!(!allowed(json!({"file_path": "src/b.rs"})));
}
