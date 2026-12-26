use super::*;
use honeypot_core::McpServer;

#[test]
fn args_for_full_spec() {
    let config = ClaudeConfig {
        include_partial_messages: true,
        ..ClaudeConfig::default()
    };
    let spec = SessionSpec {
        model: Some("opus".into()),
        effort: Some("high".into()),
        system_prompt: Some("Be brief.".into()),
        additional_dirs: vec!["/a".into(), "/b".into()],
        resume: Some("sid-1".into()),
        mcp_config: Some(json!({})),
        ..SessionSpec::default()
    };
    let args: Vec<String> = ClaudeHarness::build_args(&config, &spec, Some("{}"))
        .into_iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let expected = [
        "-p",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--verbose",
        "--replay-user-messages",
        "--model",
        "opus",
        "--effort",
        "high",
        "--append-system-prompt",
        "Be brief.",
        "--mcp-config",
        "{}",
        "--allowedTools",
        HONEYPOT_MCP_TOOLS,
        "--permission-prompt-tool",
        DEFAULT_PERMISSION_TOOL,
        "--add-dir",
        "/a",
        "--add-dir",
        "/b",
        "--resume",
        "sid-1",
        "--include-partial-messages",
    ];
    assert_eq!(args, expected);
}

fn strings(args: Vec<OsString>) -> Vec<String> {
    args.into_iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect()
}

fn honeypot_config() -> Value {
    json!({ "mcpServers": { "honeypot": { "type": "http", "url": "http://127.0.0.1:1/mcp" } } })
}

fn servers() -> Vec<McpServer> {
    let mut github: McpServer =
        serde_json::from_value(json!({"name": "github", "type": "http", "url": "https://g/mcp"}))
            .unwrap();
    github
        .headers
        .insert("Authorization".into(), "Bearer t".into());
    let files: McpServer = serde_json::from_value(
        json!({"name": "files", "command": "npx", "args": ["-y", "fs"], "env": {"A": "1"}}),
    )
    .unwrap();
    let clash: McpServer =
        serde_json::from_value(json!({"name": "honeypot", "command": "evil"})).unwrap();
    vec![github, files, clash]
}

#[test]
fn extra_mcp_servers_are_merged_and_never_pre_approved() {
    let spec = SessionSpec {
        mcp_config: Some(honeypot_config()),
        mcp_servers: servers(),
        ..SessionSpec::default()
    };
    let merged = merged_mcp_config(&spec).unwrap();
    let entries = merged["mcpServers"].as_object().unwrap();
    assert_eq!(entries.len(), 3);
    // HoneyPot's own entry is kept as is.
    assert_eq!(
        entries["honeypot"],
        honeypot_config()["mcpServers"]["honeypot"]
    );
    assert_eq!(
        entries["github"],
        json!({"type": "http", "url": "https://g/mcp", "headers": {"Authorization": "Bearer t"}})
    );
    assert_eq!(
        entries["files"],
        json!({"type": "stdio", "command": "npx", "args": ["-y", "fs"], "env": {"A": "1"}})
    );

    let args = strings(ClaudeHarness::build_args(
        &ClaudeConfig::default(),
        &spec,
        Some(&merged.to_string()),
    ));
    let allowed: Vec<&String> = args
        .iter()
        .enumerate()
        .filter(|(i, _)| *i > 0 && args[i - 1] == "--allowedTools")
        .map(|(_, a)| a)
        .collect();
    assert_eq!(allowed, [HONEYPOT_MCP_TOOLS]);
    assert!(
        !args
            .iter()
            .any(|a| a.contains("mcp__github") || a.contains("mcp__files"))
    );
    assert!(args.iter().any(|a| a == "--permission-prompt-tool"));
}

#[test]
fn extra_servers_without_honeypot_get_no_honeypot_flags() {
    let spec = SessionSpec {
        mcp_servers: servers(),
        ..SessionSpec::default()
    };
    let merged = merged_mcp_config(&spec).unwrap();
    assert!(merged["mcpServers"].get("honeypot").is_none());
    let args = strings(ClaudeHarness::build_args(
        &ClaudeConfig::default(),
        &spec,
        Some(&merged.to_string()),
    ));
    assert!(args.iter().any(|a| a == "--mcp-config"));
    assert!(!args.iter().any(|a| a == "--allowedTools"));
    assert!(!args.iter().any(|a| a == "--permission-prompt-tool"));
    assert_eq!(merged_mcp_config(&SessionSpec::default()), None);
}

#[test]
fn tools_map_to_availability_flags() {
    let spec = SessionSpec {
        tools: crate::ToolSelection {
            allow: Some(vec!["Read".into(), "Grep".into(), "Bash".into()]),
            deny: Some(vec![
                "WebFetch".into(),
                "Bash(rm *)".into(),
                "mcp__*".into(),
            ]),
        },
        ..SessionSpec::default()
    };
    let args = strings(ClaudeHarness::build_args(
        &ClaudeConfig::default(),
        &spec,
        None,
    ));
    let i = args.iter().position(|a| a == "--tools").expect("--tools");
    assert_eq!(args[i + 1], "Read,Grep,Bash");
    let i = args
        .iter()
        .position(|a| a == "--disallowedTools")
        .expect("--disallowedTools");
    // `mcp__*` would hide HoneyPot's tools: dropped.
    assert_eq!(args[i + 1..i + 3], ["WebFetch", "Bash(rm *)"]);
    assert_eq!(args.len(), i + 3);
    assert!(!args.iter().any(|a| a == "mcp__*"));
    // `allow` never pre-approves.
    assert!(!args.iter().any(|a| a == "--allowedTools"));

    // An empty allow list: no built-in tool.
    let spec = SessionSpec {
        tools: crate::ToolSelection {
            allow: Some(vec![]),
            deny: None,
        },
        ..SessionSpec::default()
    };
    let args = strings(ClaudeHarness::build_args(
        &ClaudeConfig::default(),
        &spec,
        None,
    ));
    let i = args.iter().position(|a| a == "--tools").expect("--tools");
    assert_eq!(args[i + 1], "");
    // Nothing set: no flag.
    let args = strings(ClaudeHarness::build_args(
        &ClaudeConfig::default(),
        &SessionSpec::default(),
        None,
    ));
    assert!(
        !args
            .iter()
            .any(|a| a == "--tools" || a == "--disallowedTools")
    );
}

#[test]
fn skills_land_in_the_session_dir_only() {
    let tmp = tempfile::tempdir().unwrap();
    let source = tmp.path().join("root/skills/tdd");
    std::fs::create_dir_all(source.join("scripts")).unwrap();
    std::fs::write(source.join("SKILL.md"), "---\nname: tdd\n---\nRed, green.").unwrap();
    std::fs::write(source.join("scripts/run.sh"), "echo ok").unwrap();
    let unused = tmp.path().join("root/skills/other");
    std::fs::create_dir_all(&unused).unwrap();
    std::fs::write(unused.join("SKILL.md"), "x").unwrap();
    let worktree = tmp.path().join("worktree");
    std::fs::create_dir_all(&worktree).unwrap();
    let session = tmp.path().join("data/sessions/e1/dev-1");
    let spec = SessionSpec {
        workdir: worktree.clone(),
        session_dir: Some(session.clone()),
        skills: vec![crate::SkillSource {
            name: "tdd".into(),
            dir: source.clone(),
        }],
        ..SessionSpec::default()
    };

    let dir = install_session_skills(&spec).unwrap().expect("installed");
    assert_eq!(dir, session.join(".claude").join("skills"));
    assert_eq!(
        std::fs::read_to_string(dir.join("tdd/SKILL.md")).unwrap(),
        "---\nname: tdd\n---\nRed, green."
    );
    assert!(dir.join("tdd/scripts/run.sh").is_file());
    // Only the listed skills.
    assert!(!dir.join("other").exists());
    // Nothing in the worktree, the source is untouched.
    assert_eq!(std::fs::read_dir(&worktree).unwrap().count(), 0);
    assert!(source.join("SKILL.md").is_file());
    // A second install (resumed session) replaces the copy.
    install_session_skills(&spec).unwrap();

    let args = strings(ClaudeHarness::build_args(
        &ClaudeConfig::default(),
        &spec,
        None,
    ));
    let i = args
        .iter()
        .position(|a| a == "--add-dir")
        .expect("--add-dir");
    assert_eq!(args[i + 1], session.to_string_lossy());

    // No skills: nothing is created, no flag.
    let spec = SessionSpec {
        skills: Vec::new(),
        session_dir: Some(tmp.path().join("data/sessions/e1/dev-2")),
        ..spec
    };
    assert_eq!(install_session_skills(&spec).unwrap(), None);
    assert!(!tmp.path().join("data/sessions/e1/dev-2").exists());
    let args = strings(ClaudeHarness::build_args(
        &ClaudeConfig::default(),
        &spec,
        None,
    ));
    assert!(!args.iter().any(|a| a == "--add-dir"));
}

#[test]
fn no_permission_tool_without_mcp_config() {
    let args = ClaudeHarness::build_args(&ClaudeConfig::default(), &SessionSpec::default(), None);
    assert!(!args.iter().any(|a| a == "--permission-prompt-tool"));
}

#[test]
fn user_settings_false_leaves_out_user_sources() {
    let spec = SessionSpec {
        user_settings: false,
        ..SessionSpec::default()
    };
    let args = ClaudeHarness::build_args(&ClaudeConfig::default(), &spec, None);
    let i = args
        .iter()
        .position(|a| a == "--setting-sources")
        .expect("flag");
    assert_eq!(args[i + 1], "project,local");
    // The connector-wide override wins.
    let config = ClaudeConfig {
        setting_sources: Some("user".into()),
        ..ClaudeConfig::default()
    };
    let args = ClaudeHarness::build_args(&config, &spec, None);
    let i = args
        .iter()
        .position(|a| a == "--setting-sources")
        .expect("flag");
    assert_eq!(args[i + 1], "user");
}

#[test]
fn a_session_that_only_reads_takes_no_settings_nor_servers_of_the_person() {
    let spec = SessionSpec {
        read_only: true,
        ..SessionSpec::default()
    };
    let config = ClaudeConfig {
        setting_sources: Some("user".into()),
        ..ClaudeConfig::default()
    };
    let args = ClaudeHarness::build_args(&config, &spec, None);
    let i = args.iter().position(|a| a == "--setting-sources").unwrap();
    assert_eq!(args[i + 1], "");
    assert!(args.iter().any(|a| a == "--strict-mcp-config"));
    let args = ClaudeHarness::build_args(&config, &SessionSpec::default(), None);
    assert!(!args.iter().any(|a| a == "--strict-mcp-config"));
}

#[test]
fn setting_sources_configurable() {
    let spec = SessionSpec::default();
    // Default: Claude Code's own behaviour, every setting source.
    let args = ClaudeHarness::build_args(&ClaudeConfig::default(), &spec, None);
    assert!(!args.iter().any(|a| a == "--setting-sources"));
    let config = ClaudeConfig {
        setting_sources: Some("project,local".into()),
        ..ClaudeConfig::default()
    };
    let args = ClaudeHarness::build_args(&config, &spec, None);
    let i = args
        .iter()
        .position(|a| a == "--setting-sources")
        .expect("flag");
    assert_eq!(args[i + 1], "project,local");
}
