#![allow(clippy::unwrap_used)]

use std::fs;

use super::*;
use crate::loader::load_root;
use crate::model::{
    AgentDef, PermissionMode, PermissionPolicy, PermissionRule, ProjectConfig, RepoConfig,
};
use crate::templates;
use crate::validate::validate;

fn catalog(root: &Path) -> Catalog {
    let mut c = load_root(root);
    validate(&mut c);
    c
}

fn root_with_agent() -> tempfile::TempDir {
    let tmp = tempfile::tempdir().unwrap();
    let agents = tmp.path().join("agents");
    fs::create_dir_all(&agents).unwrap();
    fs::write(
        agents.join("dev.yaml"),
        "# yaml-language-server: $schema=../schemas/agent.schema.json\n\
             # The developer.\n\
             name: dev\n\
             harness: claude\n\
             # Fast model.\n\
             model: sonnet\n",
    )
    .unwrap();
    fs::create_dir_all(tmp.path().join("orchestrations")).unwrap();
    tmp
}

#[test]
fn atomic_write_replaces_and_leaves_no_temp_file() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("a/b.yaml");
    write_atomic(&path, "one").unwrap();
    write_atomic(&path, "two").unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), "two");
    let names: Vec<_> = fs::read_dir(path.parent().unwrap()).unwrap().collect();
    assert_eq!(names.len(), 1, "no temporary file left");
}

#[test]
fn a_changed_file_is_a_conflict() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("x.yaml");
    assert!(check_unchanged(&path, None).unwrap().is_none());
    fs::write(&path, "a: 1\n").unwrap();
    let hash = content_hash("a: 1\n");
    assert!(check_unchanged(&path, Some(&hash)).is_ok());
    fs::write(&path, "a: 2\n").unwrap();
    let err = check_unchanged(&path, Some(&hash)).unwrap_err();
    assert!(
        matches!(err, WriteError::Conflict { current: Some(h), .. } if h == content_hash("a: 2\n"))
    );
    assert!(matches!(
        check_unchanged(&path, None),
        Err(WriteError::Conflict { .. })
    ));
}

#[test]
fn targeted_patch_keeps_comments_of_unchanged_keys() {
    let old = "# yaml-language-server: $schema=x\n# The developer.\nname: dev\nharness: claude\n# Fast model.\nmodel: sonnet\n";
    let mut def: AgentDef = serde_yaml_ng::from_str(old).unwrap();
    def.model = Some("opus".into());
    def.instructions = Some("line one\nline two\n".into());
    let text = render_document(Some(old), &def).unwrap();
    assert!(text.starts_with("# yaml-language-server: $schema=x\n# The developer.\nname: dev\n"));
    assert!(text.contains("# Fast model.\nmodel: opus\n"), "{text}");
    assert!(!text.contains("null"), "defaults stay out: {text}");
    assert!(!text.contains("user_settings"), "{text}");
    assert_eq!(serde_yaml_ng::from_str::<AgentDef>(&text).unwrap(), def);
}

#[test]
fn removed_keys_disappear_and_crlf_is_kept() {
    let old = "name: dev\r\nharness: claude\r\nmodel: sonnet\r\n";
    let mut def: AgentDef = serde_yaml_ng::from_str(old).unwrap();
    def.model = None;
    let text = render_document(Some(old), &def).unwrap();
    assert_eq!(text, "name: dev\r\nharness: claude\r\n");
}

#[test]
fn flow_style_falls_back_to_a_full_rewrite() {
    let old = "# head\n{name: dev, harness: claude}\n";
    let mut def: AgentDef = serde_yaml_ng::from_str(old).unwrap();
    def.model = Some("opus".into());
    let text = render_document(Some(old), &def).unwrap();
    assert!(text.starts_with("# head\n"));
    assert_eq!(serde_yaml_ng::from_str::<AgentDef>(&text).unwrap(), def);
}

#[test]
fn header_is_relative_to_the_file() {
    let root = Path::new("/r");
    assert_eq!(
        schema_header(root, &root.join("agents/a.yaml"), FileKind::Agent),
        "# yaml-language-server: $schema=../schemas/agent.schema.json"
    );
    assert_eq!(
        schema_header(
            root,
            &root.join("projects/p/agents/a.yaml"),
            FileKind::Agent
        ),
        "# yaml-language-server: $schema=../../../schemas/agent.schema.json"
    );
    let moved = with_header(
        "# yaml-language-server: $schema=../schemas/agent.schema.json\nname: a\n",
        "# yaml-language-server: $schema=../../../schemas/agent.schema.json",
    );
    assert_eq!(
        moved,
        "# yaml-language-server: $schema=../../../schemas/agent.schema.json\nname: a\n"
    );
    assert!(with_header("name: a\n", "# h").starts_with("# h\nname: a"));
}

#[test]
fn create_project_writes_config_prompt_and_schemas() {
    let tmp = root_with_agent();
    let c = catalog(tmp.path());
    let writer = RootWriter::new(tmp.path(), &c);
    let config = ProjectConfig {
        name: "My app".into(),
        repos: vec![RepoConfig {
            name: "app".into(),
            path: "C:/code/app".into(),
            setup: Some("npm install".into()),
            checks: [("test".to_owned(), "npm test".to_owned())].into(),
        }],
        max_agents: Some(3),
        permissions: Default::default(),
        agents: Default::default(),
        learned_permissions: Default::default(),
        ..Default::default()
    };
    let saved = writer.create_project("my-app", &config).unwrap();
    let text = fs::read_to_string(&saved.path).unwrap();
    assert!(
        text.starts_with("# yaml-language-server: $schema=../../schemas/project.schema.json\n")
    );
    assert_eq!(saved.hash, content_hash(&text));
    assert_eq!(
        parse_text::<ProjectConfig>(&saved.path, &text).unwrap(),
        config
    );
    assert_eq!(
        fs::read_to_string(writer.prompt_file("my-app")).unwrap(),
        ""
    );
    assert!(tmp.path().join("schemas/project.schema.json").is_file());
    assert!(matches!(
        writer.create_project("my-app", &config),
        Err(WriteError::Exists(_))
    ));
    assert!(matches!(
        writer.create_project("../x", &config),
        Err(WriteError::InvalidName(_))
    ));
}

#[test]
fn a_project_with_a_known_name_gets_a_free_key() {
    let tmp = root_with_agent();
    let c = catalog(tmp.path());
    let writer = RootWriter::new(tmp.path(), &c);
    let take = |key: &str| fs::create_dir_all(tmp.path().join("projects").join(key)).unwrap();
    assert_eq!(writer.free_project_key("My apis"), "my-apis");
    take("my-apis");
    assert_eq!(writer.free_project_key("My apis"), "my-apis-2");
    take("my-apis-2");
    assert_eq!(writer.free_project_key("My apis"), "my-apis-3");
    let long = "a".repeat(80);
    take(&writer.free_project_key(&long));
    assert!(is_valid_name(&writer.free_project_key(&long)));
}

#[test]
fn project_text_is_written_as_typed_and_validated() {
    let tmp = root_with_agent();
    let c = catalog(tmp.path());
    let writer = RootWriter::new(tmp.path(), &c);
    let config = ProjectConfig {
        name: "App".into(),
        repos: vec![],
        max_agents: None,
        permissions: Default::default(),
        agents: Default::default(),
        learned_permissions: Default::default(),
        ..Default::default()
    };
    let saved = writer.create_project("app", &config).unwrap();
    let typed = "# Our app.\nname: App renamed\nmax_agents: 2\n";
    let Err(WriteError::Conflict { .. }) = writer.update_project_text("app", "stale", typed) else {
        panic!("conflict expected");
    };
    let bad = writer.update_project_text("app", &saved.hash, "name: [x\n");
    let Err(WriteError::Invalid { diagnostics, .. }) = bad else {
        panic!("invalid expected");
    };
    assert!(diagnostics[0].line.is_some(), "{diagnostics:?}");
    let zero = writer.update_project_text("app", &saved.hash, "name: A\nmax_agents: 0\n");
    assert!(matches!(zero, Err(WriteError::Invalid { .. })));
    let done = writer
        .update_project_text("app", &saved.hash, typed)
        .unwrap();
    let text = fs::read_to_string(&done.path).unwrap();
    assert!(
        text.starts_with("# yaml-language-server: $schema="),
        "{text}"
    );
    assert!(text.ends_with(typed), "comments kept: {text}");
    assert_eq!(done.hash, content_hash(&text));
}

#[test]
fn invalid_project_is_refused_with_diagnostics() {
    let tmp = root_with_agent();
    let c = catalog(tmp.path());
    let writer = RootWriter::new(tmp.path(), &c);
    let repo = RepoConfig {
        name: "app".into(),
        path: "/x".into(),
        setup: None,
        checks: Default::default(),
    };
    let config = ProjectConfig {
        name: " ".into(),
        repos: vec![repo.clone(), repo],
        max_agents: Some(0),
        permissions: Default::default(),
        agents: Default::default(),
        learned_permissions: Default::default(),
        ..Default::default()
    };
    let Err(WriteError::Invalid { diagnostics, .. }) = writer.create_project("p", &config) else {
        panic!("refused expected");
    };
    let keys: Vec<_> = diagnostics.iter().map(|d| d.diagnostic.key).collect();
    assert!(keys.contains(&"config.diag.empty_field"), "{keys:?}");
    assert!(keys.contains(&"config.diag.duplicate_repo"), "{keys:?}");
    assert!(keys.contains(&"config.diag.max_agents_zero"), "{keys:?}");
    assert!(!tmp.path().join("projects/p").exists(), "nothing written");
}

#[test]
fn orchestration_text_diagnostics_have_positions() {
    let tmp = root_with_agent();
    let c = catalog(tmp.path());
    let writer = RootWriter::new(tmp.path(), &c);
    let syntax =
        writer.check_orchestration_text(None, None, "name: x\nsteps:\n  - id: a\n    type: nope\n");
    assert_eq!(syntax.len(), 1);
    assert!(syntax[0].line.is_some(), "{syntax:?}");

    let text = "name: flow\nsteps:\n  - id: first\n    type: agent\n    agent: dev\n  - id: second\n    type: agent\n    agent: ghost\n";
    let diags = writer.check_orchestration_text(None, None, text);
    let ghost = diags
        .iter()
        .find(|d| d.diagnostic.key == "config.diag.unknown_agent")
        .unwrap();
    // The `agent: ghost` line of step `second`, not the `id:` line.
    assert_eq!((ghost.line, ghost.column), (Some(8), Some(12)));
    let saved = writer.create_orchestration(None, NewOrchestration::Text(text.into()));
    assert!(matches!(saved, Err(WriteError::Invalid { .. })));
}

#[test]
fn orchestration_from_template_and_duplicate() {
    let tmp = root_with_agent();
    let c = catalog(tmp.path());
    let writer = RootWriter::new(tmp.path(), &c);
    for template in templates::ORCHESTRATION_TEMPLATES {
        let name = format!("from-{template}");
        let saved = writer
            .create_orchestration(
                None,
                NewOrchestration::Template {
                    template: (*template).into(),
                    name: name.clone(),
                    agent: None,
                },
            )
            .unwrap_or_else(|e| panic!("{template}: {e:?}"));
        assert!(saved.path.ends_with(format!("orchestrations/{name}.yaml")));
    }
    let c = catalog(tmp.path());
    let writer = RootWriter::new(tmp.path(), &c);
    let from = tmp.path().join("orchestrations/from-single-agent.yaml");
    let copy = writer
        .create_orchestration(
            None,
            NewOrchestration::Duplicate {
                from,
                name: "copy".into(),
            },
        )
        .unwrap();
    let text = fs::read_to_string(copy.path).unwrap();
    assert!(text.contains("name: copy"), "{text}");
    assert!(text.starts_with(SCHEMA_HEADER));
}

#[test]
fn agent_crud_and_learned_permissions() {
    let tmp = root_with_agent();
    let c = catalog(tmp.path());
    let writer = RootWriter::new(tmp.path(), &c);
    let from = tmp.path().join("agents/dev.yaml");
    let saved = writer
        .create_agent(
            None,
            NewAgent::Duplicate {
                from: from.clone(),
                name: "dev2".into(),
            },
        )
        .unwrap();
    let text = fs::read_to_string(&saved.path).unwrap();
    assert!(text.contains("# Fast model.\nmodel: sonnet"), "{text}");
    assert!(matches!(
        writer.create_agent(
            None,
            NewAgent::Template {
                template: "developer".into(),
                name: "dev".into()
            }
        ),
        Err(WriteError::Exists(_))
    ));

    // Update with a stale hash, then with the right one.
    let mut def: AgentDef = parse_text(&from, &fs::read_to_string(&from).unwrap()).unwrap();
    def.model = Some("opus".into());
    assert!(matches!(
        writer.update_agent(None, &from, "stale", &def),
        Err(WriteError::Conflict { .. })
    ));
    let hash = content_hash(&fs::read_to_string(&from).unwrap());
    writer.update_agent(None, &from, &hash, &def).unwrap();
    let text = fs::read_to_string(&from).unwrap();
    assert!(text.contains("# The developer.\nname: dev"), "{text}");

    // Learned, then revoked.
    let rule = PermissionPolicy {
        run_commands: Some(PermissionRule::Patterns(vec!["npm test".into()])),
        ..Default::default()
    };
    writer.learn_for_agent(None, &from, &rule).unwrap();
    let def: AgentDef = parse_text(&from, &fs::read_to_string(&from).unwrap()).unwrap();
    assert_eq!(def.learned_permissions, rule);
    writer
        .revoke_for_agent(None, &from, "run_commands", Some("npm test"))
        .unwrap();
    let text = fs::read_to_string(&from).unwrap();
    assert!(!text.contains("learned_permissions"), "{text}");
    assert!(matches!(
        writer.revoke_for_agent(None, &from, "run_commands", None),
        Err(WriteError::UnknownRule(_))
    ));
}

#[test]
fn revoke_rule_handles_modes_and_patterns() {
    let mut policy = PermissionPolicy {
        network: Some(PermissionRule::Mode(PermissionMode::Allow)),
        run_commands: Some(PermissionRule::Patterns(vec!["a".into(), "b".into()])),
        ..Default::default()
    };
    assert!(!revoke_rule(&mut policy, "network", Some("x")));
    assert!(revoke_rule(&mut policy, "run_commands", Some("a")));
    assert_eq!(
        policy.run_commands,
        Some(PermissionRule::Patterns(vec!["b".into()]))
    );
    assert!(revoke_rule(&mut policy, "network", None));
    assert!(!revoke_rule(&mut policy, "bogus", None));
}

#[test]
fn names_and_slugs() {
    assert!(is_valid_name("dev-2.b_c"));
    assert!(!is_valid_name("../x"));
    assert!(!is_valid_name(".hidden"));
    assert!(!is_valid_name("a b"));
    assert_eq!(slugify("Mon App Été 2"), "mon-app-ete-2");
}
