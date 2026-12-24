use super::*;
use crate::loader::{Severity, load_root};
use std::fs;

fn write(root: &Path, rel: &str, content: &str) {
    let path = root.join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, content).unwrap();
}

fn errors(root: &Path) -> Vec<String> {
    let mut catalog = load_root(root);
    validate(&mut catalog);
    catalog
        .diagnostics
        .into_iter()
        .filter(|d| d.severity == Severity::Error)
        .map(|d| d.message_in("en"))
        .collect()
}

#[test]
fn example_root_is_valid() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/root");
    let mut catalog = load_root(&root);
    validate(&mut catalog);
    assert!(catalog.diagnostics.is_empty(), "{:#?}", catalog.diagnostics);
    assert!(catalog.projects.contains_key("demo"));
}

#[test]
fn detects_recursion() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "orchestrations/a.yaml",
        "name: a\nsteps:\n  - { id: x, type: orchestration, use: b }\n",
    );
    write(
        dir.path(),
        "orchestrations/b.yaml",
        "name: b\nsteps:\n  - { id: y, type: orchestration, use: a }\n",
    );
    let errs = errors(dir.path());
    assert!(errs.iter().any(|e| e.contains("recursion")), "{errs:#?}");
}

#[test]
fn diagnostic_renders_in_both_languages() {
    let d = Diagnostic::error("agents/dev.yaml", "config.diag.unknown_fallback_agent")
        .arg("name", "ghost");
    assert_eq!(d.key, "config.diag.unknown_fallback_agent");
    assert_eq!(d.message_in("en"), "fallback agent \"ghost\" not found");
    assert_eq!(d.message_in("fr"), "agent remplaçant « ghost » introuvable");
}

#[test]
fn detects_bad_goto_and_missing_artifact() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), "agents/dev.yaml", "name: dev\nharness: fake\n");
    write(
        dir.path(),
        "orchestrations/o.yaml",
        r#"
name: o
steps:
  - { id: code, type: agent, agent: dev, input: plan.md }
  - { id: ok, type: human_gate, on_reject: { goto: nowhere } }
"#,
    );
    let errs = errors(dir.path());
    assert!(errs.iter().any(|e| e.contains("nowhere")), "{errs:#?}");
    assert!(errs.iter().any(|e| e.contains("plan.md")), "{errs:#?}");
}

fn diagnostics(root: &Path) -> Vec<(Severity, &'static str, String)> {
    let mut catalog = load_root(root);
    validate(&mut catalog);
    catalog
        .diagnostics
        .into_iter()
        .map(|d| (d.severity, d.key, d.message_in("en")))
        .collect()
}

fn has(diags: &[(Severity, &'static str, String)], severity: Severity, key: &str) -> bool {
    diags.iter().any(|(s, k, _)| *s == severity && *k == key)
}

#[test]
fn skills_are_loaded_and_checked() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), "skills/tdd/SKILL.md", "---\nname: tdd\n---\n");
    write(dir.path(), "skills/not-a-skill/readme.txt", "x");
    write(dir.path(), "projects/p/project.yaml", "name: P\n");
    write(dir.path(), "projects/p/skills/local/SKILL.md", "x");
    write(
        dir.path(),
        "agents/dev.yaml",
        "name: dev\nharness: claude\nskills: [tdd, ghost]\n",
    );
    write(
        dir.path(),
        "projects/p/agents/pdev.yaml",
        "name: pdev\nharness: claude\nskills: [tdd, local]\n",
    );
    let catalog = load_root(dir.path());
    assert_eq!(catalog.skills.keys().collect::<Vec<_>>(), ["tdd"]);
    assert!(catalog.skills_for(Some("p")).contains_key("local"));
    let diags = diagnostics(dir.path());
    assert!(has(
        &diags,
        Severity::Warning,
        "config.diag.skill_file_missing"
    ));
    let unknown: Vec<_> = diags
        .iter()
        .filter(|(_, k, _)| *k == "config.diag.unknown_skill")
        .collect();
    assert_eq!(unknown.len(), 1, "{diags:#?}");
    assert!(unknown[0].2.contains("ghost"));
    let fr = Diagnostic::error("a", "config.diag.unknown_skill").arg("name", "ghost");
    assert!(fr.message_in("fr").contains("introuvable"));
}

#[test]
fn mcp_servers_are_checked() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "agents/dev.yaml",
        r#"
name: dev
harness: claude
mcp_servers:
  - { name: honeypot, command: x }
  - { name: files, command: npx, args: [server] }
  - { name: files, command: npx }
  - { name: web, type: http }
  - { name: mixed, type: sse, url: "http://h/sse", command: x }
  - { name: local, url: "http://h" }
"#,
    );
    let diags = diagnostics(dir.path());
    for key in [
        "config.diag.mcp_reserved_name",
        "config.diag.mcp_duplicate_name",
        "config.diag.mcp_missing_url",
        "config.diag.mcp_field_mismatch",
        "config.diag.mcp_missing_command",
    ] {
        assert!(has(&diags, Severity::Error, key), "{key}: {diags:#?}");
    }
}

#[test]
fn bad_mcp_entry_is_a_read_error() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "agents/dev.yaml",
        "name: dev\nharness: claude\nmcp_servers:\n  - { name: x, type: websocket }\n",
    );
    let diags = diagnostics(dir.path());
    assert!(has(&diags, Severity::Error, "config.diag.read_error"));
}

#[test]
fn the_concierge_gets_no_tools_and_no_mcp_servers() {
    let key = "config.diag.concierge_capabilities";
    let dir = tempfile::tempdir().unwrap();
    let template = crate::templates::concierge_agent(HarnessKind::Claude, None, None);
    write(dir.path(), "agents/concierge.yaml", &template);
    assert!(!has(&diagnostics(dir.path()), Severity::Error, key));

    let with_tools = "name: concierge\nharness: claude\ntools:\n  allow: [Read]\n";
    write(dir.path(), "agents/concierge.yaml", with_tools);
    assert!(has(&diagnostics(dir.path()), Severity::Error, key));

    let with_mcp = "name: concierge\nharness: claude\nmcp_servers:\n  - name: gh\n    \
                        command: gh-mcp\n";
    write(dir.path(), "agents/concierge.yaml", with_mcp);
    assert!(has(&diagnostics(dir.path()), Severity::Error, key));

    // Another agent may have both.
    write(dir.path(), "agents/concierge.yaml", &template);
    write(
        dir.path(),
        "agents/dev.yaml",
        "name: dev\nharness: claude\ntools:\n  allow: [Read]\n",
    );
    assert!(!has(&diagnostics(dir.path()), Severity::Error, key));
}

#[test]
fn tools_are_checked() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), "skills/tdd/SKILL.md", "x");
    write(
        dir.path(),
        "agents/dev.yaml",
        r#"
name: dev
harness: claude
skills: [tdd]
tools:
  allow: [Read, Edit, mcp__github__search]
  deny: [WebFetch, "mcp__*"]
"#,
    );
    let diags = diagnostics(dir.path());
    assert!(has(
        &diags,
        Severity::Error,
        "config.diag.tools_deny_honeypot"
    ));
    assert!(has(
        &diags,
        Severity::Warning,
        "config.diag.tools_allow_mcp"
    ));
    assert!(has(
        &diags,
        Severity::Warning,
        "config.diag.skills_need_skill_tool"
    ));
}

#[test]
fn unsupported_options_warn_per_harness() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), "skills/tdd/SKILL.md", "x");
    let body = "skills: [tdd]\nmcp_servers: [{ name: f, command: x }]\n\
                    tools: { allow: [Read], deny: [WebSearch, WebFetch] }\nuser_settings: false\n";
    write(
        dir.path(),
        "agents/codex.yaml",
        &format!("name: codex\nharness: codex\n{body}"),
    );
    write(
        dir.path(),
        "agents/pi.yaml",
        &format!("name: pi\nharness: pi\n{body}"),
    );
    write(
        dir.path(),
        "agents/claude.yaml",
        &format!("name: claude\nharness: claude\n{body}"),
    );
    let mut catalog = load_root(dir.path());
    validate(&mut catalog);
    let fields = |file: &str| -> Vec<String> {
        catalog
            .diagnostics
            .iter()
            .filter(|d| d.path.ends_with(file))
            .filter(|d| {
                matches!(
                    d.key,
                    "config.diag.harness_option_unsupported"
                        | "config.diag.harness_tool_unsupported"
                )
            })
            .map(|d| {
                d.args
                    .iter()
                    .map(|(_, v)| v.clone())
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .collect()
    };
    assert!(fields("claude.yaml").is_empty());
    assert_eq!(
        fields("codex.yaml"),
        [
            "codex skills",
            "codex tools.allow",
            "codex user_settings",
            "codex WebFetch"
        ]
    );
    assert_eq!(fields("pi.yaml"), ["pi user_settings"]);
    assert!(
        catalog
            .diagnostics
            .iter()
            .all(|d| d.severity == Severity::Warning),
        "{:#?}",
        catalog.diagnostics
    );
}

#[test]
fn only_acp_agents_take_a_command_and_they_need_one() {
    let dir = tempfile::tempdir().unwrap();
    let agent = |name: &str, body: &str| {
        let text = format!("name: {name}\n{body}");
        write(dir.path(), &format!("agents/{name}.yaml"), &text);
    };
    agent("good", "harness: acp\ncommand: goose acp\n");
    agent("none", "harness: acp\n");
    agent("blank", "harness: acp\ncommand: '  '\n");
    agent("other", "harness: claude\ncommand: goose acp\n");
    agent("concierge", "harness: acp\ncommand: goose acp\n");
    let mut catalog = load_root(dir.path());
    validate(&mut catalog);
    let found = |name: &str| -> Vec<(Severity, &str)> {
        let file = format!("{name}.yaml");
        let of_file = catalog.diagnostics.iter();
        let of_file = of_file.filter(|d| d.path.ends_with(&file));
        of_file.map(|d| (d.severity, d.key)).collect()
    };
    assert_eq!(found("good"), []);
    let missing = [(Severity::Error, "config.diag.acp_needs_command")];
    assert_eq!(found("none"), missing);
    assert_eq!(found("blank"), missing);
    let ignored = "config.diag.harness_option_unsupported";
    assert_eq!(found("other"), [(Severity::Warning, ignored)]);
    let refused = [(Severity::Error, "config.diag.concierge_acp")];
    assert_eq!(found("concierge"), refused);
}

#[test]
fn the_concierge_needs_a_harness_that_runs_without_tools() {
    let dir = tempfile::tempdir().unwrap();
    let template = crate::templates::concierge_agent(HarnessKind::Antigravity, None, None);
    write(dir.path(), "agents/concierge.yaml", &template);
    let mut catalog = load_root(dir.path());
    validate(&mut catalog);
    let keys: Vec<&str> = catalog.diagnostics.iter().map(|d| d.key).collect();
    assert_eq!(keys, ["config.diag.concierge_harness"]);
}

#[test]
fn project_redefinition_replaces_root_agent() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "agents/dev.yaml",
        "name: dev\nharness: claude\n",
    );
    write(dir.path(), "projects/p/project.yaml", "name: P\n");
    write(
        dir.path(),
        "projects/p/agents/dev.yaml",
        "name: dev\nharness: codex\n",
    );
    let catalog = load_root(dir.path());
    let agents = catalog.agents_for(Some("p"));
    assert_eq!(
        agents["dev"].value.harness,
        honeypot_core::HarnessKind::Codex
    );
}
